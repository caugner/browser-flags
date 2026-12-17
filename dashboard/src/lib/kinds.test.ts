import { describe, expect, it } from "vitest";
import type { FlagEvent, Variant } from "../data/contract.ts";
import { changeKind } from "./kinds.ts";
import type { ChangeKind } from "./kinds.ts";

const b = (value: string, when?: string): Variant => ({
  value,
  type: "bool",
  ...(when && { when }),
});
const nightlyOnly = [b("false", "!defined(NIGHTLY_BUILD)"), b("true", "defined(NIGHTLY_BUILD)")];
const windowsOnly = [b("false", "!defined(XP_WIN)"), b("true", "defined(XP_WIN)")];

describe("changeKind", () => {
  it.each<{
    name: string;
    event: Pick<FlagEvent, "action" | "before" | "after">;
    want: ChangeKind;
  }>([
    { name: "added stays added", event: { action: "added", after: [b("true")] }, want: "added" },
    {
      name: "false -> true",
      event: { action: "changed", before: [b("false")], after: [b("true")] },
      want: "enabled",
    },
    {
      name: "true -> false",
      event: { action: "changed", before: [b("true")], after: [b("false")] },
      want: "disabled",
    },
    {
      name: "false -> Nightly only",
      event: { action: "changed", before: [b("false")], after: nightlyOnly },
      want: "enabled",
    },
    {
      name: "Nightly only -> true",
      event: { action: "changed", before: nightlyOnly, after: [b("true")] },
      want: "shipping",
    },
    {
      name: "@IS_NIGHTLY_BUILD@ -> true",
      event: { action: "changed", before: [b("@IS_NIGHTLY_BUILD@")], after: [b("true")] },
      want: "shipping",
    },
    {
      name: "Windows only -> true",
      event: { action: "changed", before: windowsOnly, after: [b("true")] },
      want: "enabled",
    },
    {
      name: "true -> Nightly only",
      event: { action: "changed", before: [b("true")], after: nightlyOnly },
      want: "disabled",
    },
    {
      name: "Nightly only -> false",
      event: { action: "changed", before: nightlyOnly, after: [b("false")] },
      want: "disabled",
    },
    {
      name: "Nightly only -> Windows only",
      event: { action: "changed", before: nightlyOnly, after: windowsOnly },
      want: "changed",
    },
    {
      name: "same value, other attributes",
      event: { action: "changed", before: [b("true")], after: [b("true")] },
      want: "changed",
    },
    {
      name: "non-boolean",
      event: {
        action: "changed",
        before: [{ value: "0", type: "int" }],
        after: [{ value: "1", type: "int" }],
      },
      want: "changed",
    },
    {
      name: "boolean expression stays changed",
      event: { action: "changed", before: [b("false")], after: [b("!foo")] },
      want: "changed",
    },
    {
      name: "type change from int",
      event: { action: "changed", before: [{ value: "0", type: "int" }], after: [b("true")] },
      want: "changed",
    },
  ])("$name", ({ event, want }) => {
    expect(changeKind(event)).toBe(want);
  });
});

describe("changeKind for Blink status", () => {
  const st = (value: string, when?: string): Variant => ({
    value,
    type: "status",
    ...(when && { when }),
  });
  it.each<{ name: string; before: Variant[]; after: Variant[]; want: ChangeKind }>([
    {
      name: "test -> experimental",
      before: [st("test")],
      after: [st("experimental")],
      want: "enabled",
    },
    {
      name: "experimental -> stable",
      before: [st("experimental")],
      after: [st("stable")],
      want: "shipping",
    },
    { name: "test -> stable", before: [st("test")], after: [st("stable")], want: "shipping" },
    {
      name: "stable -> experimental",
      before: [st("stable")],
      after: [st("experimental")],
      want: "disabled",
    },
    {
      name: "experimental -> test",
      before: [st("experimental")],
      after: [st("test")],
      want: "disabled",
    },
    { name: "none -> test", before: [st("")], after: [st("test")], want: "enabled" },
    {
      name: "missing variant counts as none",
      before: [st("", "platform=Win")],
      after: [st("test")],
      want: "enabled",
    },
    { name: "stable -> none", before: [st("stable")], after: [], want: "disabled" },
    {
      name: "equal",
      before: [st("test")],
      after: [st("test"), st("stable", "platform=Android")],
      want: "changed",
    },
    {
      name: "only a platform changes",
      before: [st("test"), st("experimental", "platform=Win")],
      after: [st("test"), st("stable", "platform=Win")],
      want: "changed",
    },
    { name: "unknown status", before: [st("test")], after: [st("beta")], want: "changed" },
  ])("$name", ({ before, after, want }) => {
    expect(changeKind({ action: "changed", before, after })).toBe(want);
  });

  it("keeps added and removed", () => {
    expect(changeKind({ action: "added", after: [st("test")] })).toBe("added");
    expect(changeKind({ action: "removed", before: [st("stable")] })).toBe("removed");
  });
});
