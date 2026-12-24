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
# The speed of the embedding models on the CPU. memoryd was measured with vectors that were computed before.
EMBEDDING = ROOT / "results" / "2026-12-24-9d43729aa7" / "summary.json"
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
# Where a system ran its embedding model. The others have none.
EMBEDDING_ON = {
    "release-bge": "CPU",
    "release-bge-reranked": "CPU",
    "memoryd-bge": "CPU",
    "bge-small": "GPU",
    "hybrid": "GPU",
    "longmemory-nomic": "GPU",
    "qmd": "GPU",
    "qmd-fast": "GPU",
    "mempalace": "not recorded",
    "basic-memory": "not recorded",
}
ALL = "all answerable"
# Of LoCoMo.
TURNS = 5882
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
                        key: round(value, 6) if isinstance(value, float) else [round(x, 6) for x in value]
                        for key, value in kept.items()
                    }
        target.write_text(json.dumps(scored) + "\n")
        report = json.loads((CACHE / f"answers-{dataset}.json").read_text())
        (folder / f"answers-{dataset}.json").write_text(json.dumps(report) + "\n")


def load(folder, dataset):
    """The scores of a folder. Where the four decimals of the older files end in a five, `rounding.json` has more of them,
    so that three decimals are always rounded from the measured value."""
    scored = json.loads((folder / f"{dataset}.json").read_text())
    path = folder / "rounding.json"
    more = json.loads(path.read_text())[dataset] if path.exists() else {}
    for system in scored["systems"]:
        for group in system["groups"]:
            for part in ("means", "differences"):
                for metric in group[part]:
                    key = "/".join([system["label"], group["split"], group["kind"], part, metric])
                    group[part][metric] = more.get(key, group[part][metric])
    return scored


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
        for version, commit in (("reworked", "f6183de"), ("final", "4906079"), ("release", "96b82c0")):
            groups = systems[label.replace("release", version)]["groups"]
            means = next(g for g in groups if g["split"] == "test" and g["kind"] == ALL)["means"]
            rows.append([NAMES[label], f"`{commit}`", *(f"{means[metric]:.3f}" for metric in METRICS)])
    return table(["", "commit", *METRICS.values()], rows)


def cost(scored):
    """Times as measured. For memoryd the time of its embedding model is added, which the other rows include."""
    model = next(m for m in json.loads(EMBEDDING.read_text())["models"] if m["name"] == "BAAI/bge-small-en-v1.5")["speed"]
    rows = []
    for system in scored["systems"]:
        label = system["label"]
        if label.startswith(("reworked", "final", "memoryd-reranked")):
            continue
        store, median, high = system["ingest_ms_total"] / 1000, system["query_ms_p50"], system["query_ms_p95"]
        cells = [f"{store:.1f}", f"{median:.1f}", f"{high:.1f}"]
        if EMBEDDING_ON.get(label) == "CPU":
            embedding, question = TURNS / model["passages_per_second"], model["question_ms"]
            cells = [
                f"{store:.1f} + {embedding:.1f} = {store + embedding:.1f}",
                f"{median:.1f} + {question:.1f} = {median + question:.1f}",
                f"{high:.1f} without the question",
            ]
        rows.append(
            [
                name(label),
                system["version"] or "as above",
                cells[0],
                f"{system['megabytes_total']:.0f}",
                str(system["failed_turns"]),
                *cells[1:],
                EMBEDDING_ON.get(label, "none"),
            ]
        )
    header = ["system", "version", "store, s", "disk, MB", "not stored", "query p50, ms", "query p95, ms"]
    return table([*header, "embedding on"], rows)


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
    scores = {dataset: load(folder, dataset) for dataset in TITLES}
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
