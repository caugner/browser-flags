import type { Shard, WeekLabel } from "./contract.ts";
import type { FlagRow, FlagsTableFile, HistoryFile, IndexFile } from "./prepared.ts";

export class FetchError extends Error {
  readonly url: string;
  constructor(url: string, reason: string) {
    super(`Could not load ${url}: ${reason}`);
    this.name = "FetchError";
    this.url = url;
  }
}

export function decodeFlags(file: FlagsTableFile): FlagRow[] {
  return file.rows.map(
    ([name, status, sources, display, first, last, removed, bucket, types, doc]) => ({
      name,
      status,
      sources,
      display,
      first,
      last,
      removed,
      bucket,
      types,
      doc,
    }),
  );
}

export interface Api {
  getIndex(): Promise<IndexFile>;
  getFlags(browser: string): Promise<FlagRow[]>;
  getWeek(browser: string, week: WeekLabel): Promise<Shard>;
  getHistory(browser: string, bucket: string): Promise<HistoryFile>;
}

export function createApi(
  baseUrl: string = import.meta.env.BASE_URL,
  fetchFn: typeof fetch = (...args) => fetch(...args),
): Api {
  const root = baseUrl.endsWith("/") ? baseUrl : `${baseUrl}/`;
  const cache = new Map<string, Promise<unknown>>();

  async function load<T>(path: string): Promise<T> {
    const url = `${root}data/${path}`;
    let promise = cache.get(url) as Promise<T> | undefined;
    if (!promise) {
      promise = (async () => {
        let res: Response;
        try {
          res = await fetchFn(url);
        } catch (e) {
          throw new FetchError(url, e instanceof Error ? e.message : "network error");
        }
        if (!res.ok) throw new FetchError(url, `HTTP ${res.status}`);
        try {
          return (await res.json()) as T;
        } catch {
          throw new FetchError(url, "invalid JSON");
        }
      })();
      cache.set(url, promise);
      // A failed request must be retryable.
      promise.catch(() => cache.delete(url));
    }
    return promise;
  }

  const seg = encodeURIComponent;
  const flagsCache = new Map<string, Promise<FlagRow[]>>();
  return {
    getIndex: () => load<IndexFile>("index.json"),
    getFlags(browser) {
      let rows = flagsCache.get(browser);
      if (!rows) {
        rows = load<FlagsTableFile>(`${seg(browser)}/flags.json`).then(decodeFlags);
        flagsCache.set(browser, rows);
        rows.catch(() => flagsCache.delete(browser));
      }
      return rows;
    },
    getWeek: (browser, week) => load<Shard>(`${seg(browser)}/weeks/${seg(week)}.json`),
    getHistory: (browser, bucket) =>
      load<HistoryFile>(`${seg(browser)}/history/${seg(bucket)}.json`),
  };
}

export const api: Api = createApi();
