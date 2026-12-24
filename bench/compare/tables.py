"""Writes the tables of `docs/comparison.md` from the files in a results folder.

    python tables.py ../results/compare-2026-12-24            # tables between the markers of the document
    python tables.py ../results/compare-2026-12-24 --collect  # first take the scores from the cache

`--collect` needs the result files of all adapters and the reports of `answers_report.py` in the cache.
"""

import argparse
import json
import subprocess
from pathlib import Path

from common import CACHE, ROOT

DOCUMENT = ROOT.parent / "docs" / "comparison.md"
REFERENCE = "release-bge"
NAMES = {
    "release": "memoryd, words only",
    "release-bge": "memoryd + bge-small",
    "release-bge-reranked": "memoryd + bge-small + reranker",
    "release-bge:library": "memoryd + bge-small (release)",
    "final": "second version, words only",
    "final-bge": "second version + bge-small",
    "final-bge-reranked": "second version + bge-small + reranker",
    "final:library": "second version, words only",
    "final-bge:library": "second version + bge-small",
    "final-bge-reranked:library": "second version + bge-small + reranker",
    "reworked": "first version, words only",
    "reworked-bge": "first version + bge-small",
    "reworked-bge-reranked": "first version + bge-small + reranker",
    "memoryd": "memoryd before the rework",
    "memoryd:default": "memoryd before the rework, ten hits",
    "memoryd-bge": "memoryd before the rework + bge-small",
    "memoryd-reranked": "memoryd before the rework + bge-reranker-v2-m3",
    "fts5": "plain FTS5",
    "bm25s": "bm25s",
    "bge-small": "bge-small in Chroma",
    "hybrid": "bm25s + bge-small, RRF",
    "mempalace": "MemPalace",
    "longmemory": "LongMemory, built-in hashing",
    "longmemory-nomic": "LongMemory + nomic-embed-text",
    "qmd": "qmd",
    "qmd-fast": "qmd without expansion and reranker",
    "basic-memory": "Basic Memory",
    "mem0": "mem0",
    "oracle": "the marked evidence",
    "nothing": "no context",
}
METRICS = {
    "session.all@5": "sessions all@5",
    "turn.share@10": "turns share@10",
    "turn.ndcg@10": "turns nDCG@10",
    "filled.turn.share": "evidence in 4000 characters",
}
KINDS = {
    "locomo": ["multi-hop", "open-domain", "single-hop", "temporal", "adversarial"],
    "longmemeval": [
        "knowledge-update",
        "multi-session",
        "single-session-assistant",
        "single-session-preference",
        "single-session-user",
        "temporal-reasoning",
    ],
}
ALL = "all answerable"
TITLES = {"locomo": "LoCoMo", "longmemeval": "LongMemEval-S (cleaned)"}


def name(system):
    base, _, common = system.partition("+common")
    return NAMES[base] + (", every turn with date and speaker" if system.endswith("+common") else "")


def collect(folder, scorer):
    folder.mkdir(parents=True, exist_ok=True)
    for dataset in TITLES:
        order = [REFERENCE, *(label for label in NAMES if label != REFERENCE)]
        files = [CACHE / f"{dataset}.{label}.jsonl" for label in order if ":" not in label and label != "mem0"]
        files = [str(file) for file in files if file.exists()]
        target = folder / f"{dataset}.json"
        command = [*scorer, "score", dataset, *files, "--json", str(target)]
        subprocess.run(command, check=True, cwd=ROOT.parent, stdout=subprocess.DEVNULL)
        scored = json.loads(target.read_text())
        for system in scored["systems"]:
            for group in system["groups"]:
                for part in ("means", "differences"):
                    kept = {key: value for key, value in group[part].items() if key in METRICS}
                    group[part] = {
                        key: round(value, 4) if isinstance(value, float) else [round(x, 4) for x in value]
                        for key, value in kept.items()
                    }
        target.write_text(json.dumps(scored) + "\n")
        report = json.loads((CACHE / f"answers-{dataset}.json").read_text())
        (folder / f"answers-{dataset}.json").write_text(json.dumps(report) + "\n")


def interval(value, sign=False):
    mark = "+" if sign else ""
    return f"{value[0]:{mark}.3f} ({value[1]:{mark}.3f} to {value[2]:{mark}.3f})"


def table(header, rows):
    lines = ["| " + " | ".join(header) + " |", "|---|" + "---:|" * (len(header) - 1)]
    return "\n".join(lines + ["| " + " | ".join(row) + " |" for row in rows]) + "\n"


def retrieval(scored, split, wanted):
    dataset = scored["dataset"]
    full = max(system["questions"] for system in scored["systems"])
    rows, by_kind = [], []
    for system in scored["systems"]:
        if (system["questions"] == full) != wanted or system["label"].startswith(("reworked", "final")):
            continue
        groups = {group["kind"]: group for group in system["groups"] if group["split"] == split}
        group = groups[ALL]
        cells = [name(system["label"]), str(group["questions"])]
        for metric in METRICS:
            cell = f"{group['means'][metric]:.3f}"
            if system["label"] != REFERENCE:
                _, low, high = group["differences"][metric]
                cell = f"{cell} ({group['differences'][metric][0]:+.3f}, {low:+.3f} to {high:+.3f})"
            cells.append(cell)
        rows.append(cells)
        means = [groups[kind]["means"].get("filled.turn.share") if kind in groups else None for kind in KINDS[dataset]]
        by_kind.append([name(system["label"]), *("-" if mean is None else f"{mean:.3f}" for mean in means)])
    text = table(["system", "questions", *METRICS.values()], rows)
    if wanted:
        text += "\nEvidence in 4000 characters by question type:\n\n" + table(["system", *KINDS[dataset]], by_kind)
    return text


