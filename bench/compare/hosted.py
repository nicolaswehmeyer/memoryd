"""Calls to the hosted OpenAI API: every response is kept on disk, every token is counted, and there is a limit.

The key comes from the environment (`OPENAI_API_KEY`) and is written nowhere.
"""

import fcntl
import hashlib
import json
import os
import random
import sqlite3
import threading
import time

from common import CACHE
from openai import OpenAI, RateLimitError
from openai.types import CreateEmbeddingResponse
from openai.types.chat import ChatCompletion

# Dollars for a million tokens: input, cached input, output. From the price list on 2026-12-24,
# https://developers.openai.com/api/docs/pricing. The dated snapshots cost what their family does.
PRICES = {
    "gpt-4o-mini-2024-07-18": (0.15, 0.075, 0.60),
    "gpt-4o-2024-08-06": (2.50, 1.25, 10.00),
    "gpt-6-luna": (0.10, 0.01, 0.50),
    "text-embedding-3-small": (0.02, 0.02, 0.0),
}
LIMIT = float(os.environ.get("SPENDING_LIMIT", "38"))
LEDGER = CACHE / "spending.json"


class LimitReached(RuntimeError):
    pass


class Usage(threading.local):
    """What the calls of this thread used, cached responses included, as if they had been made now."""

    prompt = cached = completion = 0
    dollars = seconds = 0.0

    def reset(self):
        self.prompt = self.cached = self.completion = 0
        self.dollars = self.seconds = 0.0


usage = Usage()


def dollars(model, prompt, cached, completion):
    full, reduced, output = PRICES[model]
    return ((prompt - cached) * full + cached * reduced + completion * output) / 1e6


def spend(stage, amount):
    """Adds to the total of all processes and returns it."""
    with open(LEDGER, "a+") as file:
        fcntl.flock(file, fcntl.LOCK_EX)
        file.seek(0)
        ledger = json.loads(file.read() or "{}")
        ledger[stage] = ledger.get(stage, 0.0) + amount
        ledger["total"] = ledger.get("total", 0.0) + amount
        file.seek(0)
        file.truncate()
        file.write(json.dumps(ledger, indent=1))
        return ledger["total"]


def patiently(create, request):
    """Waits for the rate limit of the account, which says nothing about the system that is measured."""
    for _ in range(100):
        try:
            return create(**request)
        except RateLimitError as error:
            if error.code == "insufficient_quota":
                raise
            time.sleep(random.uniform(5, 25))
    return create(**request)


class Hosted:
    """The two calls everything here needs, with the signature of the client of OpenAI."""

    def __init__(self, stage):
        self.stage = stage
        self.client = OpenAI(max_retries=4, timeout=180)
        self.local = threading.local()

    def _store(self):
        if not hasattr(self.local, "store"):
            store = sqlite3.connect(CACHE / "responses.db", timeout=60)
            store.execute("PRAGMA journal_mode=WAL")
            store.execute("CREATE TABLE IF NOT EXISTS responses (key TEXT PRIMARY KEY, seconds REAL, body TEXT)")
            self.local.store = store
        return self.local.store

    def _call(self, kind, create, model, request):
        key = hashlib.sha256(json.dumps([kind, request], sort_keys=True, default=str).encode()).hexdigest()
        store = self._store()
        row = store.execute("SELECT seconds, body FROM responses WHERE key = ?", (key,)).fetchone()
        if row:
            seconds, body = row
        else:
            if spend(self.stage, 0.0) >= LIMIT:
                raise LimitReached(f"the limit of {LIMIT} dollars is reached")
            start = time.perf_counter()
            body = patiently(create, request).model_dump_json()
            seconds = time.perf_counter() - start
        used = json.loads(body)["usage"]
        prompt, completion = used["prompt_tokens"], used.get("completion_tokens") or 0
        cached = (used.get("prompt_tokens_details") or {}).get("cached_tokens") or 0
        cost = dollars(model, prompt, cached, completion)
        if not row:
            spend(self.stage, cost)
            with store:
                store.execute("INSERT OR REPLACE INTO responses VALUES (?, ?, ?)", (key, seconds, body))
        usage.prompt += prompt
        usage.cached += cached
        usage.completion += completion
        usage.dollars += cost
        usage.seconds += seconds
        return body

    def chat(self, **request):
        body = self._call("chat", self.client.chat.completions.create, request["model"], request)
        return ChatCompletion.model_validate_json(body)

    def embeddings(self, **request):
        body = self._call("embeddings", self.client.embeddings.create, request["model"], request)
        return CreateEmbeddingResponse.model_validate_json(body)
