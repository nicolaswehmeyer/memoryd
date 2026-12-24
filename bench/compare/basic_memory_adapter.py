"""Basic Memory the way its own benchmark uses it: a note for every session with a bullet for every turn, `bm reindex`,
and the hybrid search of its MCP server. Everything else is default, with embeddings from bge-small through FastEmbed.
"""

import asyncio
import json
import os
import shutil
import subprocess
import sys
from importlib.metadata import version
from pathlib import Path

from common import DEPTH, Clock, Output, Transcript, arguments, disk, histories, isolate, speaker

home = isolate("basic-memory")
os.environ["BASIC_MEMORY_ENV"] = "user"

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

BM = str(Path(sys.executable).parent / "bm")


def note(session, conversation):
    date = conversation["time"][:10]
    transcript = Transcript(session, f"---\ntitle: session-{session:04} ({date})\ntype: note\n---\n\n")
    transcript.add_heading(f"# Chat session at {date}\n\n## Conversation\n")
    for turn in conversation["turns"]:
        text = " ".join(turn["text"].split())
        transcript.add(f"- **{speaker(turn)}:** ", text, "\n")
    return transcript


def bm(*command):
    result = subprocess.run([BM, *command], capture_output=True, text=True, stdin=subprocess.DEVNULL)
    if result.returncode:
        raise RuntimeError(f"bm {' '.join(command)}: {result.stdout[-500:]}{result.stderr[-500:]}")


async def main():
    options = arguments()
    settings = {"mode": "hybrid", "embedding": "default (bge-small-en-v1.5)", "reranking": "default (off)"}
    output = Output(options, "basic-memory", "basic-memory", version("basic-memory"), settings)
    default = None
    server = StdioServerParameters(command=BM, args=["mcp"], env=dict(os.environ))
    async with stdio_client(server) as streams, ClientSession(*streams) as client:
        await client.initialize()
        tools = {tool.name: tool for tool in (await client.list_tools()).tools}
        default = tools["bm_search"].input_schema["properties"]["page_size"]["default"]
        for number, history in enumerate(histories(options)):
            if history["id"] in output.done:
                continue
            project = "p" + "".join(character for character in history["id"].lower() if character.isalnum())
            folder = home / "projects" / project
            shutil.rmtree(folder, ignore_errors=True)
            folder.mkdir(parents=True)
            transcripts = {}
            for session, conversation in enumerate(history["sessions"]):
                transcript = transcripts[f"session-{session:04}.md"] = note(session, conversation)
                (folder / f"session-{session:04}.md").write_text(transcript.text)
            database = home / ".basic-memory"
            before = disk(database)
            with Clock() as ingest:
                bm("project", "add", project, str(folder))
                bm("reindex", "--search", "--embeddings", "-p", project)
            output.ingest(history["id"], ingest.ms, max(disk(database) - before, 0))

            async def search(question, size):
                call = {"query": question, "project": project, "page": 1, "page_size": size}
                result = await client.call_tool("bm_search", {**call, "mode": "hybrid", "output_format": "json"})
                if result.is_error:
                    raise RuntimeError(result.content[0].text[:500])
                payload = result.structured_content or json.loads(result.content[0].text)
                return payload.get("result", payload)["results"]

            for question in history["questions"]:
                with Clock() as clock:
                    await search(question["text"], default)
                hits = []
                for row in await search(question["text"], DEPTH):
                    text = row.get("matched_chunk") or row.get("content") or ""
                    hits.append(transcripts[Path(row["file_path"]).name].hit(text))
                output.query(question["id"], clock.ms, hits, default)
            output.finish(history["id"])
            print(options.dataset, number, flush=True)


asyncio.run(main())
