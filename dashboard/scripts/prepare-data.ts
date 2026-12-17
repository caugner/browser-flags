// Transforms the extractor's data directory into the static files the dashboard fetches.
// Runs directly under Node's type stripping: keep to erasable TypeScript and `.ts` import paths.
import { access, mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import type {
  Commit,
  Flag,
  FlagsFile,
  Meta,
  Milestone,
  MilestonesFile,
  Ref,
  Shard,
  Sources,
} from "../src/data/contract.ts";
import { FLAG_COLS } from "../src/data/prepared.ts";
import type {
  BrowserIndex,
  CompactRef,
  FlagRowTuple,
  FlagsTableFile,
  HistoryEntry,
  HistoryFile,
  IndexFile,
} from "../src/data/prepared.ts";
import { summarizeDefs, valueTypes } from "../src/lib/values.ts";

export const BUCKETS = 256;
const READ_BATCH = 32;

export class PrepareError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "PrepareError";
  }
}

/** 32-bit FNV-1a over the UTF-8 bytes of `text`. */
export function fnv1a32(text: string): number {
  let hash = 0x811c9dc5;
  for (const byte of new TextEncoder().encode(text)) {
    hash ^= byte;
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

/** Two-digit lowercase hex history bucket of a flag name. */
export function bucketOf(name: string): string {
  return (fnv1a32(name) % BUCKETS).toString(16).padStart(2, "0");
}

async function readJson<T extends { schema: number }>(file: string, what: string): Promise<T> {
  let text: string;
  try {
    text = await readFile(file, "utf8");
  } catch (e) {
    throw new PrepareError(`Cannot read ${what} at ${file}: ${(e as Error).message}`);
  }
  let value: T;
  try {
    value = JSON.parse(text) as T;
  } catch (e) {
    throw new PrepareError(`${what} at ${file} is not valid JSON: ${(e as Error).message}`);
  }
  if (value?.schema !== 1) {
    throw new PrepareError(
      `${what} at ${file} has unsupported schema version ${String(value?.schema)} (expected 1)`,
    );
  }
  return value;
}

async function writeJson(file: string, value: unknown): Promise<void> {
  await mkdir(path.dirname(file), { recursive: true });
  await writeFile(file, JSON.stringify(value));
}

/** Display order of known browsers; the first present one is the start page. */
const BROWSER_ORDER = ["firefox", "chromium"];

/** Known browsers in `BROWSER_ORDER`, then unknown ones alphabetically. */
export function orderBrowsers(ids: string[]): string[] {
  const rank = (id: string) => {
    const i = BROWSER_ORDER.indexOf(id);
    return i === -1 ? BROWSER_ORDER.length : i;
  };
  return [...ids].sort((a, b) => rank(a) - rank(b) || (a < b ? -1 : a > b ? 1 : 0));
}

async function discoverBrowsers(dataDir: string): Promise<string[]> {
  let entries;
  try {
    entries = await readdir(dataDir, { withFileTypes: true });
  } catch {
    throw new PrepareError(
      `DATA_DIR ${dataDir} does not exist. Check out the data branch into ./data or set DATA_DIR (for example DATA_DIR=../fixtures/data).`,
    );
  }
  const found: string[] = [];
  for (const entry of entries) {
    if (!entry.isDirectory() || entry.name.startsWith(".")) continue;
    try {
      await readFile(path.join(dataDir, entry.name, "meta.json"));
      found.push(entry.name);
    } catch {
      // Not a browser directory.
    }
  }
  if (!found.length) {
    throw new PrepareError(
      `DATA_DIR ${dataDir} has no <browser>/meta.json. Is it the data directory?`,
    );
  }
  return orderBrowsers(found);
}

async function listShardFiles(eventsDir: string): Promise<string[]> {
  let years: string[];
  try {
    years = (await readdir(eventsDir)).filter((y) => /^\d{4}$/.test(y)).sort();
  } catch {
    return [];
  }
  const files: string[] = [];
  for (const year of years) {
    const names = (await readdir(path.join(eventsDir, year)))
      .filter((n) => /^\d{4}-W\d{2}\.json$/.test(n))
      .sort();
    files.push(...names.map((n) => path.join(eventsDir, year, n)));
  }
  return files;
}

/** First milestone containing trunk `position`: the lowest with `position >=` it, else the next one. */
export function versionForPosition(
  milestones: readonly Pick<Milestone, "milestone" | "position">[],
  position: number,
): string | undefined {
  const last = milestones[milestones.length - 1];
  if (!last) return undefined;
  const hit = milestones.find((m) => m.position >= position);
  return String(hit ? hit.milestone : last.milestone + 1);
}

async function readMilestones(dir: string): Promise<Milestone[] | null> {
  const file = path.join(dir, "milestones.json");
  try {
    await access(file);
  } catch {
    return null;
  }
  const { milestones } = await readJson<MilestonesFile>(file, "milestones.json");
  if (!Array.isArray(milestones)) throw new PrepareError(`${file} has no milestones array`);
  return milestones;
}

const compactRef = (ref: Ref | null): CompactRef | null =>
  ref ? [ref.date, ref.version ?? ""] : null;

export interface BrowserSummary {
  id: string;
  flags: number;
  weeks: number;
  commits: number;
  events: number;
  buckets: number;
  orphanEvents: number;
}

function checkLines(flag: Flag): void {
  for (const [source, lines] of Object.entries(flag.lines ?? {})) {
    const defs = flag.defs[source];
    if (!defs || defs.length !== lines.length) {
      throw new PrepareError(
        `flags.json: ${flag.name} has ${lines.length} lines for source "${source}" but ${defs?.length ?? 0} definitions`,
      );
    }
  }
}

async function prepareBrowser(
  id: string,
  dataDir: string,
  outDir: string,
): Promise<{ index: BrowserIndex; summary: BrowserSummary }> {
  const dir = path.join(dataDir, id);
  const meta = await readJson<Meta>(path.join(dir, "meta.json"), "meta.json");
  if (meta.browser !== id) {
    throw new PrepareError(`${dir}/meta.json declares browser "${meta.browser}", expected "${id}"`);
  }
  const { sources } = await readJson<Sources>(path.join(dir, "sources.json"), "sources.json");
  const flagsFile = await readJson<FlagsFile>(path.join(dir, "flags.json"), "flags.json");
  if (!Array.isArray(flagsFile.flags))
    throw new PrepareError(`${dir}/flags.json has no flags array`);

  const milestones = await readMilestones(dir);

  const out = path.join(outDir, id);
  const history = new Map<string, HistoryEntry["events"]>();
  const weeks: BrowserIndex["weeks"] = [];
  let commitTotal = 0;
  let eventTotal = 0;

  const files = await listShardFiles(path.join(dir, "events"));
  for (let i = 0; i < files.length; i += READ_BATCH) {
    const batch = files.slice(i, i + READ_BATCH);
    const shards = await Promise.all(batch.map((f) => readJson<Shard>(f, "event shard")));
    if (milestones) {
      for (const commit of shards.flatMap((s) => s.commits)) {
        if (commit.position !== undefined) {
          commit.version = versionForPosition(milestones, commit.position);
        }
      }
    }
    await Promise.all(
      shards.map(async (shard, j) => {
        const file = batch[j]!;
        if (shard.week !== path.basename(file, ".json") || shard.browser !== id) {
          throw new PrepareError(
            `${file} declares week ${shard.week} of ${shard.browser}, which does not match its location`,
          );
        }
        await writeJson(path.join(out, "weeks", `${shard.week}.json`), shard);
      }),
    );
    for (const shard of shards) {
      const commits = new Map<string, Commit>(shard.commits.map((c) => [c.sha, c]));
      for (const ev of shard.events) {
        const commit = commits.get(ev.commit);
        if (!commit)
          throw new PrepareError(
            `${shard.week}: event for ${ev.flag} references unknown commit ${ev.commit}`,
          );
        const { flag, commit: _sha, ...rest } = ev;
        void _sha;
        let list = history.get(flag);
        if (!list) history.set(flag, (list = []));
        list.push({ ...rest, commit });
      }
      weeks.push({ week: shard.week, commits: shard.commits.length, events: shard.events.length });
      commitTotal += shard.commits.length;
      eventTotal += shard.events.length;
    }
  }
  weeks.reverse();

  const rows: FlagRowTuple[] = [];
  const buckets = new Map<string, HistoryFile>();
  const sourceOrder = new Map(sources.map((s, n) => [s.id, n]));
  let consumed = 0;
  for (const flag of flagsFile.flags as Flag[]) {
    const bucket = bucketOf(flag.name);
    const ordered = [...flag.sources].sort(
      (a, b) => (sourceOrder.get(a) ?? 0) - (sourceOrder.get(b) ?? 0),
    );
    rows.push([
      flag.name,
      flag.status,
      flag.sources,
      summarizeDefs(flag.defs, ordered),
      compactRef(flag.first),
      compactRef(flag.last),
      compactRef(flag.removed),
      bucket,
      valueTypes(Object.values(flag.defs).flat()),
      ordered
        .map((s) => flag.doc?.[s])
        .filter(Boolean)
        .join("\n\n"),
    ]);
    const events = history.get(flag.name) ?? [];
    consumed += events.length;
    let file = buckets.get(bucket);
    if (!file) buckets.set(bucket, (file = {}));
    if (flag.lines) checkLines(flag);
    file[flag.name] = {
      defs: flag.defs,
      ...(flag.doc && { doc: flag.doc }),
      ...(flag.lines && { lines: flag.lines }),
      events,
    };
  }
  const table: FlagsTableFile = {
    schema: 1,
    browser: id,
    commit: flagsFile.commit,
    cols: FLAG_COLS,
    rows,
  };
  await writeJson(path.join(out, "flags.json"), table);
  await Promise.all(
    [...buckets].map(([bucket, file]) =>
      writeJson(path.join(out, "history", `${bucket}.json`), file),
    ),
  );

  const orphanEvents = eventTotal - consumed;
  if (orphanEvents > 0) {
    console.warn(
      `prepare-data: ${id}: ${orphanEvents} events belong to flags missing from flags.json`,
    );
  }
  return {
    index: { id, meta, sources, weeks },
    summary: {
      id,
      flags: rows.length,
      weeks: weeks.length,
      commits: commitTotal,
      events: eventTotal,
      buckets: buckets.size,
      orphanEvents,
    },
  };
}

export async function prepareData(dataDir: string, outDir: string): Promise<BrowserSummary[]> {
  const browsers = await discoverBrowsers(dataDir);
  await rm(outDir, { recursive: true, force: true });
  await mkdir(outDir, { recursive: true });
  const index: IndexFile = { schema: 1, browsers: [] };
  const summaries: BrowserSummary[] = [];
  for (const id of browsers) {
    const result = await prepareBrowser(id, dataDir, outDir);
    index.browsers.push(result.index);
    summaries.push(result.summary);
  }
  await writeJson(path.join(outDir, "index.json"), index);
  return summaries;
}

if (import.meta.main) {
  const dataDir = path.resolve(process.env.DATA_DIR ?? "../data");
  const outDir = path.resolve(import.meta.dirname, "../public/data");
  const started = performance.now();
  try {
    const summaries = await prepareData(dataDir, outDir);
    for (const s of summaries) {
      console.log(
        `prepare-data: ${s.id}: ${s.flags} flags, ${s.weeks} weeks, ${s.commits} commits, ${s.events} events, ${s.buckets} history buckets (${Math.round(performance.now() - started)} ms)`,
      );
    }
  } catch (e) {
    if (e instanceof PrepareError) {
      console.error(`prepare-data: ${e.message}`);
      process.exit(1);
    }
    throw e;
  }
}
