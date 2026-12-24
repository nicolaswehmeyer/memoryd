"""Answers from what each system returned, and a verdict on every answer.

Every system gets the same prompt, the same model and the same number of characters: its hits from the first on until
4000 characters are full, each with the date of its session, in the order of their dates. `oracle` gets the turns
the benchmark marks as evidence and `nothing` an empty context, as the upper and the lower end.

LoCoMo follows the evaluation most results are reported with (gpt-4o-mini answers and judges, adversarial questions
left out), LongMemEval its own code (gpt-4o-2024-08-06 judges); its paper also has gpt-4o answer. The prompts are in
`prompts.py`. Adversarial questions of LoCoMo are asked too and judged with the prompt LongMemEval has for questions
without an answer, but are a row of their own.
"""

import argparse
import collections
import json
import re
import string
import threading
import time
from concurrent.futures import ThreadPoolExecutor

import prompts
import Stemmer
from common import CACHE, order
from hosted import Hosted, usage

for template in (prompts.LOCOMO_ANSWER, prompts.LONGMEMEVAL_ANSWER):
    assert "{context}" in template and "{question}" in template
MODELS = {"locomo": "gpt-4o-mini-2024-07-18", "longmemeval": "gpt-4o-2024-08-06"}
BUDGET = 4000
FOLDER = CACHE / "answers"


def answer_question(hosted, dataset, question, excerpts):
    excerpts = excerpts or "(none)"
    if dataset == "locomo":
        role, prompt = "system", prompts.LOCOMO_ANSWER.format(context=excerpts, question=question["text"])
    else:
        date = question["time"][:16].replace("T", " ")
        role = "user"
        prompt = prompts.LONGMEMEVAL_ANSWER.format(context=excerpts, date=date, question=question["text"])
    result = hosted.chat(
        model=MODELS[dataset], messages=[{"role": role, "content": prompt}], temperature=0, seed=1, max_tokens=500
    )
    return (result.choices[0].message.content or "").strip()


def judge_as_longmemeval(hosted, model, question, response):
    kind, answer = question["kind"], question["answer"]
    template = prompts.LONGMEMEVAL_JUDGE
    if not question["answerable"]:
        template = prompts.LONGMEMEVAL_JUDGE_UNANSWERABLE
        # LoCoMo has no explanation for its adversarial questions.
        answer = answer or "Nothing like this was said about the person the question asks about."
    elif kind in ("temporal", "temporal-reasoning"):
        template = prompts.LONGMEMEVAL_JUDGE_TEMPORAL
    elif kind == "knowledge-update":
        template = prompts.LONGMEMEVAL_JUDGE_UPDATE
    elif kind == "single-session-preference":
        template = prompts.LONGMEMEVAL_JUDGE_PREFERENCE
    prompt = template.format(question["text"], answer, response)
    result = hosted.chat(
        model=model, messages=[{"role": "user", "content": prompt}], temperature=0, seed=1, max_tokens=10
    )
    return "yes" in result.choices[0].message.content.lower()


def judge_as_locomo(hosted, question, response):
    prompt = prompts.LOCOMO_JUDGE.format(
        question=question["text"], gold_answer=question["answer"], generated_answer=response
    )
    result = hosted.chat(
        model=MODELS["locomo"],
        messages=[{"role": "user", "content": prompt}],
        response_format={"type": "json_object"},
        temperature=0,
        seed=1,
    )
    return json.loads(result.choices[0].message.content)["label"].upper() == "CORRECT"


def judge(hosted, dataset, question, response):
    if dataset == "locomo" and question["answerable"]:
        return judge_as_locomo(hosted, question, response)
    return judge_as_longmemeval(hosted, MODELS[dataset], question, response)


def rendered(hit, history):
    """An excerpt as its system returned it, with the date of the session, and with the speaker where it is a single
    turn that does not name him."""
    if "date" in hit:
        return [(hit["date"], f"[{hit['date']}] {hit['text']}")]
    span = hit["spans"][0]
    session = history["sessions"][span["session"]]
    date, text = session["time"][:10], hit["text"].strip()
    if len(hit["spans"]) == 1:
        turn = session["turns"][span["turn"]]
        name = turn["author"] or turn["role"].capitalize()
        if name not in text[: len(name) + 14]:
            text = f"{name}: {text}"
    return [(date, f"[{date}] {text}")]


