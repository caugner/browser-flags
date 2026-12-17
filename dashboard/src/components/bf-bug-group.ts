import { css, html, LitElement, nothing } from "lit";
import { repeat } from "lit/directives/repeat.js";
import type { Meta, SourceSpec } from "../data/contract.ts";
import type { BugGroup } from "../lib/changes.ts";
import { formatDate, plural } from "../lib/format.ts";
import { browserDisplay } from "../lib/browsers.ts";
import { bugUrl } from "../lib/links.ts";
import { changeKind, emptyCounts, KINDS } from "../lib/kinds.ts";
import { disclosureStyles, sharedStyles } from "../styles/shared.ts";
import "./bf-commit-card.ts";

/** `Bug 123 - Foo`, `Bug 123: Foo` -> `Foo`, since the summary already names the bug. */
const stripBug = (subject: string, bug: number | null) =>
  bug === null ? subject : subject.replace(new RegExp(`^Bug ${bug}\\s*[-:,]?\\s*`, "i"), "");

/** The commits of one bug within a week, collapsed to a one-line summary by default. */
export class BfBugGroup extends LitElement {
  static override properties = {
    group: { attribute: false },
    urls: { attribute: false },
    browser: {},
    sources: { attribute: false },
    open: { state: true },
  };
  declare group: BugGroup | undefined;
  declare urls: Meta["urls"] | undefined;
  declare browser: string;
  declare sources: ReadonlyMap<string, SourceSpec>;
  declare open: boolean;

  constructor() {
    super();
    this.browser = "";
    this.sources = new Map();
    this.open = false;
  }

  static override styles = [
    sharedStyles,
    disclosureStyles,
    css`
      summary {
        flex-wrap: nowrap;
      }
      h3 {
        font-size: 0.95rem;
        white-space: nowrap;
      }
      .subject {
        flex: 1 1 auto;
        min-width: 0;
        overflow: hidden;
        text-overflow: ellipsis;
        white-space: nowrap;
        font-size: 0.9rem;
      }
      .counts {
        display: inline-flex;
        gap: 0.25rem;
        flex: none;
      }
      .info {
        color: var(--muted);
        font-size: 0.8rem;
        white-space: nowrap;
      }
      ol {
        margin: 0;
        padding: 0 0.5rem 0.5rem;
        list-style: none;
        display: grid;
        gap: 0.35rem;
      }
      @media (max-width: 700px) {
        summary {
          flex-wrap: wrap;
        }
        .subject {
          flex-basis: 100%;
          white-space: normal;
        }
      }
    `,
  ];

  private onToggle = (e: Event) => {
    this.open = (e.currentTarget as HTMLDetailsElement).open;
  };

  override render() {
    const g = this.group;
    if (!g) return nothing;
    const counts = emptyCounts();
    const flags = new Set<string>();
    for (const c of g.commits) {
      for (const e of c.events) {
        counts[changeKind(e)]++;
        flags.add(e.flag);
      }
    }
    const first = g.commits[0]!.commit;
    const last = g.commits[g.commits.length - 1]!.commit;
    const u = this.urls;
    return html`<details ?open=${this.open} @toggle=${this.onToggle}>
      <summary>
        <h3>
          ${
            g.bug === null
              ? html`<span class="mono">${first.sha.slice(0, 12)}</span>`
              : u
                ? html`<a href=${bugUrl(u, g.bug)}>${browserDisplay(this.browser).bug(g.bug)}</a>`
                : html`${browserDisplay(this.browser).bug(g.bug)}`
          }
        </h3>
        <span class="subject" title=${first.subject}>${stripBug(first.subject, g.bug)}</span>
        <span class="counts">
          ${KINDS.filter((a) => counts[a] > 0).map(
            (a) => html`<span class="badge ${a}">${counts[a].toLocaleString("en-US")} ${a}</span>`,
          )}
        </span>
        <span class="info">
          ${g.commits.length > 1 ? html`${plural(g.commits.length, "commit")} · ` : nothing}
          ${plural(flags.size, "flag")} ·
          <time datetime=${last.date}>${formatDate(last.date)}</time>
        </span>
      </summary>
      ${
        this.open
          ? html`<ol>
              ${repeat(
                g.commits,
                (c) => c.commit.sha,
                (c) =>
                  html`<li>
                    <bf-commit-card
                      .commit=${c.commit}
                      .events=${c.events}
                      .totalEvents=${c.commit.events}
                      .urls=${this.urls}
                      .browser=${this.browser}
                      .sources=${this.sources}
                    ></bf-commit-card>
                  </li>`,
              )}
            </ol>`
          : nothing
      }
    </details>`;
  }
}
customElements.define("bf-bug-group", BfBugGroup);
