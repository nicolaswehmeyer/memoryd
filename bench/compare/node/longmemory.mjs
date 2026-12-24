// LongMemory as its own benchmark uses it: every turn is an event with speaker, conversation and time, and recall is
// associative. `hash` is what the library does without any configuration, `nomic` uses nomic-embed-text, the default of its
// Ollama provider, from a local llama-server.
//
// It returns an excerpt of a turn that it takes for the evidence. The whole turn counts as returned, with the length of
// the excerpt.

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createMemory } from "longmemory";
import { DEPTH, Output, disk, histories, length, options, timed } from "./common.mjs";

const URL = process.env.NOMIC_URL ?? "http://127.0.0.1:18081/v1/embeddings";
const version = JSON.parse(fs.readFileSync(path.join(import.meta.dirname, "node_modules/longmemory/package.json"))).version;

async function embed(inputs, purpose, limit = 6000) {
  const prefix = purpose === "query" ? "search_query: " : "search_document: ";
  const input = inputs.map((text) => prefix + text.slice(0, limit));
  const request = {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ input, model: "nomic-embed-text" }),
  };
  // The local server drops a connection now and then; that is not the fault of the system.
  const response = await fetch(URL, request).catch(() => fetch(URL, request));
  // The model reads 2048 tokens, which is fewer characters in code and tables.
  if (response.status === 400 && limit > 1000) return embed(inputs, purpose, limit / 2);
  if (!response.ok) throw new Error(`embedding failed: ${await response.text()}`);
  return (await response.json()).data.map(({ embedding }) => embedding);
}

const nomic = {
  name: "nomic",
  dimension: 768,
  embed: async (text, context) => (await embed([text], context?.purpose))[0],
  embed_many: (texts, context) => embed(texts, context?.purpose),
};

const chosen = options();
const variants = { longmemory: {}, "longmemory-nomic": { embedding_provider: nomic, embedding_dimension: 768 } };
for (const [label, config] of Object.entries(variants)) {
  if (chosen.only && chosen.only !== label) continue;
  const settings = { mode: "associative", embedding: label === "longmemory" ? "built-in hashing" : "nomic-embed-text-v1.5 f16" };
  const output = new Output(chosen, label, { name: "longmemory", version, settings });
  for (const [number, history] of histories(chosen).entries()) {
    if (output.done.has(history.id)) continue;
    const folder = fs.mkdtempSync(path.join(os.tmpdir(), "longmemory-"));
    const memory = await createMemory({ store: "sqlite", db_path: path.join(folder, "memory.db"), user_id: "user", ...config });
    let failed = 0;
    const [ingest] = await timed(async () => {
      for (const [session, conversation] of history.sessions.entries()) {
        const at = Date.parse(conversation.time);
        for (const [turn, { role, author, text }] of conversation.turns.entries()) {
          if (!text.trim()) continue;
          try {
            await memory.ingest({
              user_id: "user",
              text,
              speaker: author ?? role,
              conversation_id: `session-${session}`,
              at,
              observed_at: at,
              world: "chats",
              metadata: { session, turn },
            });
          } catch (error) {
            failed += 1;
            if (failed === 1) console.error(history.id, error.message);
          }
        }
      }
    });
    output.write({ type: "ingest", instance: history.id, ms: ingest, bytes: disk(folder), failed });
    for (const question of history.questions) {
      const now = Date.parse(question.time);
      const query = { text: question.text, mode: "associative", now, at: now };
      const [ms, usual] = await timed(() => memory.recall(query));
      const deep = await memory.recall({ ...query, k: 200, token_budget: Infinity });
      const excerpts = new Map(deep.context.evidence.map(({ id, text }) => [id, text]));
      const hits = deep.context.items.slice(0, DEPTH).map(({ id, metadata: { session, turn } }) => {
        const chars = length(history.sessions[session].turns[turn].text);
        const text = excerpts.get(id) ?? history.sessions[session].turns[turn].text;
        return { chars: length(text), text, spans: [{ session, turn, start: 0, chars }] };
      });
      output.write({ type: "query", question: question.id, ms, hits, default_hits: usual.context.items.length });
    }
    await memory.close();
    fs.rmSync(folder, { recursive: true });
    output.write({ type: "done", instance: history.id });
    if (number % 10 === 0) console.log(chosen.dataset, label, number);
  }
}
