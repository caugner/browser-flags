import { describe, expect, it } from "vitest";
import type { Variant } from "../data/contract.ts";
import {
  substitutionLabel,
  summarizeDefs,
  summarizeVariants,
  truncate,
  valueLabel,
  variantAttrs,
} from "./values.ts";

describe("valueLabel", () => {
  it.each([
    { name: "nightly", value: "@IS_NIGHTLY_BUILD@", want: "true on Nightly, else false" },
    { name: "not nightly", value: "@IS_NOT_NIGHTLY_BUILD@", want: "false on Nightly, else true" },
    { name: "android", value: "@IS_ANDROID@", want: "true on Android, else false" },
    {
      name: "not release or beta",
      value: "@IS_NOT_RELEASE_OR_BETA@",
      want: "false on Release or Beta, else true",
    },
    {
      name: "unknown substitution stays raw",
      value: "@IS_SOMETHING_NEW@",
      want: "@IS_SOMETHING_NEW@",
    },
    { name: "plain bool", value: "true", want: "true" },
    { name: "string literal", value: '"auto"', want: '"auto"' },
    { name: "expression", value: "5 * 1024", want: "5 * 1024" },
    {
      name: "substitution inside expression stays raw",
      value: "@IS_ANDROID@ ? 1 : 2",
      want: "@IS_ANDROID@ ? 1 : 2",
    },
  ])("$name", ({ value, want }) => {
    expect(valueLabel(value)).toBe(want);
  });

  it("returns null for non-substitutions", () => {
    expect(substitutionLabel("true")).toBeNull();
  });
});

describe("substitutionLabel coverage", () => {
  const names = [
    ["NIGHTLY_BUILD", "Nightly"],
    ["EARLY_BETA_OR_EARLIER", "Early Beta or earlier"],
    ["RELEASE_OR_BETA", "Release or Beta"],
    ["ANDROID", "Android"],
    ["MOBILE", "mobile"],
    ["DESKTOP", "desktop"],
    ["XP_MACOSX", "macOS"],
    ["XP_WIN", "Windows"],
    ["XP_UNIX", "Unix"],
    ["IOS", "iOS"],
    ["NIGHTLY_OR_DEV_EDITION", "Nightly or Developer Edition"],
    ["MOZILLA_OFFICIAL", "official builds"],
    ["DEV_EDITION", "Developer Edition"],
  ] as const;
  const cases = names.flatMap(([name, label]) => [
    { value: `@IS_${name}@`, want: `true on ${label}, else false` },
    { value: `@IS_NOT_${name}@`, want: `false on ${label}, else true` },
  ]);
  it.each(cases)("$value", ({ value, want }) => {
    expect(substitutionLabel(value)).toBe(want);
  });

  it("keeps the upstream typo raw", () => {
    expect(valueLabel("@EARLY_BETA_OR_EARLIER@")).toBe("@EARLY_BETA_OR_EARLIER@");
  });
});

const v = (value: string, extra: Partial<Variant> = {}): Variant => ({
  value,
  type: "bool",
  ...extra,
});

describe("summarizeVariants", () => {
  it.each([
    { name: "single unconditional", variants: [v("true")], want: "true" },
    {
      name: "single conditional",
      variants: [v("true", { when: "defined(XP_WIN)" })],
      want: "defined(XP_WIN): true",
    },
    {
      name: "several",
      variants: [v("true", { when: "defined(XP_WIN)" }), v("false", { when: "!defined(XP_WIN)" })],
      want: "defined(XP_WIN): true | !defined(XP_WIN): false",
    },
    {
      name: "labelled substitution",
      variants: [v("@IS_NIGHTLY_BUILD@")],
      want: "true on Nightly, else false",
    },
  ])("$name", ({ variants, want }) => {
    expect(summarizeVariants(variants)).toBe(want);
  });
});

describe("summarizeDefs", () => {
  it.each<{ name: string; defs: Record<string, Variant[]>; sources: string[]; want: string }>([
    { name: "one source", defs: { a: [v("1")] }, sources: ["a"], want: "1" },
    {
      name: "same value in two sources",
      defs: { a: [v("1")], b: [v("1")] },
      sources: ["a", "b"],
      want: "1",
    },
    {
      name: "differing sources",
      defs: { a: [v("1")], b: [v("2")] },
      sources: ["a", "b"],
      want: "1 (+1 differing)",
    },
    {
      name: "conditional variants",
      defs: { a: [v("true", { when: "x" }), v("false", { when: "!x" })] },
      sources: ["a"],
      want: "true / false (2 variants)",
    },
    {
      name: "many distinct values",
      defs: { a: [v("1", { when: "x" }), v("2", { when: "y" }), v("3", { when: "z" })] },
      sources: ["a"],
      want: "1 / 2 +1 (3 variants)",
    },
    { name: "missing defs", defs: {}, sources: ["a"], want: "" },
  ])("$name", ({ defs, sources, want }) => {
    expect(summarizeDefs(defs, sources)).toBe(want);
  });
});

describe("variantAttrs and truncate", () => {
  it("lists attributes in a stable order", () => {
    expect(
      variantAttrs(
        v("1", {
          kind: "lockPref",
          locked: true,
          sticky: true,
          mirror: "always",
          meta: { rust: "true" },
        }),
      ),
    ).toEqual(["lockPref", "locked", "sticky", "mirror: always", "rust: true"]);
    expect(variantAttrs(v("1"))).toEqual([]);
  });

  it.each([
    { name: "short", text: "abc", max: 5, want: "abc" },
    { name: "exact", text: "abcde", max: 5, want: "abcde" },
    { name: "long", text: "abcdef", max: 5, want: "abcd…" },
  ])("truncate $name", ({ text, max, want }) => {
    expect(truncate(text, max)).toBe(want);
  });
});
