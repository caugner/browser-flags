import { describe, expect, it } from "vitest";
import { browserDisplay } from "./browsers.ts";

describe("browserDisplay", () => {
  it.each([
    {
      id: "firefox",
      want: {
        version: "v123",
        refVersion: "version 123",
        listVersion: "123",
        trunk: "version 148.0a1",
        revision: "D188384",
        bug: "Bug 7",
        expiry: false,
        note: false,
      },
    },
    {
      id: "chromium",
      want: {
        version: "M123",
        refVersion: "M123",
        listVersion: "M123",
        trunk: "trunk M123",
        revision: "CL 3696276",
        bug: "crbug 7",
        expiry: true,
        note: true,
      },
    },
    {
      id: "unknown",
      want: {
        version: "v123",
        refVersion: "version 123",
        listVersion: "123",
        trunk: "version 148.0a1",
        revision: "D188384",
        bug: "Bug 7",
        expiry: false,
        note: false,
      },
    },
    {
      id: "constructor",
      want: {
        version: "v123",
        refVersion: "version 123",
        listVersion: "123",
        trunk: "version 148.0a1",
        revision: "D188384",
        bug: "Bug 7",
        expiry: false,
        note: false,
      },
    },
  ])("$id", ({ id, want }) => {
    const d = browserDisplay(id);
    const chromium = id === "chromium";
    expect({
      version: d.version("123"),
      refVersion: d.refVersion("123"),
      listVersion: d.listVersion("123"),
      trunk: d.trunk(chromium ? "123" : "148.0a1"),
      revision: d.revision(chromium ? "3696276" : "D188384"),
      bug: d.bug(7),
      expiry: d.expiry,
      note: d.defaultsNote !== null,
    }).toEqual(want);
  });
});
