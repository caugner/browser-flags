import type { Commit, FlagEvent, Shard, SourceSpec, Tier } from "../data/contract.ts";
import { changeKind, emptyCounts, KINDS } from "./kinds.ts";
import type { ChangeKind } from "./kinds.ts";
import type { ChangeSort } from "./router.ts";
import { matchesTokens, tokenize } from "./search.ts";
import { valueTypes } from "./values.ts";
import type { ValueType } from "./values.ts";

export interface ChangeFilters {
  source: readonly string[];
  tier: readonly Tier[];
  action: readonly ChangeKind[];
  /** Matches events with any before or after variant of these types. */
  type: readonly ValueType[];
  backouts: boolean;
  q: string;
  sort: ChangeSort;
}

export interface CommitGroup {
  commit: Commit;
  events: FlagEvent[];
}

export interface FlagChange {
  commit: Commit;
  event: FlagEvent;
}

export interface FlagGroup {
  flag: string;
  /** Oldest first, so a card reads as the flag's story within the week. */
  changes: FlagChange[];
}

/** Flags sharing a dotted prefix such as `browser.smartwindow`, or the rest (`prefix: null`). */
export interface PrefixGroup {
  prefix: string | null;
  flags: FlagGroup[];
}

/** Commits sharing their first bug number, or a single commit without one (`bug: null`). */
export interface BugGroup {
  bug: number | null;
  /** Oldest first. */
  commits: CommitGroup[];
}

export interface WeekGroup {
  week: string;
  /** Newest first. */
  commits: CommitGroup[];
  /** Ordered by each flag's most recent change, newest first. */
  flags: FlagGroup[];
  /** `flags` grouped by prefix, in the requested order, the rest last. */
  groups: PrefixGroup[];
  /** `commits` grouped by bug, in the requested order. */
  bugs: BugGroup[];
  counts: Record<ChangeKind, number>;
  total: number;
}

/** Regroups a week's commits by flag; `commits` must be newest first. */
export function groupByFlag(commits: readonly CommitGroup[]): FlagGroup[] {
  const byFlag = new Map<string, FlagChange[]>();
  for (const { commit, events } of commits) {
    for (const event of events) {
      const list = byFlag.get(event.flag);
      if (list) list.push({ commit, event });
      else byFlag.set(event.flag, [{ commit, event }]);
    }
  }
  return [...byFlag].map(([flag, changes]) => ({ flag, changes: changes.reverse() }));
}

export const MIN_PREFIX_GROUP = 3;

/**
 * Groups flags sharing their first two name segments when at least `MIN_PREFIX_GROUP` do,
 * then the remaining ones by their first segment, however few. Groups are labelled with the
 * members' longest common dotted prefix, so a lone flag shows its full parent path. Names
 * without a dot go last as Other.
 */
export function groupByPrefix(flags: readonly FlagGroup[], sort: ChangeSort): PrefixGroup[] {
  const order = new Map(flags.map((f, i) => [f, i]));
  const groups: PrefixGroup[] = [];
  let rest: FlagGroup[] = [...flags];
  for (const [depth, min] of [
    [2, MIN_PREFIX_GROUP],
    [1, 1],
  ]) {
    const byKey = new Map<string, FlagGroup[]>();
    for (const f of rest) {
      const parts = f.flag.split(".");
      // The last segment is the flag's own name, never a shared prefix.
      const key = parts.length > depth ? parts.slice(0, depth).join(".") : "";
      const list = byKey.get(key);
      if (list) list.push(f);
      else byKey.set(key, [f]);
    }
    rest = [];
    for (const [key, members] of byKey) {
      if (key && members.length >= min!) {
        groups.push({ prefix: commonPrefix(members.map((m) => m.flag)), flags: members });
      } else rest.push(...members);
    }
  }
  // Members stay newest first, so a group's first member is its most recent change.
  groups.sort((a, b) => order.get(a.flags[0]!)! - order.get(b.flags[0]!)!);
  if (rest.length) {
    rest.sort((a, b) => order.get(a)! - order.get(b)!);
    groups.push({ prefix: null, flags: rest });
  }
  if (sort === "name") {
    for (const g of groups) g.flags.sort((a, b) => compare(a.flag, b.flag));
    groups.sort((a, b) =>
      a.prefix === null ? 1 : b.prefix === null ? -1 : compare(a.prefix, b.prefix),
    );
  }
  return groups;
}

