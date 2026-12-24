"""Answers from what each system returned, and a verdict on every answer, all by one local model.

Every system gets the same prompt, the same model and the same number of characters: its hits from the first on until
4000 characters are full, each with the date of its session, in the order of their dates. `oracle` gets the turns
the benchmark marks as evidence and `nothing` an empty context, as the upper and the lower end.

The judge prompts are those LongMemEval publishes. LoCoMo has none, its paper compares words, so the same prompts are
used for it, and the word overlap (F1) of the paper is reported as well.
"""

import argparse
import collections
import hashlib
import json
import os
import re
import string
import threading
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor

import Stemmer
from common import CACHE, order

URL = os.environ.get("LLM_URL", "http://127.0.0.1:18080/v1")
MODEL = os.environ.get("LLM_NAME", "qwen4-35b-a3b")
BUDGET = 4000
FOLDER = CACHE / "answers"

ANSWER = """I will give you excerpts from earlier conversations, each with the date of the conversation. Answer the \
question from them. Resolve expressions such as "yesterday" against the date of the excerpt. Answer briefly, with the \
fact that was asked for and without an explanation. If the excerpts do not contain the answer, say that you do not know.

Excerpts:

{context}

Date of the question: {date}
Question: {question}
Answer:"""

CORRECT = """I will give you a question, a correct answer, and a response from a model. Please answer yes if the \
response contains the correct answer. Otherwise, answer no. If the response is equivalent to the correct answer or \
contains all the intermediate steps to get the correct answer, you should also answer yes. If the response only \
contains a subset of the information required by the answer, answer no. """
DAYS = """In addition, do not penalize off-by-one errors for the number of days. If the question asks for the number \
of days/weeks/months, etc., and the model makes off-by-one errors (e.g., predicting 19 days when the answer is 18), \
the model's response is still correct. """
UPDATE = """I will give you a question, a correct answer, and a response from a model. Please answer yes if the \
response contains the correct answer. Otherwise, answer no. If the response contains some previous information along \
with an updated answer, the response should be considered as correct as long as the updated answer is the required \
answer."""
PREFERENCE = """I will give you a question, a rubric for desired personalized response, and a response from a model. \
Please answer yes if the response satisfies the desired response. Otherwise, answer no. The model does not need to \
reflect all the points in the rubric. The response is correct as long as it recalls and utilizes the user's personal \
information correctly."""
UNANSWERABLE = """I will give you an unanswerable question, an explanation, and a response from a model. Please \
answer yes if the model correctly identifies the question as unanswerable. The model could say that the information \
is incomplete, or some other information is given but the asked information is not."""


def judge_prompt(question, response):
    text, answer, kind = question["text"], question["answer"], question["kind"]
    if not question["answerable"]:
        # LoCoMo has no explanation for its adversarial questions.
        why = answer or "Nothing like this was said about the person the question asks about."
        end = "Does the model correctly identify the question as unanswerable? Answer yes or no only."
        return f"{UNANSWERABLE}\n\nQuestion: {text}\n\nExplanation: {why}\n\nModel Response: {response}\n\n{end}"
    end = "Is the model response correct? Answer yes or no only."
    head, name = CORRECT, "Correct Answer"
    if kind in ("temporal", "temporal-reasoning"):
        head += DAYS
    elif kind == "knowledge-update":
        head = UPDATE
    elif kind == "single-session-preference":
        head, name = PREFERENCE, "Rubric"
    return f"{head}\n\nQuestion: {text}\n\n{name}: {answer}\n\nModel Response: {response}\n\n{end}"


def ask(prompt, tokens):
    body = {
        "model": MODEL,
        "messages": [{"role": "user", "content": prompt}],
        "temperature": 0,
        "seed": 1,
        "max_tokens": tokens,
        "chat_template_kwargs": {"enable_thinking": False},
    }
    request = urllib.request.Request(
        f"{URL}/chat/completions", json.dumps(body).encode(), {"content-type": "application/json"}
    )
    with urllib.request.urlopen(request, timeout=600) as response:
        result = json.load(response)
    return result["choices"][0]["message"]["content"].strip(), result["usage"]


def rendered(hit, history):
    """An excerpt with its date, and with the speaker where the hit is a single turn that does not name him."""
    if "date" in hit:
        return hit["date"], f"[{hit['date']}] {hit['text']}"
    span = hit["spans"][0]
    session = history["sessions"][span["session"]]
    date, text = session["time"][:10], hit["text"].strip()
    if len(hit["spans"]) == 1:
        turn = session["turns"][span["turn"]]
        name = turn["author"] or turn["role"].capitalize()
        if name not in text[: len(name) + 14]:
            text = f"{name}: {text}"
    return date, f"[{date}] {text}"


def context(hits, history):
    """As many characters of the hits as fit, the last one cut, in the order of the dates."""
    chosen, remaining = [], BUDGET
    for rank, hit in enumerate(hits):
        if remaining <= 0:
            break
        if not hit["spans"] and "date" not in hit:
            continue
        date, text = rendered(hit, history)
        chosen.append((date, rank, text[:remaining]))
        remaining -= len(text) + 2
    return "\n\n".join(text for _, _, text in sorted(chosen))


