import { css, html, LitElement, nothing } from "lit";
import { repeat } from "lit/directives/repeat.js";
import type { Commit, Meta, SourceSpec } from "../data/contract.ts";
import type { RowEvent } from "./bf-event-row.ts";
import { formatDateTime, plural } from "../lib/format.ts";
import { browserDisplay } from "../lib/browsers.ts";
import { bugUrl, commitUrl, revisionUrl } from "../lib/links.ts";
import { sharedStyles } from "../styles/shared.ts";
import "./bf-event-row.ts";

/** Short SHA, bugs, revision, version, date and backout badge, as inline siblings. */
export function renderCommitMeta(c: Commit, u: Meta["urls"] | undefined, browser = "") {
  const d = browserDisplay(browser);
  return html`${
      u
        ? html`<a class="mono" href=${commitUrl(u, c.sha)}>${c.sha.slice(0, 12)}</a>`
        : html`<span class="mono">${c.sha.slice(0, 12)}</span>`
    }
    ${
      u
        ? c.bugs.map((b) => html`<a href=${bugUrl(u, b)}>${d.bug(b)}</a>`)
        : c.bugs.map((b) => html`<span>${d.bug(b)}</span>`)
    }
    ${u && c.revision ? html`<a href=${revisionUrl(u, c.revision)}>${d.revision(c.revision)}</a>` : nothing}
    ${c.version ? html`<span>${d.version(c.version)}</span>` : nothing}
    <time datetime=${c.date}>${formatDateTime(c.date)}</time>
    ${c.backout ? html`<span class="badge backout">backout</span>` : nothing}`;
}

export const COLLAPSE_AT = 25;
const PAGE = 100;

/** A commit with its events; commits with more than 25 events stay collapsed until asked. */
export class BfCommitCard extends LitElement {
  static override properties = {
    commit: { attribute: false },
    events: { attribute: false },
    totalEvents: { type: Number },
    urls: { attribute: false },
    browser: {},
    sources: { attribute: false },
    collapsible: { type: Boolean },
    expanded: { state: true },
    limit: { state: true },
  };
  declare commit: Commit | undefined;
  declare events: readonly RowEvent[];
  declare totalEvents: number | undefined;
  declare urls: Meta["urls"] | undefined;
  declare browser: string;
  declare sources: ReadonlyMap<string, SourceSpec>;
  declare collapsible: boolean;
  declare expanded: boolean;
  declare limit: number;

  constructor() {
    super();
    this.events = [];
    this.browser = "";
    this.sources = new Map();
    this.collapsible = true;
    this.expanded = false;
    this.limit = PAGE;
  }

  static override styles = [
    sharedStyles,
    css`
      article {
        border: 1px solid var(--border);
        border-radius: var(--radius);
        background: var(--bg);
        padding: 0.5rem 0.75rem;
      }
      .subject {
        font-weight: 600;
        margin: 0;
        font-size: 0.95rem;
        overflow-wrap: anywhere;
      }
      .meta {
        display: flex;
        flex-wrap: wrap;
        gap: 0.1rem 0.75rem;
        align-items: center;
        color: var(--muted);
        font-size: 0.85rem;
        margin-top: 0.15rem;
      }
      ul {
        margin: 0.35rem 0 0;
        padding: 0;
        list-style: none;
      }
      li + li {
        border-top: 1px solid var(--border);
      }
      .toggle {
        margin-top: 0.5rem;
      }
    `,
  ];

  private renderMeta(c: Commit) {
    return html`<div class="meta">${renderCommitMeta(c, this.urls, this.browser)}</div>`;
  }

  private renderEvents() {
    const evs = this.events;
    const collapsed = this.collapsible && evs.length > COLLAPSE_AT && !this.expanded;
    if (collapsed) {
      return html`<button
        class="toggle"
        aria-expanded="false"
        @click=${() => (this.expanded = true)}
      >
        Show all ${evs.length.toLocaleString("en-US")}
      </button>`;
    }
    const shown = evs.slice(0, this.limit);
    return html`<ul>
        ${repeat(
          shown,
          (e) => `${e.source}\u0000${e.flag ?? ""}\u0000${e.action}`,
          (e) =>
            html`<li>
              <bf-event-row
                .event=${e}
                .browser=${this.browser}
                .sources=${this.sources}
              ></bf-event-row>
            </li>`,
        )}
      </ul>
      ${
        shown.length < evs.length
          ? html`<button class="toggle" @click=${() => (this.limit += PAGE)}>
              Show ${Math.min(PAGE, evs.length - shown.length).toLocaleString("en-US")} more
              (${(evs.length - shown.length).toLocaleString("en-US")} remaining)
            </button>`
          : nothing
      }
      ${
        this.collapsible && evs.length > COLLAPSE_AT
          ? html`<button
              class="toggle"
              aria-expanded="true"
              @click=${() => {
                this.expanded = false;
                this.limit = PAGE;
              }}
            >
              Collapse
            </button>`
          : nothing
      }`;
  }

  override render() {
    const c = this.commit;
    if (!c) return nothing;
    const n = this.events.length;
    const filtered = this.totalEvents !== undefined && this.totalEvents !== n;
    return html`<article>
      <p class="subject">${c.subject}</p>
      ${this.renderMeta(c)}
      <p class="muted" style="margin:0.15rem 0 0;font-size:0.8rem">
        ${plural(n, "event")}${filtered ? ` shown (of ${this.totalEvents!.toLocaleString("en-US")})` : ""}
      </p>
      ${this.renderEvents()}
    </article>`;
  }
}
customElements.define("bf-commit-card", BfCommitCard);