/** Groups commits by their first bug; `commits` must be newest first. */
export function groupByBug(commits: readonly CommitGroup[], sort: ChangeSort): BugGroup[] {
  const byKey = new Map<string, BugGroup>();
  for (const c of commits) {
    const bug = c.commit.bugs[0] ?? null;
    const key = bug === null ? c.commit.sha : String(bug);
    const group = byKey.get(key);
    if (group) group.commits.push(c);
    else byKey.set(key, { bug, commits: [c] });
  }
  const groups = [...byKey.values()];
  for (const g of groups) g.commits.reverse();
  if (sort === "name") {
    // Stable, so commits without a bug keep their date order at the end.
    groups.sort((a, b) =>
      a.bug === null ? (b.bug === null ? 0 : 1) : b.bug === null ? -1 : a.bug - b.bug,
    );
  }
  return groups;
}

/** Code unit order, like the data files. */
const compare = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** Longest common sequence of dotted segments, excluding each name's last segment. */
function commonPrefix(names: readonly string[]): string {
  const split = names.map((n) => n.split(".").slice(0, -1));
  const first = split[0]!;
  let n = first.length;
  for (const parts of split) {
    let i = 0;
    while (i < n && parts[i] === first[i]) i++;
    n = i;
  }
  return first.slice(0, n).join(".");
}

/** Backout commits plus, when the reverted commit is in the loaded data, that commit too. */
export function hiddenBackoutCommits(shards: readonly Shard[]): Set<string> {
  const loaded = new Set<string>();
  for (const s of shards) for (const c of s.commits) loaded.add(c.sha);
  const hidden = new Set<string>();
  for (const s of shards) {
    for (const c of s.commits) {
      if (!c.backout) continue;
      hidden.add(c.sha);
      for (const r of c.reverts ?? []) if (loaded.has(r)) hidden.add(r);
    }
  }
  return hidden;
}

export function groupWeeks(
  shards: readonly Shard[],
  sources: readonly SourceSpec[],
  filters: ChangeFilters,
): WeekGroup[] {
  const tierOf = new Map(sources.map((s) => [s.id, s.tier]));
  const hidden = filters.backouts ? new Set<string>() : hiddenBackoutCommits(shards);
  const tokens = tokenize(filters.q);

  const keep = (e: FlagEvent): boolean =>
    (!filters.action.length || filters.action.includes(changeKind(e))) &&
    (!filters.source.length || filters.source.includes(e.source)) &&
    (!filters.tier.length || filters.tier.includes(tierOf.get(e.source) as Tier)) &&
    (!filters.type.length ||
      valueTypes([...(e.before ?? []), ...(e.after ?? [])]).some((t) =>
        filters.type.includes(t),
      )) &&
    (!tokens.length || matchesTokens(e.flag.toLowerCase(), tokens));

  return shards.map((shard) => {
    const byCommit = new Map<string, FlagEvent[]>();
    for (const e of shard.events) {
      if (hidden.has(e.commit) || !keep(e)) continue;
      const list = byCommit.get(e.commit);
      if (list) list.push(e);
      else byCommit.set(e.commit, [e]);
    }
    const counts = emptyCounts();
    const commits: CommitGroup[] = [];
    for (const commit of shard.commits) {
      const events = byCommit.get(commit.sha);
      if (!events) continue;
      for (const e of events) counts[changeKind(e)]++;
      commits.push({ commit, events });
    }
    commits.reverse();
    const flags = groupByFlag(commits);
    return {
      week: shard.week,
      commits,
      flags,
      groups: groupByPrefix(flags, filters.sort),
      bugs: groupByBug(commits, filters.sort),
      counts,
      total: KINDS.reduce((n, k) => n + counts[k], 0),
    };
  });
}