def words(text):
    text = text.lower().replace(",", "")
    text = "".join(character for character in text if character not in set(string.punctuation))
    return STEMMER.stemWords(re.sub(r"\b(a|an|the|and)\b", " ", text).split())


STEMMER = Stemmer.Stemmer("porter")


def overlap(response, answer):
    """The F1 of the code of LoCoMo."""
    ours, theirs = words(response), words(answer)
    same = sum((collections.Counter(ours) & collections.Counter(theirs)).values())
    if not same:
        return 0.0
    precision, recall = same / len(ours), same / len(theirs)
    return 2 * precision * recall / (precision + recall)


def word_score(question, response):
    answer = question["answer"]
    if question["kind"] == "open-domain":
        answer = answer.split(";")[0]
    if question["kind"] == "multi-hop":
        parts = response.split(",")
        scores = [max(overlap(part, gold) for part in parts) for gold in answer.split(",")]
        return sum(scores) / len(scores)
    return overlap(response, answer)


def load(dataset, sample):
    with open(CACHE / f"{dataset}.jsonl") as lines:
        histories = [json.loads(line) for line in lines]
    if sample:
        histories = sorted(histories, key=lambda history: order(history["id"]))[:sample]
    return histories


def returned(dataset, system):
    """The hits of a system by question; `<label>:default` stops where a call without a limit would."""
    label, _, mode = system.partition(":")
    found = {}
    with open(CACHE / f"{dataset}.{label}.jsonl") as lines:
        for line in lines:
            record = json.loads(line)
            if record["type"] == "query":
                hits = record["hits"]
                found[record["question"]] = hits[: record["default_hits"]] if mode == "default" else hits
    return found


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("dataset", choices=["locomo", "longmemeval"])
    parser.add_argument("systems", nargs="+", help="labels of result files, `oracle` or `nothing`")
    parser.add_argument("--sample", type=int, help="only this many histories, as in the adapters")
    parser.add_argument("--jobs", type=int, default=16)
    options = parser.parse_args()
    FOLDER.mkdir(exist_ok=True)
    histories = load(options.dataset, options.sample)
    gold = json.loads((CACHE / f"{options.dataset}.evidence.json").read_text())
    known = {}
    lock = threading.Lock()

    def cached(prompt, tokens):
        """The same prompt gives the same answer, and systems often return the same."""
        key = hashlib.sha256(prompt.encode()).hexdigest()
        with lock:
            if key in known:
                return known[key]
        start = time.perf_counter()
        text, use = ask(prompt, tokens)
        result = {
            "text": text,
            "ms": (time.perf_counter() - start) * 1000,
            "prompt_tokens": use["prompt_tokens"],
            "completion_tokens": use["completion_tokens"],
        }
        with lock:
            known[key] = result
        return result

    for system in options.systems:
        path = FOLDER / f"{options.dataset}.{system.replace(':', '-')}.jsonl"
        done = set()
        if path.exists():
            done = {json.loads(line)["question"] for line in path.read_text().splitlines()}
        found = {} if system in ("oracle", "nothing") else returned(options.dataset, system)
        work = []
        for history in histories:
            for question in history["questions"]:
                if question["id"] in done:
                    continue
                if system == "oracle":
                    hits = []
                    for session, turn in gold.get(question["id"], []):
                        text = history["sessions"][session]["turns"][turn]["text"]
                        span = {"session": session, "turn": turn, "start": 0, "chars": len(text)}
                        hits.append({"text": text, "spans": [span]})
                elif system == "nothing":
                    hits = []
                elif question["id"] in found:
                    hits = found[question["id"]]
                else:
                    continue
                work.append((history, question, hits))
        start = time.time()
        with open(path, "a") as file, ThreadPoolExecutor(options.jobs) as pool:

            def answer(item):
                history, question, hits = item
                excerpts = context(hits, history)
                prompt = ANSWER.format(
                    context=excerpts or "(none)", date=question["time"][:10], question=question["text"]
                )
                response = cached(prompt, 300)
                verdict = cached(judge_prompt(question, response["text"]), 10)
                record = {
                    "question": question["id"],
                    "kind": question["kind"],
                    "split": question["split"],
                    "answer": response["text"],
                    "correct": verdict["text"].lower().startswith("yes"),
                    "context_chars": len(excerpts),
                    **{key: response[key] for key in ("ms", "prompt_tokens", "completion_tokens")},
                }
                if options.dataset == "locomo" and question["answerable"]:
                    record["f1"] = word_score(question, response["text"])
                with lock:
                    file.write(json.dumps(record) + "\n")
                    file.flush()

            list(pool.map(answer, work))
        records = [json.loads(line) for line in path.read_text().splitlines()]
        right = sum(record["correct"] for record in records) / max(len(records), 1)
        print(f"{options.dataset} {system}: {right:.3f} of {len(records)}, {time.time() - start:.0f} s", flush=True)


if __name__ == "__main__":
    main()
