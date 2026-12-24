"""mem0, the open-source library, with its default models.

Version 2.2.1 defaults to gpt-5-mini, which OpenAI has retired. The next commit on its main branch (01e71093f8) replaces it
by gpt-6-luna, so that is what runs here. Embeddings are its default, text-embedding-3-small.

Follows mem0's own benchmark (github.com/mem0ai/memory-benchmarks): on LoCoMo every turn is one call to `add` with the
name of the speaker in front, on LongMemEval every pair of turns is one, and a search asks for 200 memories. The
library is installed with its `nlp` extra, as its migration guide asks for hybrid search and entity linking.

One thing differs, in favour of mem0: the open-source `add` refuses a timestamp ("platform only") and tells the model
that today is the day of the conversation. So the date of the session is written in front of every message and in
the metadata, and a custom instruction explains it. Without that every "yesterday" would be resolved to this year.

mem0 rewrites what it stores, so its memories have no turns, and it is only scored by the answers it leads to.
"""

import json
import os
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from importlib.metadata import version

from common import CACHE, Clock, Output, arguments, disk, histories, isolate

home = isolate("mem0")
os.environ.update(MEM0_TELEMETRY="False", MEM0_DIR=str(home / "mem0"))

from hosted import Hosted, LimitReached, usage
from mem0 import Memory

MODEL = "gpt-6-luna"
EMBEDDER = "text-embedding-3-small"
HISTORIES_AT_ONCE = int(os.environ.get("HISTORIES_AT_ONCE", "10"))
DATES = (
    "Every message starts with the date on which it was written, in brackets. Resolve relative dates such as "
    "'yesterday' or 'last week' against that date and never against the current date, and write the resolved date "
    "into the memory."
)


def open_memory(folder, hosted):
    memory = Memory.from_config(
        {
            # The version does not know yet that this model takes no temperature.
            "llm": {"provider": "openai", "config": {"model": MODEL, "is_reasoning_model": True}},
            "embedder": {"provider": "openai", "config": {"model": EMBEDDER}},
            "vector_store": {"provider": "qdrant", "config": {"path": str(folder / "qdrant"), "on_disk": True}},
            "history_db_path": str(folder / "history.db"),
            "custom_instructions": DATES,
        }
    )
    # Its own client is used through a cache that also counts.
    memory.llm.client.chat.completions.create = hosted.chat
    memory.embedding_model.client.embeddings.create = hosted.embeddings
    return memory


def calls(history):
    """The messages of every call to `add`, with the date of their session."""
    for conversation in history["sessions"]:
        date = conversation["time"][:10]
        turns = [turn for turn in conversation["turns"] if turn["text"].strip()]
        first = turns[0]["author"] if turns else None
        messages = []
        for turn in turns:
            if turn["author"]:
                role = "user" if turn["author"] == first else "assistant"
                messages.append({"role": role, "content": f"[{date}] {turn['author']}: {turn['text']}"})
            else:
                messages.append({"role": turn["role"], "content": f"[{date}] {turn['text']}"})
        size = 1 if first else 2
        for start in range(0, len(messages), size):
            yield date, messages[start : start + size]


def ingest(memory, history, progress):
    """Adds every message once, also when an earlier run was interrupted."""
    keys = ("calls", "failed", "empty_calls", "memories", "ms", "prompt_tokens", "cached_tokens", "completion_tokens", "dollars")
    report = json.loads(progress.read_text()) if progress.exists() else dict.fromkeys(keys, 0)
    for number, (date, messages) in enumerate(calls(history)):
        if number < report["calls"]:
            continue
        usage.reset()
        with Clock() as clock:
            try:
                result = memory.add(messages, user_id="user", metadata={"date": date})
                report["memories"] += len(result["results"])
                report["empty_calls"] += not result["results"]
            except LimitReached:
                raise
            except Exception as error:
                report["failed"] += len(messages)
                print(history["id"], "failed:", str(error)[:200], file=sys.stderr, flush=True)
        report["calls"] += 1
        report["ms"] += clock.ms
        report["prompt_tokens"] += usage.prompt
        report["cached_tokens"] += usage.cached
        report["completion_tokens"] += usage.completion
        report["dollars"] += usage.dollars
        progress.write_text(json.dumps(report))
    return report


def main():
    options = arguments()
    settings = {"llm": MODEL, "embedding": EMBEDDER, "vector_store": "qdrant", "nlp": True}
    output = Output(options, "mem0", "mem0ai", version("mem0ai"), settings)
    lock = threading.Lock()
    hosted = Hosted(f"mem0 {options.dataset}")

    def run(history):
        folder = home / "stores" / options.dataset / history["id"]
        folder.mkdir(parents=True, exist_ok=True)
        memory = open_memory(folder, hosted)
        report = ingest(memory, history, folder / "progress.json")
        records = []
        for question in history["questions"]:
            with Clock() as clock:
                found = memory.search(question["text"], filters={"user_id": "user"}, top_k=200)["results"]
            hits = [
                {"chars": len(hit["memory"]), "text": hit["memory"], "date": hit["metadata"]["date"], "spans": []}
                for hit in found
            ]
            records.append((question["id"], clock.ms, hits))
        size = disk(folder)
        memory.close() if hasattr(memory, "close") else None
        with lock:
            output.write(
                type="ingest",
                instance=history["id"],
                bytes=size,
                **report,
            )
            for question, ms, hits in records:
                output.query(question, ms, hits, 20)
            output.finish(history["id"])
        print(time.strftime("%H:%M:%S"), history["id"], report, flush=True)

    todo = [history for history in histories(options) if history["id"] not in output.done]
    with ThreadPoolExecutor(HISTORIES_AT_ONCE) as pool:
        list(pool.map(run, todo))


main()
