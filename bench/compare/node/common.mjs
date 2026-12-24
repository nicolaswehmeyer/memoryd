// What the adapters for Node.js share; the counterpart of ../common.py.

import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";

export const ROOT = path.resolve(import.meta.dirname, "../..");
export const CACHE = path.join(ROOT, ".cache/compare");
export const DEPTH = 50;

/** `<benchmark> [histories, 0 for all] [variant]` */
export function options() {
  const [dataset, sample, only] = process.argv.slice(2);
  if (!["locomo", "longmemeval"].includes(dataset)) throw new Error("locomo or longmemeval");
  return { dataset, sample: Number(sample ?? 0), only };
}

const order = (id) => createHash("sha256").update(`sample:${id}`).digest("hex");

export function histories({ dataset, sample }) {
  // The file is longer than the longest string.
  const lines = fs.readFileSync(path.join(CACHE, `${dataset}.jsonl`)).toString("latin1").split("\n").filter(Boolean);
  const all = lines.map((line) => JSON.parse(Buffer.from(line, "latin1").toString("utf8")));
  if (!sample) return all;
  const chosen = new Set(all.map(({ id }) => id).sort((a, b) => (order(a) < order(b) ? -1 : 1)).slice(0, sample));
  return all.filter(({ id }) => chosen.has(id));
}

/** Writes a result file and continues one that was interrupted, history by history. */
export class Output {
  constructor({ dataset }, label, system) {
    this.path = path.join(CACHE, `${dataset}.${label}.jsonl`);
    this.done = new Set();
    const kept = [];
    if (fs.existsSync(this.path)) {
      let pending = [];
      for (const line of fs.readFileSync(this.path, "utf8").split("\n").filter(Boolean)) {
        pending.push(line);
        const record = JSON.parse(line);
        if (record.type === "done") {
          this.done.add(record.instance);
          kept.push(...pending);
          pending = [];
        }
      }
    }
    fs.writeFileSync(this.path, kept.map((line) => line + "\n").join(""));
    if (!kept.length) this.write({ type: "system", ...system });
  }

  write(record) {
    fs.appendFileSync(this.path, JSON.stringify(record) + "\n");
  }
}

/** Lengths are in characters, not in UTF-16 units, as in the other adapters. */
export const length = (text) => [...text].length;

export function disk(folder) {
  let size = 0;
  for (const entry of fs.readdirSync(folder, { recursive: true, withFileTypes: true })) {
    if (entry.isFile()) size += fs.statSync(path.join(entry.parentPath, entry.name)).size;
  }
  return size;
}

export async function timed(work) {
  const start = performance.now();
  const value = await work();
  return [performance.now() - start, value];
}
