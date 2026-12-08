import type { Action, Commit, FlagEvent, Shard, SourceSpec, Tier } from "../data/contract.ts";
import { ACTIONS } from "./router.ts";
import { matchesTokens, tokenize } from "./search.ts";

export interface ChangeFilters {
  source: readonly string[];
  tier: readonly Tier[];
  action: readonly Action[];
  backouts: boolean;
  q: string;
}

export interface CommitGroup {
  commit: Commit;
  events: FlagEvent[];
}

export interface WeekGroup {
  week: string;
  /** Newest first. */
  commits: CommitGroup[];
  counts: Record<Action, number>;
  total: number;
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
    (!filters.action.length || filters.action.includes(e.action)) &&
    (!filters.source.length || filters.source.includes(e.source)) &&
    (!filters.tier.length || filters.tier.includes(tierOf.get(e.source) as Tier)) &&
    (!tokens.length || matchesTokens(e.flag.toLowerCase(), tokens));

  return shards.map((shard) => {
    const byCommit = new Map<string, FlagEvent[]>();
    for (const e of shard.events) {
      if (hidden.has(e.commit) || !keep(e)) continue;
      const list = byCommit.get(e.commit);
      if (list) list.push(e);
      else byCommit.set(e.commit, [e]);
    }
    const counts = Object.fromEntries(ACTIONS.map((a) => [a, 0])) as Record<Action, number>;
    const commits: CommitGroup[] = [];
    for (const commit of shard.commits) {
      const events = byCommit.get(commit.sha);
      if (!events) continue;
      for (const e of events) counts[e.action]++;
      commits.push({ commit, events });
    }
    commits.reverse();
    return { week: shard.week, commits, counts, total: ACTIONS.reduce((n, a) => n + counts[a], 0) };
  });
}
