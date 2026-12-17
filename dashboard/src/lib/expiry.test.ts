import { describe, expect, it } from "vitest";
import type { Variant } from "../data/contract.ts";
import { expiredSince } from "./expiry.ts";

const milestone = (value: string): Variant[] => [{ value, type: "milestone" }];
const never: Variant[] = [{ value: "true", type: "never-expire" }];

describe("expiredSince", () => {
  it.each<{
    name: string;
    defs: Record<string, Variant[]>;
    trunk: number;
    want: number | null;
  }>([
    {
      name: "expiry before trunk",
      defs: { "flag-metadata": milestone("93") },
      trunk: 105,
      want: 94,
    },
    {
      name: "expiry one below trunk",
      defs: { "flag-metadata": milestone("104") },
      trunk: 105,
      want: 105,
    },
    {
      name: "expiry equals trunk",
      defs: { "flag-metadata": milestone("105") },
      trunk: 105,
      want: null,
    },
    {
      name: "expiry after trunk",
      defs: { "flag-metadata": milestone("106") },
      trunk: 105,
      want: null,
    },
    { name: "never expires", defs: { "flag-metadata": milestone("-1") }, trunk: 105, want: null },
    { name: "no expiry", defs: { "flag-metadata": milestone("") }, trunk: 105, want: null },
    {
      name: "never-expire list wins",
      defs: { "flag-metadata": milestone("93"), "flag-never-expire": never },
      trunk: 105,
      want: null,
    },
    { name: "no metadata", defs: {}, trunk: 105, want: null },
    { name: "unknown trunk", defs: { "flag-metadata": milestone("93") }, trunk: NaN, want: null },
  ])("$name", ({ defs, trunk, want }) => {
    expect(expiredSince(defs, trunk)).toBe(want);
  });
});
