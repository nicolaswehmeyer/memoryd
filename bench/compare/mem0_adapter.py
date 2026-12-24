"""mem0, the open-source library, with a local model behind an OpenAI-compatible server.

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
os.environ.update(MEM0_TELEMETRY="False", MEM0_DIR=str(home / "mem0"), OPENAI_API_KEY="local")

from mem0 import Memory

LLM_URL = os.environ.get("LLM_URL", "http://127.0.0.1:18080/v1")
EMBEDDING_URL = os.environ.get("NOMIC_URL", "http://127.0.0.1:18081/v1")
MODEL = os.environ.get("LLM_NAME", "qwen4-35b-a3b")
HISTORIES_AT_ONCE = int(os.environ.get("HISTORIES_AT_ONCE", "8"))
DATES = (
    "Every message starts with the date on which it was written, in brackets. Resolve relative dates such as "
    "'yesterday' or 'last week' against that date and never against the current date, and write the resolved date "
    "into the memory."
)


class Usage(threading.local):
    """Tokens of the calls this thread made."""

    prompt = 0
    completion = 0


usage = Usage()


def count_tokens(memory):
    create = memory.llm.client.chat.completions.create

    def counted(*args, **kwargs):
        response = create(*args, **kwargs)
        usage.prompt += response.usage.prompt_tokens
        usage.completion += response.usage.completion_tokens
        return response

    memory.llm.client.chat.completions.create = counted


def open_memory(folder):
    memory = Memory.from_config(
        {
            "llm": {
                "provider": "openai",
                "config": {"model": MODEL, "openai_base_url": LLM_URL, "temperature": 0.1, "max_tokens": 4000},
            },
            "embedder": {
                "provider": "openai",
                "config": {"model": "nomic-embed-text", "openai_base_url": EMBEDDING_URL, "embedding_dims": 768},
            },
            "vector_store": {
                "provider": "qdrant",
                "config": {"path": str(folder / "qdrant"), "on_disk": True, "embedding_model_dims": 768},
            },
            "history_db_path": str(folder / "history.db"),
            "custom_instructions": DATES,
        }
    )
    count_tokens(memory)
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


def ingest(memory, history):
    failed = empty = added = 0
    usage.prompt = usage.completion = 0
    for date, messages in calls(history):
        try:
            result = memory.add(messages, user_id="user", metadata={"date": date})
            added += len(result["results"])
            empty += not result["results"]
        except Exception as error:
            failed += len(messages)
            print(history["id"], "failed:", str(error)[:200], file=sys.stderr, flush=True)
    return {"failed": failed, "empty_calls": empty, "memories": added}


def main():
    options = arguments()
    settings = {"llm": MODEL, "embedding": "nomic-embed-text-v1.5 f16", "vector_store": "qdrant", "nlp": True}
    output = Output(options, "mem0", "mem0ai", version("mem0ai"), settings)
    lock = threading.Lock()

    def run(history):
        folder = home / "stores" / options.dataset / history["id"]
        folder.mkdir(parents=True, exist_ok=True)
        memory = open_memory(folder)
        report_file = folder / "ingest.json"
        if report_file.exists():
            report = json.loads(report_file.read_text())
        else:
            with Clock() as clock:
                report = ingest(memory, history)
            report.update(ms=clock.ms, prompt_tokens=usage.prompt, completion_tokens=usage.completion)
            report_file.write_text(json.dumps(report))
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
