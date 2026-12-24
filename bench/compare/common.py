"""What every adapter shares: the exported histories, the lines of a result, and finding turns in returned text.

`bench/src/compare.rs` describes the lines and scores them.
"""

import argparse
import hashlib
import json
import os
import time
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CACHE = ROOT / ".cache" / "compare"
DEPTH = 50


def isolate(system):
    """Gives a system a home of its own, so that it neither reads nor writes the user's files, and turns telemetry off.

    Has to run before the system is imported.
    """
    home = Path(os.environ.get("MEMORYD_COMPARE_HOME", "/tmp/memoryd-compare")) / system
    home.mkdir(parents=True, exist_ok=True)
    os.environ.update(
        HOME=str(home),
        HF_HOME=str(ROOT / ".cache" / "huggingface"),
        ANONYMIZED_TELEMETRY="False",
        DO_NOT_TRACK="1",
        HF_HUB_DISABLE_TELEMETRY="1",
        TOKENIZERS_PARALLELISM="false",
    )
    return home


def arguments():
    parser = argparse.ArgumentParser()
    parser.add_argument("dataset", choices=["locomo", "longmemeval"])
    parser.add_argument("--sample", type=int, help="only this many histories, chosen by a hash of their ids")
    parser.add_argument("--jobs", type=int, default=1, help="processes, each with a share of the histories")
    parser.add_argument("--shard", type=int, default=0, help="which share")
    return parser.parse_args()


def order(instance_id):
    """A fixed random order of the histories."""
    return hashlib.sha256(f"sample:{instance_id}".encode()).hexdigest()


def histories(options):
    with open(CACHE / f"{options.dataset}.jsonl") as lines:
        all_histories = [json.loads(line) for line in lines]
    if options.sample:
        chosen = sorted(all_histories, key=lambda history: order(history["id"]))[: options.sample]
        ids = {history["id"] for history in chosen}
        all_histories = [history for history in all_histories if history["id"] in ids]
    return all_histories[options.shard :: options.jobs]


class Output:
    """Writes a result file and continues one that was interrupted, history by history."""

    def __init__(self, options, label, name, version, settings, default_budget=None):
        shard = f".part{options.shard}" if options.jobs > 1 else ""
        self.path = CACHE / f"{options.dataset}.{label}{shard}.jsonl"
        self.done = set()
        kept = []
        if self.path.exists():
            pending = []
            for line in self.path.read_text().splitlines():
                record = json.loads(line)
                pending.append(line)
                if record["type"] == "done":
                    self.done.add(record["instance"])
                    kept += pending
                    pending = []
        self.file = open(self.path, "w")
        if kept:
            self.file.write("\n".join(kept) + "\n")
        else:
            self.write(
                type="system", name=name, version=version, settings=settings, default_budget=default_budget
            )

    def write(self, **record):
        self.file.write(json.dumps(record) + "\n")

    def finish(self, instance):
        self.write(type="done", instance=instance)
        self.file.flush()

    def ingest(self, instance, ms, size, failed=0):
        self.write(type="ingest", instance=instance, ms=ms, bytes=size, failed=failed)

    def query(self, question, ms, hits, default_hits):
        self.write(type="query", question=question, ms=ms, hits=hits, default_hits=default_hits)


class Clock:
    def __enter__(self):
        self.start = time.perf_counter()
        return self

    def __exit__(self, *_):
        self.ms = (time.perf_counter() - self.start) * 1000


def disk(path):
    path = Path(path)
    if path.is_file():
        return path.stat().st_size
    return sum(file.stat().st_size for file in path.rglob("*") if file.is_file())


def attributed(turn):
    """A turn as a line of a transcript: with the name of its speaker, if it has one."""
    return f"{turn['author']}: {turn['text']}" if turn["author"] else turn["text"]


def turn_hit(session, turn, text, content):
    """A hit for a whole turn, where `text` is what was stored and `content` the turn itself."""
    start = text.index(content)
    return {
        "chars": len(text),
        "text": text,
        "spans": [{"session": session, "turn": turn, "start": start, "chars": len(content)}],
    }


@dataclass
class Transcript:
    """A session as one text, with the place of every turn in it."""

    session: int
    text: str = ""
    places: list = field(default_factory=list)

    def add_heading(self, text):
        self.text += text

    def add(self, before, text, after):
        self.text += before
        self.places.append((len(self.text), len(self.text) + len(text)))
        self.text += text + after

    @classmethod
    def align(cls, session, text, turns):
        """A transcript another program wrote: every turn is looked up behind the one before it."""
        transcript = cls(session, text)
        whole, positions = squeeze(text)
        after = 0
        for turn in turns:
            words, _ = squeeze(turn["text"])
            start = whole.find(words, after) if words else -1
            if start < 0:
                transcript.places.append((0, 0))
                continue
            after = start + len(words)
            transcript.places.append((positions[start], positions[after - 1] + 1))
        return transcript

    def spans(self, start, end):
        """The turns between two places, relative to the first."""
        found = []
        for turn, (first, last) in enumerate(self.places):
            low, high = max(first, start), min(last, end)
            if low < high:
                found.append({"session": self.session, "turn": turn, "start": low - start, "chars": high - low})
        return found

    def hit(self, text):
        """A hit for returned text, which may differ from the transcript in white space."""
        start = self.text.find(text)
        if start >= 0:
            return {"chars": len(text), "text": text, "spans": self.spans(start, start + len(text))}
        words, places = squeeze(text)
        whole, positions = self._squeezed()
        start = whole.find(words)
        if start >= 0 and words:
            first, last = positions[start], positions[start + len(words) - 1] + 1
            return {"chars": len(text), "text": text, "spans": self.spans(first, last)}
        return {"chars": len(text), "text": text, "spans": self._line_by_line(text)}

    def _line_by_line(self, text):
        """For text with something added between the lines: every line is looked up by itself."""
        whole, positions = self._squeezed()
        by_turn = {}
        offset = 0
        for line in text.splitlines(keepends=True):
            words, _ = squeeze(line)
            start = whole.find(words) if len(words) >= 12 else -1
            if start >= 0:
                first, last = positions[start], positions[start + len(words) - 1] + 1
                for span in self.spans(first, last):
                    known = by_turn.setdefault(span["turn"], {**span, "start": offset, "chars": 0})
                    known["chars"] += span["chars"]
            offset += len(line)
        return list(by_turn.values())

    def _squeezed(self):
        if not hasattr(self, "_cache"):
            self._cache = squeeze(self.text)
        return self._cache


def squeeze(text):
    """The text without white space, and where each remaining character was."""
    kept = [(character, place) for place, character in enumerate(text) if not character.isspace()]
    return "".join(character for character, _ in kept), [place for _, place in kept]


def speaker(turn):
    return turn["author"] or turn["role"].capitalize()


def merge(options, label):
    """Joins the parts written by several processes."""
    parts = sorted(CACHE.glob(f"{options.dataset}.{label}.part*.jsonl"))
    lines = []
    for index, part in enumerate(parts):
        own = part.read_text().splitlines()
        lines += own if index == 0 else own[1:]
    (CACHE / f"{options.dataset}.{label}.jsonl").write_text("\n".join(lines) + "\n")
