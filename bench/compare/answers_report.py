"""Tables of the answers: accuracy with intervals, by question type, cost, and how far the judge can be trusted.

    python answers_report.py locomo memoryd fts5 hybrid mem0 --json out.json

The first system is what the others are compared with. For LoCoMo the accuracy is also given without the questions whose
answer key is wrong according to github.com/dial481/locomo-audit (CC BY-NC 4.0, fetched and not kept here).
"""

import argparse
import hashlib
import json
import random
import statistics
import urllib.request
from concurrent.futures import ThreadPoolExecutor

from answers import FOLDER, judge_as_longmemeval, load
from common import CACHE
from hosted import Hosted

AUDIT = "https://raw.githubusercontent.com/dial481/locomo-audit/35ec91f846612e4b312857f7b46ef283a50571ec/errors.json"
AUDIT_SHA256 = "f298ef46263fada20688a1d672be37d4f488c6da3b19343eea55ae5c1b5fe55e"
# Everything but a wrong citation makes the expected answer itself wrong or doubtful.
HARMLESS = {"WRONG_CITATION"}
ROUNDS = 5000


def wrong_keys(histories):
    """Ids of the questions the audit objects to."""
    path = CACHE / "locomo-audit.json"
    if not path.exists():
        path.write_bytes(urllib.request.urlopen(AUDIT).read())
    content = path.read_bytes()
    if hashlib.sha256(content).hexdigest() != AUDIT_SHA256:
        raise SystemExit("the audit has changed")
    by_place = {}
    for number, history in enumerate(histories):
        for index, question in enumerate(history["questions"]):
            by_place[f"locomo_{number}_qa{index}"] = question
    found = set()
    for error in json.loads(content):
        question = by_place[error["question_id"]]
        if question["text"].strip() != error["question"].strip():
            raise SystemExit(f"{error['question_id']} is another question here")
        if error["error_type"] not in HARMLESS:
            found.add(question["id"])
    return found


def interval(values):
    """Mean and 95% interval from a bootstrap over the questions."""
    if not values:
        return None
    chance = random.Random(1)
    means = sorted(statistics.fmean(chance.choices(values, k=len(values))) for _ in range(ROUNDS))
    return [statistics.fmean(values), means[int(0.025 * ROUNDS)], means[int(0.975 * ROUNDS) - 1]]


def read(dataset, system):
    path = FOLDER / f"{dataset}.{system.replace(':', '-')}.jsonl"
    return {record["question"]: record for record in map(json.loads, path.read_text().rstrip("\n").split("\n"))}


