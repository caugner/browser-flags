import { describe, expect, it } from "vitest";
import type { Meta } from "../data/contract.ts";
import { lineUrl } from "./links.ts";

const urls = {
  commit: "https://example.test/commit/{sha}",
  bug: "https://example.test/bug/{bug}",
  revision: "https://example.test/rev/{revision}",
  file: "https://example.test/blob/{sha}/{path}",
} as Meta["urls"];

describe("lineUrl", () => {
  it.each([
    {
      name: "plain path",
      path: "modules/libpref/init/StaticPrefList.yaml",
      line: 42,
      url: "https://example.test/blob/abc/modules/libpref/init/StaticPrefList.yaml#L42",
    },
    {
      name: "path needing encoding",
      path: "dir/a b.yaml",
      line: 7,
      url: "https://example.test/blob/abc/dir/a%20b.yaml#L7",
    },
  ])("appends the line anchor to the file URL: $name", ({ path, line, url }) => {
    expect(lineUrl(urls, "abc", path, line)).toBe(url);
  });
});
