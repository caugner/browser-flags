import { describe, expect, it } from "vitest";
import type { Commit, FlagEvent, Shard, SourceSpec } from "../data/contract.ts";
import type { FlagGroup, PrefixGroup } from "./changes.ts";
import type { ChangeSort } from "./router.ts";
import { groupByBug, groupByPrefix, groupWeeks, hiddenBackoutCommits } from "./changes.ts";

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
const base = {
  source: [],
  tier: [],
  action: [],
  type: [],
  backouts: true,
  q: "",
  sort: "date",
} as const;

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

  it("groups by flag, newest flag first, changes oldest first", () => {
    const week = shard(
      "2023-W40",
      [commit(5), commit(6), commit(7)],
      [ev(5, "x"), ev(6, "y"), ev(7, "x", "all-js", "changed")],
    );
    const [w40] = groupWeeks([week], sources, base);
    expect(w40!.flags.map((f) => [f.flag, f.changes.map((c) => Number(c.commit.sha))])).toEqual([
      ["x", [5, 7]],
      ["y", [6]],
    ]);
  });

  it.each([
    { type: ["boolean"], want: ["bool.flag", "int-to-bool"] },
    { type: ["number"], want: ["int-to-bool"] },
    { type: ["string"], want: ["str.flag"] },
  ] as const)("type filter $type matches before or after variants", ({ type, want }) => {
    const week = shard(
      "2023-W40",
      [commit(5)],
      [
        { ...ev(5, "bool.flag"), after: [{ value: "true", type: "RelaxedAtomicBool" }] },
        { ...ev(5, "str.flag", "all-js", "removed"), before: [{ value: '"a"', type: "String" }] },
        {
          ...ev(5, "int-to-bool", "all-js", "changed"),
          before: [{ value: "1", type: "int32_t" }],
          after: [{ value: "true", type: "bool" }],
        },
      ],
    );
    const [w40] = groupWeeks([week], sources, { ...base, type });
    expect(w40!.flags.map((f) => f.flag).sort()).toEqual(want);
  });

  it("counts events by action after filtering", () => {
    const [w39] = groupWeeks([newer, older], sources, base);
    expect(w39!.counts).toEqual({
      added: 1,
      removed: 0,
      enabled: 0,
      shipping: 0,
      disabled: 0,
      changed: 1,
      moved: 0,
    });
    expect(w39!.total).toBe(2);
  });
});

describe("groupByPrefix", () => {
  const flag = (name: string): FlagGroup => ({ flag: name, changes: [] });
  const shape = (groups: PrefixGroup[]) =>
    groups.map((g) => [g.prefix ?? "Other", g.flags.map((f) => f.flag)]);
  interface Case {
    name: string;
    flags: string[];
    sort?: ChangeSort;
    want: [string, string[]][];
  }

  it.each<Case>([
    {
      name: "groups three flags sharing two segments, newest group first",
      flags: ["c.d.e", "a.b.x", "a.b.y", "a.b.z"],
      want: [
        ["c.d", ["c.d.e"]],
        ["a.b", ["a.b.x", "a.b.y", "a.b.z"]],
      ],
    },
    {
      name: "labels a group with the members' longest common prefix",
      flags: ["a.b.c.x", "a.b.c.y", "a.b.c.z"],
      want: [["a.b.c", ["a.b.c.x", "a.b.c.y", "a.b.c.z"]]],
    },
    {
      name: "groups smaller sets by first segment, a lone flag under its parent path",
      flags: ["a.b.x", "c", "c.d.x", "a.b.y"],
      want: [
        ["a.b", ["a.b.x", "a.b.y"]],
        ["c.d", ["c.d.x"]],
        ["Other", ["c"]],
      ],
    },
    {
      name: "lets a parent group take the flags its subgroups left over",
      flags: ["m.x.a", "m.y", "m.w.b", "m.x.b", "n.p", "m.x.c", "m.z.c"],
      want: [
        ["m.x", ["m.x.a", "m.x.b", "m.x.c"]],
        ["m", ["m.y", "m.w.b", "m.z.c"]],
        ["n", ["n.p"]],
      ],
    },
    {
      name: "sort by name orders groups by prefix and flags by name, Other last",
      flags: ["c.d.y", "z", "c.d.x", "a.b.z", "a.b.x", "c.d.z", "a.b.y"],
      sort: "name",
      want: [
        ["a.b", ["a.b.x", "a.b.y", "a.b.z"]],
        ["c.d", ["c.d.x", "c.d.y", "c.d.z"]],
        ["Other", ["z"]],
      ],
    },
  ])("$name", ({ flags, sort = "date", want }) => {
    expect(shape(groupByPrefix(flags.map(flag), sort))).toEqual(want);
  });
});

describe("groupByBug", () => {
  // Newest first, as `groupWeeks` passes them.
  const commits = [
    commit(4, { bugs: [20] }),
    commit(3),
    commit(2, { bugs: [10] }),
    commit(1, { bugs: [20, 30] }),
  ].map((c) => ({ commit: c, events: [] }));
  const shape = (sort: "date" | "name") =>
    groupByBug(commits, sort).map((g) => [g.bug, g.commits.map((c) => Number(c.commit.sha))]);

  it.each([
    {
      sort: "date",
      want: [
        [20, [1, 4]],
        [null, [3]],
        [10, [2]],
      ],
    },
    {
      sort: "name",
      want: [
        [10, [2]],
        [20, [1, 4]],
        [null, [3]],
      ],
    },
  ] as const)("groups by first bug, sorted by $sort", ({ sort, want }) => {
    expect(shape(sort)).toEqual(want);
  });
});
