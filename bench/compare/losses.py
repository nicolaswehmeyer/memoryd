"""Counts for `docs/comparison.md`: where memoryd without vectors loses on LoCoMo.

    python losses.py ../results/compare-2026-12-24/losses.json

It reads what the adapters and `answers.py` left in the cache, and writes numbers only. Environment: `neutral.txt`.

`no_common_word`, development half, questions with an answer: how many marked turns share no word with their question,
after the English stop words and the stemming of `bm25s`, and for how many of these the fused baseline has the turn within
the first 4,000 characters.

`against_mem0`, single-hop and temporal questions of both halves: how many were answered correctly with the memories of
mem0 only, and with memoryd before the rework only. The first group is divided by what happened to the marked turns: one
or more is not among the 50 results; all are, but one or more is not within the first 4,000 characters; all are in the
text. A turn is in the text from 200 characters of it on, or half of it if it is shorter. `relative_date` counts the
temporal questions of the last class in which a marked turn has a word such as "yesterday", "last", "next" or "ago".
"""

import json
import re
import sys
from pathlib import Path

import Stemmer
from bm25s.stopwords import STOPWORDS_EN
from common import CACHE, speaker

BUDGET = 4000
RELATIVE = re.compile(r"\b(yesterday|today|tonight|tomorrow|last|next|ago)\b", re.IGNORECASE)
STEMMER = Stemmer.Stemmer("english")


def lines(name):
    with open(CACHE / name) as file:
        return [json.loads(line) for line in file if line.strip()]


def results(label):
    return {record["question"]: record["hits"] for record in lines(f"locomo.{label}.jsonl") if record["type"] == "query"}


def words(text):
    found = re.findall(r"\w\w+", text.lower())
    return set(STEMMER.stemWords([word for word in found if word not in STOPWORDS_EN]))


def characters(hits, history=None, budget=float("inf")):
    """How many characters of each turn are within the budget. With `history` a hit has the date and the speaker in front,
    as in the prompt."""
    found = {}
    for hit in hits:
        label = 0
        if history:
            first = hit["spans"][0]
            label = len("[2026-01-01] : \n\n") + len(speaker(history["sessions"][first["session"]]["turns"][first["turn"]]))
        for span in hit["spans"]:
            place = (span["session"], span["turn"])
            kept = min(span["chars"], budget - label - span["start"])
            if kept > 0:
                found[place] = found.get(place, 0) + kept
        budget -= hit["chars"] + label
        if budget <= 0:
            break
    return found


def main():
    histories = lines("locomo.jsonl")
    evidence = json.loads((CACHE / "locomo.evidence.json").read_text())
    asked = {
        question["id"]: (history, question)
        for history in histories
        for question in history["questions"]
        if question["answerable"]
    }

    def turn(id, place):
        session, number = place
        return asked[id][0]["sessions"][session]["turns"][number]["text"]

    def present(id, place, found):
        return found.get(place, 0) >= min(200, len(turn(id, place)) / 2)

    fused = results("hybrid")
    turns = apart = back = 0
    for id, (_, question) in asked.items():
        if question["split"] != "development":
            continue
        for place in map(tuple, evidence.get(id, [])):
            turns += 1
            if not words(question["text"]) & words(turn(id, place)):
                apart += 1
                back += present(id, place, characters(fused[id], budget=BUDGET))

    ours = {record["question"]: record["correct"] for record in lines("answers/locomo.memoryd.jsonl")}
    theirs = {record["question"]: record["correct"] for record in lines("answers/locomo.mem0.jsonl")}
    ids = [id for id, (_, question) in asked.items() if question["kind"] in ("single-hop", "temporal")]
    lost = [id for id in ids if theirs[id] and not ours[id]]
    hits = results("memoryd")
    classes = {"not_retrieved": 0, "cut_off": 0, "in_the_text": 0, "relative_date": 0}
    for id in lost:
        history, question = asked[id]
        places = [tuple(place) for place in evidence.get(id, [])]
        if not places or not all(place in characters(hits[id]) for place in places):
            classes["not_retrieved"] += 1
        elif not all(present(id, place, characters(hits[id], history, BUDGET)) for place in places):
            classes["cut_off"] += 1
        else:
            classes["in_the_text"] += 1
            if question["kind"] == "temporal" and any(RELATIVE.search(turn(id, place)) for place in places):
                classes["relative_date"] += 1
    report = {
        "no_common_word": {"turns": turns, "without": apart, "fused_brings_back": back},
        "against_mem0": {"only_mem0": len(lost), "only_memoryd": sum(ours[id] and not theirs[id] for id in ids), **classes},
    }
    Path(sys.argv[1]).write_text(json.dumps(report, indent=1) + "\n")


if __name__ == "__main__":
    main()
