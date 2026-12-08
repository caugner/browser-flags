import { css, html, LitElement, nothing } from "lit";
import type { Action, Meta, SourceSpec } from "../data/contract.ts";
import type { PrefixGroup } from "../lib/changes.ts";
import { formatDate, plural } from "../lib/format.ts";
import { ACTIONS } from "../lib/router.ts";
import { disclosureStyles, sharedStyles } from "../styles/shared.ts";
import "./bf-flag-list.ts";

/** Flags sharing a name prefix (or the rest, as "Other"), collapsed by default. */
export class BfPrefixGroup extends LitElement {
  static override properties = {
    group: { attribute: false },
    urls: { attribute: false },
    browser: {},
    sources: { attribute: false },
    open: { state: true },
  };
  declare group: PrefixGroup | undefined;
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
      details {
        background: var(--surface);
      }
      h3 {
        font-size: 0.95rem;
        overflow-wrap: anywhere;
      }
      h3.prefix {
        font-family: var(--font-mono);
      }
      .counts {
        display: inline-flex;
        flex-wrap: wrap;
        gap: 0.25rem;
      }
      .info {
        color: var(--muted);
        font-size: 0.8rem;
      }
      bf-flag-list {
        padding: 0 0.5rem 0.5rem;
      }
    `,
  ];

  private onToggle = (e: Event) => {
    this.open = (e.currentTarget as HTMLDetailsElement).open;
  };

  override render() {
    const g = this.group;
    if (!g) return nothing;
    const counts = Object.fromEntries(ACTIONS.map((a) => [a, 0])) as Record<Action, number>;
    let last = "";
    for (const f of g.flags) {
      for (const c of f.changes) {
        counts[c.event.action]++;
        if (c.commit.date > last) last = c.commit.date;
      }
    }
    return html`<details ?open=${this.open} @toggle=${this.onToggle}>
      <summary>
        ${g.prefix === null ? html`<h3>Other</h3>` : html`<h3 class="prefix">${g.prefix}.*</h3>`}
        <span class="counts">
          ${ACTIONS.filter((a) => counts[a] > 0).map(
            (a) => html`<span class="badge ${a}">${counts[a].toLocaleString("en-US")} ${a}</span>`,
          )}
        </span>
        <span class="info">
          ${plural(g.flags.length, "flag")} ·
          <time datetime=${last}>${formatDate(last)}</time>
        </span>
      </summary>
      ${
        this.open
          ? html`<bf-flag-list
              .flags=${g.flags}
              .urls=${this.urls}
              .browser=${this.browser}
              .sources=${this.sources}
            ></bf-flag-list>`
          : nothing
      }
    </details>`;
  }
}
customElements.define("bf-prefix-group", BfPrefixGroup);
