import { describe, expect, it } from "vitest";
import { buildIndex, search, tokenRank } from "./search.ts";

const NAMES = [
  "browser.webgpu.enabled",
  "dom.webgpu",
  "dom.webgpu.enabled",
  "dom.webgpu.enable",
  "gfx.webgpu-extra",
  "network.http.webgpu",
  "webgpu",
  "xwebgpu.thing",
  "layout.css.has-selector.enabled",
];
const index = buildIndex(NAMES);
const names = (q: string) => search(index, q).map((m) => NAMES[m.index]);

describe("tokenRank", () => {
  it.each([
    { name: "exact", haystack: "webgpu", token: "webgpu", want: 0 },
    { name: "prefix", haystack: "webgpu.x", token: "webgpu", want: 1 },
    { name: "segment after dot", haystack: "dom.webgpu", token: "webgpu", want: 2 },
    { name: "segment after dash", haystack: "a-webgpu", token: "webgpu", want: 2 },
    {
      name: "later segment wins over earlier substring",
      haystack: "xwebgpu.webgpu",
      token: "webgpu",
      want: 2,
    },
    { name: "substring", haystack: "xwebgpu", token: "webgpu", want: 3 },
    { name: "no match", haystack: "dom.gpu", token: "webgpu", want: -1 },
  ])("$name", ({ haystack, token, want }) => {
    expect(tokenRank(haystack, token)).toBe(want);
  });
});

describe("search", () => {
  it.each([
    {
      name: "ranks exact, prefix, segment prefix, substring, then name",
      query: "webgpu",
      want: [
        "webgpu",
        "browser.webgpu.enabled",
        "dom.webgpu",
        "dom.webgpu.enable",
        "dom.webgpu.enabled",
        "gfx.webgpu-extra",
        "network.http.webgpu",
        "xwebgpu.thing",
      ],
    },
    { name: "is case-insensitive", query: "WebGPU.thing", want: ["xwebgpu.thing"] },
    { name: "requires every token", query: "dom enabled", want: ["dom.webgpu.enabled"] },
    { name: "token order does not matter", query: "enabled dom", want: ["dom.webgpu.enabled"] },
    {
      name: "exact beats prefix",
      query: "dom.webgpu",
      want: ["dom.webgpu", "dom.webgpu.enable", "dom.webgpu.enabled"],
    },
    { name: "no match", query: "nonexistent", want: [] },
    { name: "has-selector", query: "has-sel", want: ["layout.css.has-selector.enabled"] },
  ])("$name", ({ query, want }) => {
    expect(names(query)).toEqual(want);
  });

  it("returns everything in order for a blank query", () => {
    expect(names("   ")).toEqual(NAMES);
  });
});