def write_side(dataset, system, questions):
    """What storing the histories took, from the file of the adapter."""
    path = CACHE / f"{dataset}.{system.split(':')[0].removesuffix('+common')}.jsonl"
    total = {}
    if not path.exists():
        return total
    for record in map(json.loads, path.read_text().rstrip("\n").split("\n")):
        if record["type"] == "ingest":
            total["seconds"] = total.get("seconds", 0) + record["ms"] / 1000
            for key in ("prompt_tokens", "cached_tokens", "completion_tokens", "dollars", "failed", "calls", "memories"):
                total[key] = total.get(key, 0) + record.get(key, 0)
        elif record["type"] == "query" and record["question"] in questions:
            total.setdefault("search_ms", []).append(record["ms"])
    if "search_ms" in total:
        total["search_ms"] = statistics.fmean(total["search_ms"])
    return total


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("dataset", choices=["locomo", "longmemeval"])
    parser.add_argument("systems", nargs="+")
    parser.add_argument("--json")
    parser.add_argument("--second-judge", type=int, default=0, help="how many answers a stricter judge sees as well")
    parser.add_argument("--strict", nargs="*", default=[], help="systems of which the stricter judge sees all answers")
    parser.add_argument("--audit", type=int, default=0, help="print this many judged answers for a person to check")
    options = parser.parse_args()
    histories = load(options.dataset, None)
    questions = {question["id"]: question for history in histories for question in history["questions"]}
    flawed = wrong_keys(histories) if options.dataset == "locomo" else set()
    answers = {system: read(options.dataset, system) for system in options.systems}
    # Only questions every system has an answer for, so that all rows are about the same.
    common = set.intersection(*(set(records) for records in answers.values()))
    asked = sorted(id for id in common if questions[id]["answerable"])
    refused = sorted(id for id in common if not questions[id]["answerable"])
    kinds = sorted({questions[id]["kind"] for id in asked})
    first = answers[options.systems[0]]

    rows = []
    for system, records in answers.items():
        right = lambda ids, records=records: [float(records[id]["correct"]) for id in ids]
        row = {
            "id": system,
            "questions": len(asked),
            "accuracy": interval(right(asked)),
            "difference": interval([float(records[id]["correct"]) - float(first[id]["correct"]) for id in asked]),
            "by_type": {
                kind: interval(right([id for id in asked if questions[id]["kind"] == kind])) for kind in kinds
            },
            "unanswerable": interval(right(refused)),
            "context_chars": statistics.fmean(records[id]["context_chars"] for id in asked),
            "answer_prompt_tokens": statistics.fmean(records[id]["prompt_tokens"] for id in asked),
            "answer_seconds": statistics.median(records[id]["seconds"] for id in asked),
            "write": write_side(options.dataset, system, common),
        }
        if options.dataset == "locomo":
            row["f1"] = statistics.fmean(records[id]["f1"] for id in asked)
            row["accuracy_without_wrong_keys"] = interval(right([id for id in asked if id not in flawed]))
        rows.append(row)

    show = lambda value: "-" if value is None else f"{value[0]:.3f} ({value[1]:.3f} to {value[2]:.3f})"
    print(f"\n{options.dataset}: {len(asked)} answerable questions, {len(refused)} others\n")
    print("| system | accuracy | difference | " + " | ".join(kinds) + " | unanswerable | F1 | without wrong keys |")
    print("|---|---:|---:|" + "---:|" * (len(kinds) + 3))
    for row in rows:
        difference = "-" if row["id"] == options.systems[0] else show(row["difference"])
        by_type = " | ".join(f"{row['by_type'][kind][0]:.3f}" for kind in kinds)
        unanswerable = "-" if row["unanswerable"] is None else f"{row['unanswerable'][0]:.3f}"
        f1 = f"{row['f1']:.3f}" if "f1" in row else "-"
        clean = f"{row['accuracy_without_wrong_keys'][0]:.3f}" if "f1" in row else "-"
        print(f"| {row['id']} | {show(row['accuracy'])} | {difference} | {by_type} | {unanswerable} | {f1} | {clean} |")
    print("\n| system | context, characters | prompt, tokens | write, tokens | write, s | write, $ | search, ms | not stored |")
    print("|---|---:|---:|---:|---:|---:|---:|---:|")
    for row in rows:
        write = row["write"]
        tokens = write.get("prompt_tokens", 0) + write.get("completion_tokens", 0)
        print(
            f"| {row['id']} | {row['context_chars']:.0f} | {row['answer_prompt_tokens']:.0f} | {tokens} | "
            f"{write.get('seconds', 0):.0f} | {write.get('dollars', 0):.2f} | {write.get('search_ms', 0):.1f} | "
            f"{write.get('failed', 0)} |"
        )

    result = {"dataset": options.dataset, "rows": rows, "wrong_keys": len(flawed & set(asked))}
    pool = sorted((system, id) for system in answers for id in asked if system not in ("oracle", "nothing"))
    chance = random.Random(7)
    if options.second_judge:
        hosted = Hosted("second judge")
        pairs = []
        for system, id in chance.sample(pool, options.second_judge):
            record = answers[system][id]
            strict = judge_as_longmemeval(hosted, "gpt-4o-2024-08-06", questions[id], record["answer"])
            pairs.append((record["correct"], strict))
        same = sum(a == b for a, b in pairs) / len(pairs)
        lenient = sum(a and not b for a, b in pairs) / len(pairs)
        harsh = sum(b and not a for a, b in pairs) / len(pairs)
        result["second_judge"] = {"answers": len(pairs), "same": same, "only_first": lenient, "only_second": harsh}
        print(f"\nSecond judge on {len(pairs)} answers: same verdict {same:.3f}, only the first says correct "
              f"{lenient:.3f}, only the second {harsh:.3f}")
    if options.strict:
        hosted = Hosted("second judge")
        verdicts = {}

        def strict(item):
            system, id = item
            response = answers[system][id]["answer"]
            return float(judge_as_longmemeval(hosted, "gpt-4o-2024-08-06", questions[id], response))

        with ThreadPoolExecutor(24) as pool_of_threads:
            for system in options.strict:
                verdicts[system] = list(pool_of_threads.map(strict, [(system, id) for id in asked]))
        base = verdicts[options.strict[0]]
        print("\n| system | accuracy with the stricter judge | difference | " + " | ".join(kinds) + " |")
        print("|---|---:|---:|" + "---:|" * len(kinds))
        result["strict"] = []
        for system, values in verdicts.items():
            difference = interval([a - b for a, b in zip(values, base)])
            by_type = {
                kind: statistics.fmean(v for v, id in zip(values, asked) if questions[id]["kind"] == kind)
                for kind in kinds
            }
            row = {"id": system, "accuracy": interval(values), "difference": difference, "by_type": by_type}
            result["strict"].append(row)
            cells = " | ".join(f"{by_type[kind]:.3f}" for kind in kinds)
            print(f"| {system} | {show(row['accuracy'])} | {show(difference)} | {cells} |")
    if options.audit:
        print("\n| system | question | expected | answer | verdict |\n|---|---|---|---|---|")
        for system, id in chance.sample(pool, options.audit):
            record, question = answers[system][id], questions[id]
            cells = [system, question["text"], question["answer"], record["answer"][:300]]
            cells = [cell.replace("|", "/").replace("\n", " ") for cell in cells]
            print("| " + " | ".join(cells) + f" | {'correct' if record['correct'] else 'wrong'} |")
    if options.json:
        with open(options.json, "w") as file:
            json.dump(result, file, indent=1)


if __name__ == "__main__":
    main()
