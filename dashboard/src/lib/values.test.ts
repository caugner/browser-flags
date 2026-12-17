import { describe, expect, it } from "vitest";
import type { Variant } from "../data/contract.ts";
import {
  conditionLabel,
  valueType,
  substitutionLabel,
  summarizeDefs,
  summarizeVariants,
  truncate,
  valueLabel,
  variantAttrs,
  whenLabel,
} from "./values.ts";

describe("valueLabel", () => {
  it.each([
    { name: "nightly", value: "@IS_NIGHTLY_BUILD@", want: "Nightly only" },
    { name: "not nightly", value: "@IS_NOT_NIGHTLY_BUILD@", want: "all but Nightly" },
    { name: "android", value: "@IS_ANDROID@", want: "Android only" },
    {
      name: "not release or beta",
      value: "@IS_NOT_RELEASE_OR_BETA@",
      want: "all but Release or Beta",
    },
    {
      name: "unknown substitution stays raw",
      value: "@IS_SOMETHING_NEW@",
      want: "@IS_SOMETHING_NEW@",
    },
    { name: "empty means no default", value: "", want: "no default" },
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
    { value: `@IS_${name}@`, want: `${label} only` },
    { value: `@IS_NOT_${name}@`, want: `all but ${label}` },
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
      variants: [v("true", { when: "defined(XP_WIN)" }), v("1", { when: "defined(ANDROID)" })],
      want: "defined(XP_WIN): true | defined(ANDROID): 1",
    },
    {
      name: "labelled substitution",
      variants: [v("@IS_NIGHTLY_BUILD@")],
      want: "Nightly only",
    },
    {
      name: "labelled defined pair",
      variants: [v("true", { when: "defined(XP_WIN)" }), v("false", { when: "!defined(XP_WIN)" })],
      want: "Windows only",
    },
  ])("$name", ({ variants, want }) => {
    expect(summarizeVariants(variants)).toBe(want);
  });
});

describe("valueType", () => {
  it.each([
    ["bool", "boolean"],
    ["RelaxedAtomicBool", "boolean"],
    ["SequentiallyConsistentAtomicBool", "boolean"],
    ["int", "number"],
    ["int32_t", "number"],
    ["uint32_t", "number"],
    ["RelaxedAtomicUint32", "number"],
    ["AtomicFloat", "number"],
    ["float", "number"],
    ["string", "string"],
    ["color", "string"],
    ["font", "string"],
    ["String", "string"],
    ["DataMutexString", "string"],
    ["expr", null],
  ] as const)("%s", (type, want) => {
    expect(valueType(type)).toBe(want);
  });
});