def runs(scored):
    systems = {system["label"]: system for system in scored["systems"]}
    rows = []
    for label in ("release", "release-bge", "release-bge-reranked"):
        for version, commit in (("reworked", "6b650f8"), ("final", "ce62a62"), ("release", "33b8894")):
            groups = systems[label.replace("release", version)]["groups"]
            means = next(g for g in groups if g["split"] == "test" and g["kind"] == ALL)["means"]
            rows.append([NAMES[label], f"`{commit}`", *(f"{means[metric]:.3f}" for metric in METRICS)])
    return table(["", "commit", *METRICS.values()], rows)


def cost(scored):
    rows = []
    for system in scored["systems"]:
        if system["label"].startswith(("reworked", "final", "memoryd-reranked")):
            continue
        rows.append(
            [
                name(system["label"]),
                system["version"] or "as above",
                f"{system['ingest_ms_total'] / 1000:.1f}",
                f"{system['megabytes_total']:.0f}",
                str(system["failed_turns"]),
                f"{system['query_ms_p50']:.1f}",
                f"{system['query_ms_p95']:.1f}",
            ]
        )
    return table(["system", "version", "store, s", "disk, MB", "not stored", "query p50, ms", "query p95, ms"], rows)


def answers(report):
    dataset = report["dataset"]
    kinds = [kind for kind in KINDS[dataset] if kind != "adversarial"]
    header = ["system", "accuracy", "minus mem0", *kinds]
    if dataset == "locomo":
        header += ["adversarial refused", "word F1", "without wrong keys"]
    rows = []
    for row in report["rows"]:
        label = name(row["id"])
        if row["id"].startswith(("final", "reworked")) and ":" not in row["id"]:
            label += ", common format"
        cells = [label, interval(row["accuracy"])]
        cells.append("-" if row["id"] == "mem0" else interval(row["difference"], sign=True))
        cells += [f"{row['by_type'][kind][0]:.3f}" for kind in kinds]
        if dataset == "locomo":
            cells += [f"{row['unanswerable'][0]:.3f}", f"{row['f1']:.3f}"]
            cells.append(f"{row['accuracy_without_wrong_keys'][0]:.3f}")
        rows.append(cells)
    return table(header, rows)


def strict(report):
    kinds = [kind for kind in KINDS["locomo"] if kind != "adversarial"]
    rows = [
        [name(row["id"]), interval(row["accuracy"]), interval(row["difference"], sign=True)]
        + [f"{row['by_type'][kind]:.3f}" for kind in kinds]
        for row in report["strict"]
    ]
    second = report["second_judge"]
    return (
        table(["system", "accuracy, stricter judge", "minus mem0", *kinds], rows)
        + f"\nOn {second['answers']} random answers of all systems the two judges agree on {second['same']:.3f}. Only the "
        f"usual one says correct for {second['only_first']:.3f}, only the stricter one for {second['only_second']:.3f}.\n"
    )


def writing(reports):
    rows = []
    for dataset, report in reports.items():
        write = next(row for row in report["rows"] if row["id"] == "mem0")["write"]
        rows.append(
            [
                f"mem0, {TITLES[dataset]}",
                f"{write['calls']:,}",
                f"{write['prompt_tokens'] / 1e6:.1f}",
                f"{write['cached_tokens'] / 1e6:.1f}",
                f"{write['completion_tokens'] / 1e6:.1f}",
                f"{write['dollars']:.2f}",
                f"{write['seconds']:,.0f}",
                f"{write['memories']:,}",
                str(write["failed"]),
            ]
        )
    header = ["", "model calls", "tokens in, M", "of these cached, M", "tokens out, M", "dollars"]
    return table([*header, "seconds, summed", "memories", "messages not stored"], rows)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("--collect", action="store_true")
    parser.add_argument("--scorer", nargs="+", default=["cargo", "run", "--release", "-qp", "memoryd-bench", "--"])
    options = parser.parse_args()
    folder = options.folder.resolve()
    if options.collect:
        collect(folder, options.scorer)
    scores = {dataset: json.loads((folder / f"{dataset}.json").read_text()) for dataset in TITLES}
    reports = {dataset: json.loads((folder / f"answers-{dataset}.json").read_text()) for dataset in TITLES}
    parts = {}
    for dataset, scored in scores.items():
        parts[f"{dataset}-test"] = retrieval(scored, "test", True)
        parts[f"{dataset}-development"] = retrieval(scored, "development", True)
        parts[f"{dataset}-runs"] = runs(scored)
        parts[f"{dataset}-answers"] = answers(reports[dataset])
    parts["longmemeval-sample"] = retrieval(scores["longmemeval"], "test", False)
    parts["cost"] = cost(scores["locomo"])
    parts["strict"] = strict(reports["locomo"])
    parts["writing"] = writing(reports)
    text = DOCUMENT.read_text()
    for key, part in parts.items():
        begin, end = f"<!-- {key}: begin -->\n", f"<!-- {key}: end -->"
        before, found, rest = text.partition(begin)
        _, closed, after = rest.partition(end)
        if not (found and closed):
            raise SystemExit(f"{DOCUMENT} has no place for {key}")
        text = f"{before}{begin}\n{part}\n{end}{after}"
    DOCUMENT.write_text(text)


if __name__ == "__main__":
    main()
