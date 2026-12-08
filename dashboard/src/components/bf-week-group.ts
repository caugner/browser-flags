import { css, html, LitElement } from "lit";
import { repeat } from "lit/directives/repeat.js";
import type { Meta, SourceSpec } from "../data/contract.ts";
import type { WeekGroup } from "../lib/changes.ts";
import { plural } from "../lib/format.ts";
import { formatWeekRange } from "../lib/isoweek.ts";
import { ACTIONS } from "../lib/router.ts";
import { sharedStyles } from "../styles/shared.ts";
import type { ChangeGrouping } from "../lib/router.ts";
import "./bf-bug-group.ts";
import "./bf-flag-list.ts";
import "./bf-prefix-group.ts";

/** One ISO week: heading with date range and counts by action, then its flags grouped by name prefix, or its commits grouped by bug. */
export class BfWeekGroup extends LitElement {
  static override properties = {
    group: { attribute: false },
    urls: { attribute: false },
    browser: {},
    sources: { attribute: false },
    mode: {},
  };
  declare group: WeekGroup | undefined;
  declare urls: Meta["urls"] | undefined;
  declare browser: string;
  declare sources: ReadonlyMap<string, SourceSpec>;
  declare mode: ChangeGrouping;

  constructor() {
    super();
    this.browser = "";
    this.sources = new Map();
    this.mode = "flag";
  }

  static override styles = [
    sharedStyles,
    css`
      section {
        margin-top: 1.5rem;
      }
      header {
        display: flex;
        flex-wrap: wrap;
        gap: 0.25rem 0.75rem;
        align-items: baseline;
        position: sticky;
        top: 0;
        z-index: 1;
        background: var(--bg);
        padding: 0.4rem 0;
        border-bottom: 1px solid var(--border);
      }
      h2 {
        font-size: 1.05rem;
      }
      h2 small {
        font-weight: 400;
        color: var(--muted);
        font-size: 0.9rem;
      }
      .counts {
        display: flex;
        flex-wrap: wrap;
        gap: 0.35rem;
      }
      ul {
        margin: 0.6rem 0 0;
        padding: 0;
        list-style: none;
        display: grid;
        grid-template-columns: minmax(0, 1fr);
        gap: 0.35rem;
      }
      bf-flag-list {
        margin-top: 0.6rem;
      }
    `,
  ];

  override render() {
    const g = this.group;
    if (!g) return html``;
    return html`<section aria-labelledby="h">
      <header>
        <h2 id="h">${g.week} <small>(${formatWeekRange(g.week)})</small></h2>
        <span class="counts">
          ${ACTIONS.filter((a) => g.counts[a] > 0).map(
            (a) =>
              html`<span class="badge ${a}">${g.counts[a].toLocaleString("en-US")} ${a}</span>`,
          )}
        </span>
        <span class="muted"
          >${plural(g.flags.length, "flag")}, ${plural(g.commits.length, "commit")}</span
        >
      </header>
      ${
        !g.flags.length
          ? html`<p class="muted">No matching changes in this week.</p>`
          : this.mode === "bug"
            ? html`<ul>
                ${repeat(
                  g.bugs,
                  (b) => b.bug ?? b.commits[0]!.commit.sha,
                  (b) =>
                    html`<li>
                      <bf-bug-group
                        .group=${b}
                        .urls=${this.urls}
                        .browser=${this.browser}
                        .sources=${this.sources}
                      ></bf-bug-group>
                    </li>`,
                )}
              </ul>`
            : g.groups.length === 1 && g.groups[0]!.prefix === null
              ? html`<bf-flag-list
                  .flags=${g.groups[0]!.flags}
                  .urls=${this.urls}
                  .browser=${this.browser}
                  .sources=${this.sources}
                ></bf-flag-list>`
              : html`<ul>
                  ${repeat(
                    g.groups,
                    (p) => p.prefix ?? "",
                    (p) =>
                      html`<li>
                        <bf-prefix-group
                          .group=${p}
                          .urls=${this.urls}
                          .browser=${this.browser}
                          .sources=${this.sources}
                        ></bf-prefix-group>
                      </li>`,
                  )}
                </ul>`
      }
    </section>`;
  }
}
customElements.define("bf-week-group", BfWeekGroup);