describe("conditionLabel", () => {
  const pair = (on: string, off: string, extra: Partial<Variant> = {}) => [
    v(off, { when: "!defined(NIGHTLY_BUILD)" }),
    v(on, { when: "defined(NIGHTLY_BUILD)", ...extra }),
  ];
  it.each<{ name: string; variants: Variant[]; want: string | null }>([
    { name: "true only on the build", variants: pair("true", "false"), want: "Nightly only" },
    { name: "false only on the build", variants: pair("false", "true"), want: "all but Nightly" },
    { name: "other values", variants: pair("2", "0"), want: "2 on Nightly, else 0" },
    {
      name: "either order and spacing",
      variants: [
        v("true", { when: "defined( XP_MACOSX )" }),
        v("false", { when: "! defined(XP_MACOSX)" }),
      ],
      want: "macOS only",
    },
    {
      name: "unknown build define stays raw",
      variants: [
        v("true", { when: "defined(MOZ_WEBRTC)" }),
        v("false", { when: "!defined(MOZ_WEBRTC)" }),
      ],
      want: null,
    },
    {
      name: "different defines",
      variants: [v("true", { when: "defined(XP_WIN)" }), v("false", { when: "!defined(ANDROID)" })],
      want: null,
    },
    {
      name: "both negated",
      variants: [v("true", { when: "!defined(XP_WIN)" }), v("false", { when: "!defined(XP_WIN)" })],
      want: null,
    },
    { name: "differing attributes", variants: pair("true", "false", { locked: true }), want: null },
    {
      name: "compound condition",
      variants: [
        v("true", { when: "defined(XP_WIN) && defined(MOZ_SANDBOX)" }),
        v("false", { when: "!(defined(XP_WIN) && defined(MOZ_SANDBOX))" }),
      ],
      want: null,
    },
  ])("$name", ({ variants, want }) => {
    expect(conditionLabel(variants)).toBe(want);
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
    {
      name: "no-default source skipped when listed first",
      defs: { a: [v("", { type: "int" })], b: [v("1", { type: "int" })] },
      sources: ["a", "b"],
      want: "1",
    },
    {
      name: "no-default source skipped when listed second",
      defs: { a: [v("1")], b: [v("", { type: "int" })] },
      sources: ["a", "b"],
      want: "1",
    },
    {
      name: "only no-default sources",
      defs: { a: [v("", { type: "color" })] },
      sources: ["a"],
      want: "no default",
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

describe("typed value labels", () => {
  it.each([
    { name: "no status", value: "", type: "status", want: "no status" },
    { name: "status stays raw", value: "experimental", type: "status", want: "experimental" },
    { name: "never expires", value: "-1", type: "milestone", want: "never expires" },
    { name: "expiry", value: "104", type: "milestone", want: "expires after M104" },
    { name: "no expiry", value: "", type: "milestone", want: "no expiry" },
    { name: "never-expire list", value: "true", type: "never-expire", want: "never expires" },
    { name: "all platforms", value: "kOsAll", type: "SINGLE_VALUE_TYPE", want: "all platforms" },
    {
      name: "platform mask",
      value: "kOsLinux | kOsMac | kOsWin",
      type: "FEATURE_VALUE_TYPE",
      want: "Linux, macOS, Windows",
    },
    {
      name: "owner only and Lacros",
      value: "kOsCrOSOwnerOnly | kOsLacros",
      type: "FEATURE_WITH_PARAMS_VALUE_TYPE",
      want: "ChromeOS (owner only), Lacros",
    },
    { name: "no platforms", value: "0", type: "SINGLE_VALUE_TYPE", want: "no platforms" },
    {
      name: "unknown token",
      value: "kOsMagic | kOsIos",
      type: "SINGLE_VALUE_TYPE",
      want: "kOsMagic, iOS",
    },
    { name: "empty untyped", value: "", type: "bool", want: "no default" },
    { name: "firefox value untouched", value: "true", type: "bool", want: "true" },
    {
      name: "firefox substitution",
      value: "@IS_NIGHTLY_BUILD@",
      type: "bool",
      want: "Nightly only",
    },
  ])("valueLabel $name", ({ value, type, want }) => {
    expect(valueLabel(value, type)).toBe(want);
  });

  it.each([
    { name: "Blink platform", when: "platform=Android", want: "Android" },
    { name: "preprocessor condition", when: "defined(XP_WIN)", want: "defined(XP_WIN)" },
    { name: "Buildflag", when: "BUILDFLAG(IS_ANDROID)", want: "BUILDFLAG(IS_ANDROID)" },
  ])("whenLabel $name", ({ when, want }) => {
    expect(whenLabel(when)).toBe(want);
  });

  it("summarizes Blink variants with platform labels", () => {
    const status = (value: string, when?: string): Variant => ({
      value,
      type: "status",
      ...(when && { when }),
    });
    expect(summarizeVariants([status("test"), status("experimental", "platform=Android")])).toBe(
      "test | Android: experimental",
    );
    expect(summarizeVariants([status("")])).toBe("no status");
    expect(summarizeDefs({ a: [status("stable")] }, ["a"])).toBe("stable");
    expect(summarizeDefs({ a: [{ value: "kOsAll", type: "SINGLE_VALUE_TYPE" }] }, ["a"])).toBe(
      "all platforms",
    );
  });

  it("ignores expiry sources when summarizing a flag", () => {
    const defs = {
      a: [{ value: "kOsAll", type: "SINGLE_VALUE_TYPE" }],
      m: [{ value: "104", type: "milestone" }],
      n: [{ value: "true", type: "never-expire" }],
    };
    expect(summarizeDefs(defs, ["a", "m", "n"])).toBe("all platforms");
    expect(summarizeDefs({ m: defs.m }, ["m"])).toBe("expires after M104");
  });
});