LABEL = re.compile(r"^(\[\d{4}-\d\d-\d\d [^\]]*\] |- \*\*[^*]*:\*\* )")


def turn_by_turn(hit, history):
    """The same words with date and speaker in front of every turn, in one format for all systems. Titles, markup and
    whatever else a system puts between the turns is gone."""
    if "date" in hit:
        return rendered(hit, history)
    lines = []
    for span in hit["spans"]:
        session = history["sessions"][span["session"]]
        turn = session["turns"][span["turn"]]
        text = hit["text"]
        if len(hit["spans"]) > 1:
            text = text[span["start"] : span["start"] + span["chars"]]
        text = text.strip()
        # Labels of the systems themselves: a bracket with date and speaker, a bullet with the speaker.
        text = LABEL.sub("", text)
        name = turn["author"] or turn["role"].capitalize()
        text = text.removeprefix(f"{name}: ")
        lines.append((session["time"][:10], f"[{session['time'][:10]}] {name}: {text}"))
    return lines


def context(hits, history, render):
    """As many characters of the hits as fit, the last one cut, in the order of the dates."""
    chosen, remaining = [], BUDGET
    for rank, hit in enumerate(hits):
        if not hit["spans"] and "date" not in hit:
            continue
        for date, text in render(hit, history):
            if remaining <= 0:
                break
            chosen.append((date, rank, len(chosen), text[:remaining]))
            remaining -= len(text) + 2
    return "\n\n".join(text for _, _, _, text in sorted(chosen))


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
    """The hits of a system by question; `<label>:default` stops where a call without a limit would, and
    `<label>:library` is the text the system itself writes for a prompt."""
    label, _, mode = system.partition(":")
    found = {}
    with open(CACHE / f"{dataset}.{label}.jsonl") as lines:
        for line in lines:
            record = json.loads(line)
            if record["type"] == "query":
                hits = record["hits"]
                if mode == "library":
                    found[record["question"]] = record["context"]
                    continue
                found[record["question"]] = hits[: record["default_hits"]] if mode == "default" else hits
    return found


def run(options):
    FOLDER.mkdir(exist_ok=True)
    histories = load(options.dataset, options.sample)
    gold = json.loads((CACHE / f"{options.dataset}.evidence.json").read_text())
    lock = threading.Lock()
    hosted = Hosted(f"answers {options.dataset}")
    render = turn_by_turn if options.common else rendered
    for system in options.systems:
        name = system.replace(":", "-") + ("+common" if options.common else "")
        path = FOLDER / f"{options.dataset}.{name}.jsonl"
        done = set()
        if path.exists():
            done = {json.loads(line)["question"] for line in path.read_text().rstrip("\n").split("\n")}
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
                excerpts = hits if isinstance(hits, str) else context(hits, history, render)
                usage.reset()
                response = answer_question(hosted, options.dataset, question, excerpts)
                record = {
                    "question": question["id"],
                    "kind": question["kind"],
                    "split": question["split"],
                    "answerable": question["answerable"],
                    "answer": response,
                    "context_chars": len(excerpts),
                    "seconds": usage.seconds,
                    "prompt_tokens": usage.prompt,
                    "completion_tokens": usage.completion,
                    "dollars": usage.dollars,
                }
                record["correct"] = judge(hosted, options.dataset, question, response)
                if options.dataset == "locomo" and question["answerable"]:
                    record["f1"] = word_score(question, response)
                with lock:
                    file.write(json.dumps(record) + "\n")
                    file.flush()

            list(pool.map(answer, work))
        records = [json.loads(line) for line in path.read_text().rstrip("\n").split("\n")]
        asked = [record for record in records if record["answerable"]]
        right = sum(record["correct"] for record in asked) / max(len(asked), 1)
        print(f"{options.dataset} {system}: {right:.3f} of {len(asked)}, {time.time() - start:.0f} s", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("dataset", choices=["locomo", "longmemeval"])
    parser.add_argument("systems", nargs="+", help="labels of result files, `oracle` or `nothing`")
    parser.add_argument("--sample", type=int, help="only this many histories, as in the adapters")
    parser.add_argument("--common", action="store_true", help="date and speaker in front of every turn, for all alike")
    parser.add_argument("--jobs", type=int, default=24)
    run(parser.parse_args())


if __name__ == "__main__":
    main()
