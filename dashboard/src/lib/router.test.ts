import { describe, expect, it } from "vitest";
import {
  defaultChangesParams,
  defaultFlagsParams,
  flagHref,
  formatRoute,
  parseHash,
} from "./router.ts";
import type { Route } from "./router.ts";

describe("parseHash", () => {
  it.each([
    { name: "empty", hash: "", want: { name: "home" } },
    { name: "hash only", hash: "#", want: { name: "home" } },
    { name: "root", hash: "#/", want: { name: "home" } },
    {
      name: "changes defaults",
      hash: "#/firefox/changes",
      want: { name: "changes", browser: "firefox", params: defaultChangesParams() },
    },
    {
      name: "browser alone means changes",
      hash: "#/firefox",
      want: { name: "changes", browser: "firefox", params: defaultChangesParams() },
    },
    {
      name: "changes with all filters",
      hash: "#/firefox/changes?weeks=16&source=all-js,static-prefs&tier=core&action=added,changed&type=boolean,string&backouts=1&q=web%20gpu&group=bug&sort=date",
      want: {
        name: "changes",
        browser: "firefox",
        params: {
          weeks: 16,
          source: ["all-js", "static-prefs"],
          tier: ["core"],
          action: ["added", "changed"],
          type: ["boolean", "string"],
          backouts: true,
          q: "web gpu",
          group: "bug",
          sort: "date",
        },
      },
    },
    {
      name: "invalid values fall back to defaults",
      hash: "#/firefox/changes?weeks=-3&tier=bogus&action=nope&type=float",
      want: { name: "changes", browser: "firefox", params: defaultChangesParams() },
    },
    {
      name: "flags with filters",
      hash: "#/firefox/flags?q=webgpu&status=all&sort=last&source=all-js&type=number",
      want: {
        name: "flags",
        browser: "firefox",
        params: {
          q: "webgpu",
          status: "all",
          source: ["all-js"],
          tier: [],
          type: ["number"],
          sort: "last",
        },
      },
    },
    {
      name: "flags with invalid status",
      hash: "#/firefox/flags?status=weird",
      want: { name: "flags", browser: "firefox", params: defaultFlagsParams() },
    },
    {
      name: "flag detail decodes the name",
      hash: "#/firefox/flag/a.b%2Fc%3Fd",
      want: { name: "flag", browser: "firefox", flag: "a.b/c?d" },
    },
    {
      name: "unknown view",
      hash: "#/firefox/nope",
      want: { name: "notfound", hash: "#/firefox/nope" },
    },
    {
      name: "bad encoding",
      hash: "#/firefox/flag/%E0%A4%A",
      want: { name: "notfound", hash: "#/firefox/flag/%E0%A4%A" },
    },
  ] satisfies { name: string; hash: string; want: Route }[])("$name", ({ hash, want }) => {
    expect(parseHash(hash)).toEqual(want);
  });
});

describe("formatRoute", () => {
  it.each([
    { name: "home", route: { name: "home" } as Route, want: "#/" },
    {
      name: "changes defaults omit every parameter",
      route: { name: "changes", browser: "firefox", params: defaultChangesParams() } as Route,
      want: "#/firefox/changes",
    },
    {
      name: "flags defaults omit every parameter",
      route: { name: "flags", browser: "firefox", params: defaultFlagsParams() } as Route,
      want: "#/firefox/flags",
    },
    {
      name: "show backouts",
      route: {
        name: "changes",
        browser: "firefox",
        params: { ...defaultChangesParams(), backouts: true },
      } as Route,
      want: "#/firefox/changes?backouts=1",
    },
    {
      name: "flag name is encoded",
      route: { name: "flag", browser: "firefox", flag: "a b/c" } as Route,
      want: "#/firefox/flag/a%20b%2Fc",
    },
  ])("$name", ({ route, want }) => {
    expect(formatRoute(route)).toBe(want);
  });

  it("builds flag links", () => {
    expect(flagHref("firefox", "dom.webgpu.enabled")).toBe("#/firefox/flag/dom.webgpu.enabled");
  });
});

describe("round trips", () => {
  it.each([
    { name: "home", route: { name: "home" } as Route },
    {
      name: "changes defaults",
      route: { name: "changes", browser: "firefox", params: defaultChangesParams() } as Route,
    },
    {
      name: "changes full",
      route: {
        name: "changes",
        browser: "firefox",
        params: {
          weeks: 24,
          source: ["all-js", "static-prefs"],
          tier: ["core", "legacy"],
          action: ["removed", "moved"],
          type: ["number"],
          backouts: true,
          q: "a&b=c, d",
          group: "bug",
          sort: "date",
        },
      } as Route,
    },
    {
      name: "flags full",
      route: {
        name: "flags",
        browser: "firefox",
        params: {
          q: "x y",
          status: "removed",
          source: ["devtools-js"],
          tier: ["extra"],
          type: ["string"],
          sort: "last",
        },
      } as Route,
    },
    {
      name: "flag with unusual characters",
      route: { name: "flag", browser: "firefox", flag: "ünï.cödé/x?y#z" } as Route,
    },
  ])("$name", ({ route }) => {
    expect(parseHash(formatRoute(route))).toEqual(route);
  });
});
