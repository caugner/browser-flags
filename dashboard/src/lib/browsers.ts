/** How a browser's versions, revisions and bugs read in the UI. Unknown ids use Firefox's. */
export interface BrowserDisplay {
  /** Commit metadata: `v123` or `M123`. */
  version: (v: string) => string;
  /** Flag page, first seen / last change: `version 123` or `M123`. */
  refVersion: (v: string) => string;
  /** Flag list refs: `123` or `M123`. */
  listVersion: (v: string) => string;
  /** Footer: `version 148.0a1` or `trunk M162`. */
  trunk: (v: string) => string;
  revision: (r: string) => string;
  bugName: string;
  bug: (n: number | string) => string;
  /** Whether `flag-metadata` expiry milestones are compared with the trunk milestone. */
  expiry: boolean;
}

const firefox: BrowserDisplay = {
  version: (v) => `v${v}`,
  refVersion: (v) => `version ${v}`,
  listVersion: (v) => v,
  trunk: (v) => `version ${v}`,
  revision: (r) => r,
  bugName: "Bug",
  bug: (n) => `Bug ${n}`,
  expiry: false,
};

const chromium: BrowserDisplay = {
  version: (v) => `M${v}`,
  refVersion: (v) => `M${v}`,
  listVersion: (v) => `M${v}`,
  trunk: (v) => `trunk M${v}`,
  revision: (r) => `CL ${r}`,
  bugName: "crbug",
  bug: (n) => `crbug ${n}`,
  expiry: true,
};

const DISPLAYS: Record<string, BrowserDisplay> = { firefox, chromium };

export const browserDisplay = (id: string): BrowserDisplay =>
  Object.hasOwn(DISPLAYS, id) ? DISPLAYS[id]! : firefox;
