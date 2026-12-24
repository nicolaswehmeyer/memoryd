"""MemPalace as its guide describes it for chats: export the chats, `mempalace mine --mode convos`, search.

A history is a palace. Chats with an assistant are written as a Claude.ai export and chats between people as a Slack
export, two of the formats it reads. The search is the function behind the CLI and the MCP tool, with its defaults.
"""

import contextlib
import io
import json
import tempfile
from importlib.metadata import version
from pathlib import Path

from common import DEPTH, Clock, Output, Transcript, arguments, disk, histories, isolate

isolate("mempalace")

from mempalace.convo_miner import mine_convos
from mempalace.normalize import normalize
from mempalace.searcher import search_memories

DEFAULT_HITS = 5


def export(session, conversation):
    turns = conversation["turns"]
    if turns[0]["author"]:
        return [{"type": "message", "user": turn["author"], "text": turn["text"]} for turn in turns]
    return [{"role": turn["role"], "content": turn["text"]} for turn in turns]


def main():
    options = arguments()
    settings = {"mode": "convos", "embedding": "default (all-MiniLM-L6-v2)", "candidate_strategy": "default"}
    output = Output(options, "mempalace", "mempalace", version("mempalace"), settings)
    for number, history in enumerate(histories(options)):
        if history["id"] in output.done:
            continue
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()):
            chats, palace = Path(folder) / "chats", Path(folder) / "palace"
            chats.mkdir()
            transcripts = {}
            for session, conversation in enumerate(history["sessions"]):
                file = chats / f"session-{session:04}.json"
                file.write_text(json.dumps(export(session, conversation)))
                transcripts[file.name] = Transcript.align(session, normalize(str(file)), conversation["turns"])
            failed = sum(place == (0, 0) for t in transcripts.values() for place in t.places)
            with Clock() as ingest:
                mine_convos(str(chats), str(palace), wing="chats")
            output.ingest(history["id"], ingest.ms, disk(palace), failed)
            for question in history["questions"]:
                with Clock() as clock:
                    search_memories(question["text"], str(palace), n_results=DEFAULT_HITS)
                result = search_memories(question["text"], str(palace), n_results=DEPTH)
                hits = [
                    transcripts[Path(found["source_file"]).name].hit(found["text"]) for found in result["results"]
                ]
                output.query(question["id"], clock.ms, hits, DEFAULT_HITS)
        output.finish(history["id"])
        print(options.dataset, number, flush=True)


main()
