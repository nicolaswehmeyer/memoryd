"""Neutral baselines over whole turns, each with the name of its speaker if it has one: BM25, vectors in Chroma, their fusion, and a reranker behind memoryd.

- `bm25s`: the library as its README shows it, with English stop words and stemming.
- `bge-small`: BAAI/bge-small-en-v1.5 with its query instruction, in a Chroma collection with cosine distance.
- `hybrid`: reciprocal rank fusion of the two with k = 60.
- `memoryd-reranked`: the first 50 hits of memoryd in the order of a cross-encoder. No system but an upper bound.
"""

import json
import tempfile

from common import CACHE, DEPTH, Clock, Output, arguments, attributed, disk, histories, isolate, turn_hit

isolate("neutral")

import bm25s
import chromadb
import Stemmer
import torch
from sentence_transformers import CrossEncoder, SentenceTransformer

EMBEDDER = ("BAAI/bge-small-en-v1.5", "5c38ec7c405ec4b44b94cc5a9bb96e735b38267a")
RERANKER = ("BAAI/bge-reranker-v2-m3", "953dc6f6f85a1b2dbfca4c34a2796e7dde08d41e")
INSTRUCTION = "Represent this sentence for searching relevant passages: "
# What a caller gets who does not say how many: the example of bm25s has 2, Chroma returns 10.
DEFAULT_HITS = 10


def main():
    options = arguments()
    device = "mps" if torch.backends.mps.is_available() else "cpu"
    embedder = SentenceTransformer(EMBEDDER[0], revision=EMBEDDER[1], device=device)
    reranker = CrossEncoder(
        RERANKER[0], revision=RERANKER[1], device=device, max_length=512, model_kwargs={"dtype": torch.float16}
    )
    stemmer = Stemmer.Stemmer("english")
    models = {"embedder": "@".join(EMBEDDER), "device": device}
    outputs = {
        "bm25s": Output(options, "bm25s", "bm25s", bm25s.__version__, {"stopwords": "en", "stemmer": "english"}),
        "bge-small": Output(options, "bge-small", "chromadb", chromadb.__version__, {**models, "space": "cosine"}),
        "hybrid": Output(options, "hybrid", "bm25s + chromadb", "", {**models, "rrf_k": 60}),
        "memoryd-reranked": Output(
            options, "memoryd-reranked", "memoryd + cross-encoder", "", {"reranker": "@".join(RERANKER)}
        ),
    }
    own = {}
    with open(CACHE / f"{options.dataset}.memoryd.jsonl") as lines:
        for line in lines:
            record = json.loads(line)
            if record["type"] == "query":
                own[record["question"]] = record

    vectors = {}
    for number, history in enumerate(histories(options)):
        if all(history["id"] in output.done for output in outputs.values()):
            continue
        turns = [
            (session, turn, attributed(content), content["text"])
            for session, conversation in enumerate(history["sessions"])
            for turn, content in enumerate(conversation["turns"])
            if content["text"].strip()
        ]
        texts = [text for _, _, text, _ in turns]

        with Clock() as words, tempfile.TemporaryDirectory() as folder:
            retriever = bm25s.BM25()
            tokens = bm25s.tokenize(texts, stopwords="en", stemmer=stemmer, show_progress=False)
            retriever.index(tokens, show_progress=False)
            retriever.save(folder, corpus=texts)
            words_size = disk(folder)

        # The histories of LongMemEval share most of their sessions, so a vector is computed once. The time to compute
        # those that are new is counted.
        with Clock() as meaning:
            new = [text for text in dict.fromkeys(texts) if text not in vectors]
            computed = embedder.encode(new, batch_size=128, normalize_embeddings=True, show_progress_bar=False)
            vectors.update(zip(new, computed))
        with tempfile.TemporaryDirectory() as folder:
            with Clock() as storing:
                client = chromadb.PersistentClient(folder)
                collection = client.create_collection("turns", configuration={"hnsw": {"space": "cosine"}})
                for start in range(0, len(turns), 5000):
                    part = range(start, min(start + 5000, len(turns)))
                    collection.add(
                        ids=[str(index) for index in part],
                        documents=[texts[index] for index in part],
                        embeddings=[vectors[texts[index]] for index in part],
                    )
            meaning_size = disk(folder)

            sizes = {"bm25s": words_size, "bge-small": meaning_size, "hybrid": words_size + meaning_size}
            times = {"bm25s": words.ms, "bge-small": meaning.ms + storing.ms}
            times["hybrid"] = times["bm25s"] + times["bge-small"]
            for label, size in sizes.items():
                outputs[label].ingest(history["id"], times[label], size)

            for question in history["questions"]:
                count = min(DEPTH, len(turns))
                with Clock() as by_words:
                    query = bm25s.tokenize(question["text"], stopwords="en", stemmer=stemmer, show_progress=False)
                    found, scores = retriever.retrieve(query, k=count, show_progress=False)
                    first = [int(index) for index, score in zip(found[0], scores[0]) if score > 0]
                with Clock() as by_meaning:
                    vector = embedder.encode(INSTRUCTION + question["text"], normalize_embeddings=True)
                    result = collection.query(query_embeddings=[vector], n_results=count, include=[])
                    second = [int(index) for index in result["ids"][0]]
                fused = {}
                for ranking in (first, second):
                    for rank, index in enumerate(ranking, 1):
                        fused[index] = fused.get(index, 0) + 1 / (60 + rank)
                both = sorted(fused, key=lambda index: (-fused[index], index))[:DEPTH]
                both_ms = by_words.ms + by_meaning.ms
                for label, ms, ranking in (
                    ("bm25s", by_words.ms, first),
                    ("bge-small", by_meaning.ms, second),
                    ("hybrid", both_ms, both),
                ):
                    hits = [turn_hit(*turns[index]) for index in ranking]
                    outputs[label].query(question["id"], ms, hits, DEFAULT_HITS)

                record = own[question["id"]]
                with Clock() as rerank:
                    pairs = [(question["text"], hit["text"]) for hit in record["hits"]]
                    scores = reranker.predict(pairs, batch_size=64, show_progress_bar=False) if pairs else []
                best = sorted(range(len(pairs)), key=lambda index: -scores[index])
                hits = [record["hits"][index] for index in best]
                outputs["memoryd-reranked"].query(question["id"], record["ms"] + rerank.ms, hits, DEFAULT_HITS)
        for output in outputs.values():
            output.finish(history["id"])
        if number % 25 == 0:
            print(options.dataset, number, flush=True)


main()
