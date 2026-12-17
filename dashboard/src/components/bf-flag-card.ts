import { css, html, LitElement, nothing } from "lit";
import { repeat } from "lit/directives/repeat.js";
import type { Meta, SourceSpec } from "../data/contract.ts";
import type { FlagGroup } from "../lib/changes.ts";
import { browserDisplay } from "../lib/browsers.ts";
import { formatDate } from "../lib/format.ts";
import { changeKind } from "../lib/kinds.ts";
import { flagHref } from "../lib/router.ts";
import { disclosureStyles, sharedStyles } from "../styles/shared.ts";
import { renderCommitMeta } from "./bf-commit-card.ts";
import "./bf-copy-button.ts";
import "./bf-event-row.ts";

/** One flag with the commits that touched it, oldest first; collapsed to a one-line summary by default. */
export class BfFlagCard extends LitElement {
  static override properties = {
    group: { attribute: false },
    urls: { attribute: false },
    browser: {},
    sources: { attribute: false },
    open: { state: true },
  };
  declare group: FlagGroup | undefined;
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
      h3 {
        font-family: var(--font-mono);
        font-size: 0.95rem;
        overflow-wrap: anywhere;
      }
      .actions {
        display: inline-flex;
        flex-wrap: wrap;
        gap: 0.25rem;
      }
      .info {
        color: var(--muted);
        font-size: 0.8rem;
      }
      details > ol {
        padding: 0 0.75rem 0.4rem;
      }
      ol {
        margin: 0.2rem 0 0;
        padding: 0;
        list-style: none;
      }
      li + li {
        border-top: 1px solid var(--border);
      }
      .subject {
        margin: 0;
        font-size: 0.9rem;
        overflow-wrap: anywhere;
      }
      .meta {
        display: flex;
        flex-wrap: wrap;
        gap: 0.1rem 0.75rem;
        align-items: center;
        color: var(--muted);
        font-size: 0.8rem;
      }
    `,
  ];

  private onToggle = (e: Event) => {
    this.open = (e.currentTarget as HTMLDetailsElement).open;
  };

  override render() {
    const g = this.group;
    if (!g) return nothing;
    const sources = [...new Set(g.changes.map((c) => c.event.source))].map(
      (id) => this.sources.get(id)?.label ?? id,
    );
    const bugs = [...new Set(g.changes.flatMap((c) => c.commit.bugs))];
    const last = g.changes[g.changes.length - 1]!.commit;
    return html`<details ?open=${this.open} @toggle=${this.onToggle}>
      <summary>
        <h3>
          <a href=${flagHref(this.browser, g.flag)}>${g.flag}</a
          ><bf-copy-button .text=${g.flag} label="Copy flag name"></bf-copy-button>
        </h3>
        <span class="actions">
          ${g.changes.map(
            (c) =>
              html`<span class="badge ${c.commit.backout ? "backout" : changeKind(c.event)}"
                >${changeKind(c.event)}</span
              >`,
          )}
        </span>
        <span class="info">
          in ${sources.join(", ")}
          ${bugs.length ? html` · ${bugs.map((b) => browserDisplay(this.browser).bug(b)).join(", ")}` : nothing}
          ·
          <time datetime=${last.date}>${formatDate(last.date)}</time>
        </span>
      </summary>
      ${
        this.open
          ? html`<ol>
              ${repeat(
                g.changes,
                (c) => `${c.commit.sha}\u0000${c.event.source}\u0000${c.event.action}`,
                ({ commit, event }) =>
                  html`<li>
                    <bf-event-row
                      .event=${{ ...event, flag: undefined }}
                      .browser=${this.browser}
                      .sources=${this.sources}
                    >
                      <p class="subject">${commit.subject}</p>
                      <div class="meta">${renderCommitMeta(commit, this.urls, this.browser)}</div>
                    </bf-event-row>
                  </li>`,
              )}
            </ol>`
          : nothing
      }
    </details>`;
  }
}
customElements.define("bf-flag-card", BfFlagCard);
