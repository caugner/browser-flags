import { describe, expect, it, vi } from "vitest";
import { createApi, decodeFlags, FetchError } from "./api.ts";
import type { FlagsTableFile } from "./prepared.ts";
import { FLAG_COLS } from "./prepared.ts";

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

describe("createApi", () => {
  it("builds URLs from the base, memoizes and encodes segments", async () => {
    const fetchFn = vi.fn(async () => json({ ok: true }));
    const api = createApi("/browser-flags/", fetchFn as unknown as typeof fetch);
    await api.getWeek("firefox", "2023-W38");
    await api.getWeek("firefox", "2023-W38");
    await api.getHistory("firefox", "0a");
    await api.getIndex();
    expect(fetchFn.mock.calls.map((c) => (c as unknown[])[0])).toEqual([
      "/browser-flags/data/firefox/weeks/2023-W38.json",
      "/browser-flags/data/firefox/history/0a.json",
      "/browser-flags/data/index.json",
    ]);
  });

  it.each([
    { name: "HTTP error", fetchFn: async () => json({}, 404), message: "HTTP 404" },
    {
      name: "network error",
      fetchFn: async () => {
        throw new TypeError("offline");
      },
      message: "offline",
    },
    { name: "invalid JSON", fetchFn: async () => new Response("<html>"), message: "invalid JSON" },
  ])("rejects with FetchError on $name and retries afterwards", async ({ fetchFn, message }) => {
    const spy = vi.fn(fetchFn);
    const api = createApi("./", spy as unknown as typeof fetch);
    await expect(api.getIndex()).rejects.toThrow(FetchError);
    await expect(api.getIndex()).rejects.toThrow(message);
    expect(spy).toHaveBeenCalledTimes(2);
  });

  it("decodes the columnar flags table once", async () => {
    const table: FlagsTableFile = {
      schema: 1,
      browser: "firefox",
      commit: "c",
      cols: FLAG_COLS,
      rows: [
        [
          "a.b",
          "active",
          ["all-js"],
          "true",
          ["2023-01-01T00:00:00Z", "1"],
          null,
          null,
          "0a",
          ["boolean"],
          "",
        ],
      ],
    };
    const fetchFn = vi.fn(async () => json(table));
    const api = createApi("./", fetchFn as unknown as typeof fetch);
    const [a, b] = await Promise.all([api.getFlags("firefox"), api.getFlags("firefox")]);
    expect(a).toBe(b);
    expect(a).toEqual(decodeFlags(table));
    expect(a[0]).toMatchObject({ name: "a.b", bucket: "0a", last: null });
    expect(fetchFn).toHaveBeenCalledTimes(1);
  });
});
