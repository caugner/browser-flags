import { cp, mkdtemp, mkdir, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import type { Commit, Flag, FlagsFile, Shard } from "../src/data/contract.ts";
import type { FlagsTableFile, HistoryFile, IndexFile } from "../src/data/prepared.ts";
import {
  BUCKETS,
  bucketOf,
  fnv1a32,
  orderBrowsers,
  prepareData,
  PrepareError,
  versionForPosition,
} from "./prepare-data.ts";

const FIXTURES = path.resolve(import.meta.dirname, "../../fixtures/data");
let out: string;
let scratch: string;

const readJson = async <T>(...parts: string[]): Promise<T> =>
  JSON.parse(await readFile(path.join(out, ...parts), "utf8")) as T;

beforeAll(async () => {
  scratch = await mkdtemp(path.join(tmpdir(), "bf-prepare-"));
  out = path.join(scratch, "out");
  await prepareData(FIXTURES, out);
});
afterAll(() => rm(scratch, { recursive: true, force: true }));

describe("fnv1a32 and bucketOf", () => {
  it.each([
    { name: "empty string is the offset basis", input: "", hash: 0x811c9dc5 },
    { name: "a", input: "a", hash: 0xe40c292c },
    { name: "foobar", input: "foobar", hash: 0xbf9cf968 },
  ])("fnv1a32 $name", ({ input, hash }) => {
    expect(fnv1a32(input)).toBe(hash);
  });

  it.each([
    { name: "low byte as lowercase hex", input: "foobar", bucket: "68" },
    { name: "zero padded", input: "a", bucket: "2c" },
    { name: "non-ASCII uses UTF-8 bytes", input: "é", bucket: bucketOf("é") },
  ])("bucketOf $name", ({ input, bucket }) => {
    expect(bucketOf(input)).toBe(bucket);
    expect(bucketOf(input)).toMatch(/^[0-9a-f]{2}$/);
  });

  it("stays within 256 buckets", () => {
    for (let i = 0; i < 2000; i++)
      expect(Number.parseInt(bucketOf(`flag.${i}`), 16)).toBeLessThan(BUCKETS);
  });
});

describe("orderBrowsers", () => {
  it.each([
    {
      name: "firefox before chromium",
      ids: ["chromium", "firefox"],
      want: ["firefox", "chromium"],
    },
    { name: "unknown browsers last", ids: ["webkit", "chromium"], want: ["chromium", "webkit"] },
    { name: "unknown browsers alphabetically", ids: ["zeta", "alpha"], want: ["alpha", "zeta"] },
    { name: "single browser", ids: ["firefox"], want: ["firefox"] },
  ])("$name", ({ ids, want }) => {
    expect(orderBrowsers(ids)).toEqual(want);
  });
});

describe("prepareData on fixtures", () => {
  it("writes index.json with weeks newest first and matching counts", async () => {
    const index = await readJson<IndexFile>("index.json");
    expect(index.schema).toBe(1);
    expect(index.browsers.map((b) => b.id)).toEqual(["firefox", "chromium"]);
    const b = index.browsers[0]!;
    expect(b.weeks.map((w) => w.week)).toEqual(["2023-W39", "2023-W38", "2023-W37"]);
    expect(b.weeks.reduce((n, w) => n + w.events, 0)).toBe(26);
    expect(b.weeks.reduce((n, w) => n + w.commits, 0)).toBe(16);
    expect(b.meta.urls.commit).toContain("{sha}");
    expect(b.sources.length).toBeGreaterThan(0);
  });

  it("copies every shard to weeks/ unchanged in content", async () => {
    for (const week of ["2023-W37", "2023-W38", "2023-W39"]) {
      const original = JSON.parse(
        await readFile(path.join(FIXTURES, "firefox/events/2023", `${week}.json`), "utf8"),
      ) as Shard;
      expect(await readJson<Shard>("firefox", "weeks", `${week}.json`)).toEqual(original);
    }
  });

  it("writes a columnar flags table with one row per flag and stable buckets", async () => {
    const table = await readJson<FlagsTableFile>("firefox", "flags.json");
    const source = JSON.parse(
      await readFile(path.join(FIXTURES, "firefox/flags.json"), "utf8"),
    ) as FlagsFile;
    expect(table.cols).toEqual([
      "name",
      "status",
      "sources",
      "display",
      "first",
      "last",
      "removed",
      "bucket",
      "types",
      "doc",
    ]);
    expect(table.rows.map((r) => r[0])).toEqual(source.flags.map((f) => f.name));
    for (const row of table.rows) {
      expect(row[7]).toBe(bucketOf(row[0]));
      expect(row[4] === null || row[4].length === 2).toBe(true);
    }
    const types = Object.fromEntries(table.rows.map((r) => [r[0], r[8]]));
    expect(types["dom.webgpu.enabled"]).toEqual(["boolean"]);
    expect(types["devtools.theme"]).toEqual(["string"]);
    expect(types["network.buffer.cache.size"]).toEqual([]);
    const docs = Object.fromEntries(table.rows.map((r) => [r[0], r[9]]));
    const docSource = source.flags.find((f) => f.name === "dom.webgpu.enabled")!.doc!;
    expect(docs["dom.webgpu.enabled"]).toBe(Object.values(docSource).join("\n\n"));
    expect(docs["devtools.theme"]).toBe("");
    const removed = table.rows.filter((r) => r[1] === "removed");
    expect(removed.length).toBeGreaterThan(0);
    expect(removed.every((r) => r[6] !== null)).toBe(true);
  });

  it("makes every flag's history reachable through its bucket, with event counts matching", async () => {
    const source = JSON.parse(
      await readFile(path.join(FIXTURES, "firefox/flags.json"), "utf8"),
    ) as FlagsFile;
    const files = await readdir(path.join(out, "firefox/history"));
    expect(files.every((f) => /^[0-9a-f]{2}\.json$/.test(f))).toBe(true);
    let total = 0;
    for (const flag of source.flags as Flag[]) {
      const bucket = await readJson<HistoryFile>(
        "firefox",
        "history",
        `${bucketOf(flag.name)}.json`,
      );
      const entry = bucket[flag.name];
      expect(entry, flag.name).toBeDefined();
      expect(entry!.defs).toEqual(flag.defs);
      expect(entry!.doc, flag.name).toEqual(flag.doc);
      expect(entry!.events.length, flag.name).toBe(flag.events);
      for (const e of entry!.events) {
        expect(e.commit.sha).toMatch(/^[0-9a-f]{40}$/);
        expect("flag" in e).toBe(false);
      }
      total += entry!.events.length;
    }
    expect(total).toBe(26);
  });

  it.each([
    {
      name: "a single-line comment",
      flag: "layout.css.has-selector.enabled",
      doc: { "static-prefs": "Enable support for the :has() relational pseudo-class." },
    },
    {
      name: "a multi-line comment keeps its line breaks",
      flag: "dom.webgpu.enabled",
      doc: { "static-prefs": "Enable WebGPU.\nOn by default on Windows only." },
    },
    { name: "no key without a comment", flag: "app.update.auto", doc: undefined },
  ])("carries the doc into the history bucket: $name", async ({ flag, doc }) => {
    const bucket = await readJson<HistoryFile>("firefox", "history", `${bucketOf(flag)}.json`);
    expect(bucket[flag]!.doc).toEqual(doc);
    expect("doc" in bucket[flag]!).toBe(doc !== undefined);
  });

  it("keeps history chronological", async () => {
    const bucket = await readJson<HistoryFile>(
      "firefox",
      "history",
      `${bucketOf("layout.css.has-selector.enabled")}.json`,
    );
    const dates = bucket["layout.css.has-selector.enabled"]!.events.map((e) => e.commit.date);
    expect(dates).toEqual([...dates].sort());
    expect(dates.length).toBe(4);
  });
});

describe("versionForPosition", () => {
  const milestones = [
    { milestone: 93, position: 902210 },
    { milestone: 94, position: 911515 },
    { milestone: 95, position: 920003 },
  ];
  it.each([
    { name: "before the first milestone", position: 1, want: "93" },
    { name: "exactly a branch point", position: 902210, want: "93" },
    { name: "just after a branch point", position: 902211, want: "94" },
    { name: "between milestones", position: 915000, want: "95" },
    { name: "the last branch point", position: 920003, want: "95" },
    { name: "after the last milestone", position: 920004, want: "96" },
  ])("$name", ({ position, want }) => {
    expect(versionForPosition(milestones, position)).toBe(want);
  });

  it("returns undefined without milestones", () => {
    expect(versionForPosition([], 5)).toBeUndefined();
  });
});

describe("prepareData Chromium versions", () => {
  it("sets commit versions from positions in weeks and history", async () => {
    const week = await readJson<Shard>("chromium", "weeks", "2022-W25.json");
    const versions = Object.fromEntries(week.commits.map((c: Commit) => [c.revision, c.version]));
    expect(versions).toEqual({
      "3696276": "105",
      "3713710": "105",
      "3722820": "105",
      "3730001": "105",
    });
    const first = await readJson<Shard>("chromium", "weeks", "2021-W22.json");
    expect(first.commits.map((c) => c.version)).toEqual(["93", "93", "93"]);

    const bucket = await readJson<HistoryFile>(
      "chromium",
      "history",
      `${bucketOf("CSSPseudoHas")}.json`,
    );
    expect(bucket["CSSPseudoHas"]!.events.map((e) => e.commit.version)).toEqual([
      "93",
      "101",
      "105",
    ]);
  });

  it("leaves Firefox commits without a version unchanged", async () => {
    const week = await readJson<Shard>("firefox", "weeks", "2023-W38.json");
    const original = JSON.parse(
      await readFile(path.join(FIXTURES, "firefox/events/2023/2023-W38.json"), "utf8"),
    ) as Shard;
    expect(week.commits).toEqual(original.commits);
  });
});

describe("prepareData lines", () => {
  const FLAG = "dom.webgpu.enabled";

  // Prepares a copy of the fixtures whose flags.json gets `lines` for FLAG.
  async function prepareWithLines(name: string, lines: Record<string, number[]> | undefined) {
    const data = path.join(scratch, `${name}-data`);
    await cp(FIXTURES, data, { recursive: true });
    const file = path.join(data, "firefox/flags.json");
    const flags = JSON.parse(await readFile(file, "utf8")) as FlagsFile;
    const flag = (flags.flags as Flag[]).find((f) => f.name === FLAG)!;
    if (lines) flag.lines = lines;
    else delete flag.lines;
    await writeFile(file, JSON.stringify(flags));
    const dest = path.join(scratch, `${name}-out`);
    await prepareData(data, dest);
    const bucket = JSON.parse(
      await readFile(path.join(dest, "firefox/history", `${bucketOf(FLAG)}.json`), "utf8"),
    ) as HistoryFile;
    return { entry: bucket[FLAG]!, flag, dest };
  }

  it("carries lines into the history bucket after doc and before events", async () => {
    const lines = { "static-prefs": [10, 20] };
    const { entry } = await prepareWithLines("carried", lines);
    expect(entry.lines).toEqual(lines);
    expect(Object.keys(entry)).toEqual(["defs", "doc", "lines", "events"]);
  });

  it("omits the key when the flag has no lines", async () => {
    const { entry } = await prepareWithLines("absent", undefined);
    expect("lines" in entry).toBe(false);
  });

  it("keeps lines out of the columnar flags table", async () => {
    const { dest } = await prepareWithLines("columnar", { "static-prefs": [1, 2] });
    const table = JSON.parse(
      await readFile(path.join(dest, "firefox/flags.json"), "utf8"),
    ) as FlagsTableFile;
    const baseline = await readJson<FlagsTableFile>("firefox", "flags.json");
    expect(table.cols).not.toContain("lines");
    expect(table.cols).toEqual(baseline.cols);
    expect(table.rows).toEqual(baseline.rows);
  });

  it.each<{ name: string; lines: Record<string, number[]> }>([
    { name: "source missing from defs", lines: { nope: [1, 2] } },
    { name: "length differs from defs", lines: { "static-prefs": [1] } },
  ])("throws when lines do not match defs: $name", async ({ name, lines }) => {
    await expect(prepareWithLines(`bad-${name.replaceAll(" ", "-")}`, lines)).rejects.toThrow(
      PrepareError,
    );
  });
});

describe("prepareData errors", () => {
  const cases = [
    {
      name: "missing directory",
      setup: async () => path.join(scratch, "nope"),
      message: /does not exist/,
    },
    {
      name: "directory without browsers",
      setup: async () => {
        const d = path.join(scratch, "empty");
        await mkdir(d, { recursive: true });
        return d;
      },
      message: /has no <browser>\/meta\.json/,
    },
    {
      name: "unsupported schema version",
      setup: async () => {
        const d = path.join(scratch, "badschema");
        await mkdir(path.join(d, "firefox"), { recursive: true });
        await writeFile(
          path.join(d, "firefox/meta.json"),
          JSON.stringify({ schema: 2, browser: "firefox" }),
        );
        return d;
      },
      message: /unsupported schema version 2/,
    },
    {
      name: "unsupported milestones schema version",
      setup: async () => {
        const d = path.join(scratch, "badmilestones");
        await cp(path.join(FIXTURES, "chromium"), path.join(d, "chromium"), { recursive: true });
        await writeFile(
          path.join(d, "chromium/milestones.json"),
          JSON.stringify({ schema: 2, browser: "chromium", milestones: [] }),
        );
        return d;
      },
      message: /milestones\.json.*unsupported schema version 2/,
    },
    {
      name: "invalid JSON",
      setup: async () => {
        const d = path.join(scratch, "badjson");
        await mkdir(path.join(d, "firefox"), { recursive: true });
        await writeFile(path.join(d, "firefox/meta.json"), "{");
        return d;
      },
      message: /not valid JSON/,
    },
  ];

  it.each(cases)("fails clearly on $name", async ({ setup, message }) => {
    const dir = await setup();
    const promise = prepareData(dir, path.join(scratch, "unused"));
    await expect(promise).rejects.toThrow(PrepareError);
    await expect(promise).rejects.toThrow(message);
  });
});
