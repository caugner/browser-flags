export interface SearchIndex {
  names: readonly string[];
  lower: readonly string[];
}

export interface Match {
  /** Index into `SearchIndex.names`. */
  index: number;
  /** 0 exact, 1 prefix, 2 segment prefix, 3 substring (summed over tokens). */
  rank: number;
}

export function buildIndex(names: readonly string[]): SearchIndex {
  return { names, lower: names.map((n) => n.toLowerCase()) };
}

export function tokenize(query: string): string[] {
  return query.toLowerCase().split(/\s+/).filter(Boolean);
}

/** Rank of one token against a lowercase name, or -1 when it is not a substring. */
export function tokenRank(name: string, token: string): number {
  if (name === token) return 0;
  const at = name.indexOf(token);
  if (at < 0) return -1;
  if (at === 0) return 1;
  for (let i = at; i >= 0; i = name.indexOf(token, i + 1)) {
    const prev = name[i - 1];
    if (prev === "." || prev === "-") return 2;
  }
  return 3;
}

/** Every token must be a substring of the name. */
export function matchesTokens(lowerName: string, tokens: readonly string[]): boolean {
  return tokens.every((t) => lowerName.includes(t));
}

/** Ranked matches: best rank first, then by name. An empty query matches everything in order. */
export function search(index: SearchIndex, query: string): Match[] {
  const tokens = tokenize(query);
  const out: Match[] = [];
  for (let i = 0; i < index.lower.length; i++) {
    const name = index.lower[i]!;
    let rank = 0;
    let ok = true;
    for (const t of tokens) {
      const r = tokenRank(name, t);
      if (r < 0) {
        ok = false;
        break;
      }
      rank += r;
    }
    if (ok) out.push({ index: i, rank });
  }
  if (tokens.length) {
    out.sort(
      (a, b) => a.rank - b.rank || compareNames(index.lower[a.index]!, index.lower[b.index]!),
    );
  }
  return out;
}

function compareNames(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}
