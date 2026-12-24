// qmd as its README recommends it: a Markdown file for every session as a meeting transcript, `update`, `embed`, and the
// hybrid search with query expansion and reranking, which it calls the best quality. A result is the best chunk of a file,
// so a session appears once. All models are its defaults and run locally.
//
// `qmd-fast` is the same without expansion and reranking.

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createStore } from "@tobilu/qmd";
import { DEPTH, Output, disk, histories, length, options, timed } from "./common.mjs";

const version = JSON.parse(fs.readFileSync(path.join(import.meta.dirname, "node_modules/@tobilu/qmd/package.json"))).version;

/** The transcript with the place of every turn, in UTF-16 units. */
function transcript({ time, turns }) {
  let text = `# Conversation on ${time.slice(0, 10)}\n\n`;
  const places = turns.map((turn) => {
    text += `**${turn.author ?? turn.role[0].toUpperCase() + turn.role.slice(1)}:** `;
    const start = text.length;
    text += turn.text;
    const end = text.length;
    text += "\n\n";
    return [start, end];
  });
  return { text, places };
}

function hit(session, { text, places }, chunk, position) {
  // The position is that of the chunk in the stored file; looking the chunk up again guards against a shift.
  const start = text.startsWith(chunk, position) ? position : Math.max(text.indexOf(chunk), 0);
  const end = start + chunk.length;
  const spans = places.flatMap(([first, last], turn) => {
    const [low, high] = [Math.max(first, start), Math.min(last, end)];
    if (low >= high) return [];
    return [{ session, turn, start: length(text.slice(start, low)), chars: length(text.slice(low, high)) }];
  });
  return { chars: length(chunk), text: chunk, spans };
}

const chosen = options();
const outputs = {
  qmd: new Output(chosen, "qmd", { name: "qmd", version, settings: { search: "query (expansion and reranking)" } }),
  "qmd-fast": new Output(chosen, "qmd-fast", { name: "qmd", version, settings: { search: "typed queries, no reranking" } }),
};
for (const [number, history] of histories(chosen).entries()) {
  if (Object.values(outputs).every(({ done }) => done.has(history.id))) continue;
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "qmd-"));
  const files = path.join(folder, "chats");
  const index = path.join(folder, "index");
  fs.mkdirSync(files);
  fs.mkdirSync(index);
  const transcripts = history.sessions.map((session, number) => {
    const result = transcript(session);
    fs.writeFileSync(path.join(files, `session-${String(number).padStart(4, "0")}.md`), result.text);
    return result;
  });
  const store = await createStore({
    dbPath: path.join(index, "index.sqlite"),
    config: { collections: { chats: { path: files, pattern: "**/*.md" } } },
  });
  const [ingest] = await timed(async () => {
    await store.update();
    await store.embed();
  });
  const bytes = disk(index);
  for (const output of Object.values(outputs)) {
    output.write({ type: "ingest", instance: history.id, ms: ingest, bytes });
  }
  for (const question of history.questions) {
    // A double quote opens a phrase in a query for words, and an open phrase is an error.
    const typed = [
      { type: "lex", query: question.text.replaceAll('"', " ") },
      { type: "vec", query: question.text },
    ];
    const searches = {
      qmd: { query: question.text, limit: DEPTH },
      "qmd-fast": { queries: typed, limit: DEPTH, rerank: false },
    };
    for (const [label, search] of Object.entries(searches)) {
      const [ms, results] = await timed(() => store.search(search));
      const hits = results.map((result) => {
        const session = Number(result.file.match(/session-(\d+)/)[1]);
        return hit(session, transcripts[session], result.bestChunk, result.bestChunkPos);
      });
      outputs[label].write({ type: "query", question: question.id, ms, hits, default_hits: 10 });
    }
  }
  await store.close();
  fs.rmSync(folder, { recursive: true });
  for (const output of Object.values(outputs)) output.write({ type: "done", instance: history.id });
  console.log(chosen.dataset, number);
}
process.exit(0);
