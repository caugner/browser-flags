import { describe, expect, it } from "vitest";
import type { Commit, FlagEvent, Shard, SourceSpec } from "../data/contract.ts";
import { groupWeeks, hiddenBackoutCommits } from "./changes.ts";

const sha = (n: number) => String(n).padStart(40, "0");
const commit = (n: number, extra: Partial<Commit> = {}): Commit => ({
  sha: sha(n),
  date: "2023-09-18T00:00:00Z",
  subject: `commit ${n}`,
  bugs: [],
  events: 1,
  ...extra,
});
const ev = (
  n: number,
  flag: string,
  source = "all-js",
  action: FlagEvent["action"] = "added",
): FlagEvent => ({
  commit: sha(n),
  flag,
  source,
  action,
});
const sources: SourceSpec[] = [
  { id: "all-js", label: "all.js", format: "prefs-js", tier: "core", paths: ["all.js"] },
  { id: "devtools-js", label: "devtools.js", format: "prefs-js", tier: "extra", paths: ["d.js"] },
];
const shard = (week: string, commits: Commit[], events: FlagEvent[]): Shard => ({
  schema: 1,
  browser: "firefox",
  week,
  commits,
  events,
});
const base = { source: [], tier: [], action: [], backouts: true, q: "" } as const;

const newer = shard(
  "2023-W39",
  [
    commit(3, { backout: true, reverts: [sha(2)] }),
    commit(4, { backout: true, reverts: [sha(99)] }),
  ],
  [ev(3, "a.b", "all-js", "changed"), ev(4, "c.d")],
);
const older = shard(
  "2023-W38",
  [commit(1), commit(2)],
  [ev(1, "e.f", "devtools-js"), ev(2, "a.b")],
);

describe("hiddenBackoutCommits", () => {
  it("hides backouts and reverted commits that are loaded", () => {
    expect([...hiddenBackoutCommits([newer, older])].sort()).toEqual([sha(2), sha(3), sha(4)]);
  });
  it("hides only the backout when the reverted commit is not loaded", () => {
    expect([...hiddenBackoutCommits([newer])].sort()).toEqual([sha(3), sha(4)]);
  });
});

describe("groupWeeks", () => {
  const cases = [
    {
      name: "no filters keep everything",
      filters: {},
      weeks: { "2023-W39": [4, 3], "2023-W38": [2, 1] },
    },
    {
      name: "hide backouts",
      filters: { backouts: false },
      weeks: { "2023-W39": [], "2023-W38": [1] },
    },
    {
      name: "action filter",
      filters: { action: ["changed"] },
      weeks: { "2023-W39": [3], "2023-W38": [] },
    },
    {
      name: "source filter",
      filters: { source: ["devtools-js"] },
      weeks: { "2023-W39": [], "2023-W38": [1] },
    },
    {
      name: "tier filter",
      filters: { tier: ["extra"] },
      weeks: { "2023-W39": [], "2023-W38": [1] },
    },
    { name: "name filter", filters: { q: "A.B" }, weeks: { "2023-W39": [3], "2023-W38": [2] } },
  ] as const;

  it.each(cases)("$name", ({ filters, weeks }) => {
    const groups = groupWeeks([newer, older], sources, { ...base, ...filters } as never);
    const got = Object.fromEntries(
      groups.map((g) => [g.week, g.commits.map((c) => Number(c.commit.sha))]),
    );
    expect(got).toEqual(weeks);
  });

  it("counts events by action after filtering", () => {
    const [w39] = groupWeeks([newer, older], sources, base);
    expect(w39!.counts).toEqual({ added: 1, removed: 0, changed: 1, moved: 0 });
    expect(w39!.total).toBe(2);
  });
});
