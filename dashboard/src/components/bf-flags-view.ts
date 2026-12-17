import { css, html, LitElement, nothing } from "lit";
import { repeat } from "lit/directives/repeat.js";
import { api } from "../data/api.ts";
import type { SourceSpec } from "../data/contract.ts";
import type { BrowserIndex, CompactRef, FlagRow } from "../data/prepared.ts";
import { browserDisplay } from "../lib/browsers.ts";
import { formatDate } from "../lib/format.ts";
import { flagHref, navigate } from "../lib/router.ts";
import type { FlagsParams, FlagSort, FlagStatusFilter } from "../lib/router.ts";
import { buildIndex, search } from "../lib/search.ts";
import type { SearchIndex } from "../lib/search.ts";
import { sharedStyles } from "../styles/shared.ts";
import type { FilterPatch } from "./bf-filter-bar.ts";
import "./bf-copy-button.ts";
import "./bf-doc-button.ts";
import "./bf-filter-bar.ts";

const PAGE = 200;

const ref = (browser: string, label: string, r: CompactRef | null) =>
  r
    ? html`<span class="ref"
        >${label}
        <time datetime=${r[0]}>${formatDate(r[0])}</time
        >${r[1] ? ` (${browserDisplay(browser).listVersion(r[1])})` : ""}</span
      >`
    : nothing;

/** Searchable list of all flags of a browser. */
export class BfFlagsView extends LitElement {
  static override properties = {
    browser: { attribute: false },
    params: { attribute: false },
    rows: { state: true },
    error: { state: true },
    limit: { state: true },
  };
  declare browser: BrowserIndex | undefined;
  declare params: FlagsParams;
  declare rows: FlagRow[] | undefined;
  declare error: string;
  declare limit: number;
  private index: SearchIndex | undefined;
  private loadedFor = "";
  private resultKey: unknown[] = [];
  private results: FlagRow[] = [];

  constructor() {
    super();
    this.error = "";
    this.limit = PAGE;
  }

  static override styles = [
    sharedStyles,
    css`
      h1 {
        margin-bottom: 0.75rem;
      }
      .field {
        display: flex;
        flex-direction: column;
        gap: 0.2rem;
      }
      .field label {
        font-size: 0.8rem;
        font-weight: 600;
        color: var(--muted);
      }
      .summary {
        margin: 0.75rem 0;
        color: var(--muted);
      }
      ul {
        margin: 0;
        padding: 0;
        list-style: none;
        border: 1px solid var(--border);
        border-radius: var(--radius);
      }
      li {
        padding: 0.5rem 0.75rem;
        display: grid;
        grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr);
        gap: 0.1rem 1rem;
        align-items: baseline;
      }
      li + li {
        border-top: 1px solid var(--border);
      }
      .name {
        font-family: var(--font-mono);
        font-size: 0.9rem;
        font-weight: 600;
        overflow-wrap: anywhere;
      }
      .name .badge {
        margin-left: 0.4rem;
        font-family: var(--font-sans);
        vertical-align: 1px;
      }
      .display {
        font-family: var(--font-mono);
        font-size: 0.85rem;
        overflow-wrap: anywhere;
      }
      .doc {
        grid-column: 1 / -1;
        color: var(--muted);
        font-style: italic;
        font-size: 0.85rem;
        white-space: nowrap;
        overflow: hidden;
        text-overflow: ellipsis;
      }
      .meta {
        grid-column: 1 / -1;
        display: flex;
        flex-wrap: wrap;
        gap: 0.2rem 0.9rem;
        color: var(--muted);
        font-size: 0.82rem;
      }
      .srcs {
        display: inline-flex;
        gap: 0.25rem;
        flex-wrap: wrap;
      }
      .more {
        margin: 1rem 0;
      }
      @media (max-width: 600px) {
        li {
          grid-template-columns: minmax(0, 1fr);
        }
      }
    `,
  ];

  focusHeading() {
    const h1 = this.renderRoot.querySelector("h1");
    h1?.setAttribute("tabindex", "-1");
    h1?.focus();
  }

  override willUpdate(changed: Map<string, unknown>) {
    const id = this.browser?.id ?? "";
    if (id && id !== this.loadedFor) {
      this.loadedFor = id;
      void this.load(id);
    }
    if (changed.has("params")) this.limit = PAGE;
  }

  private async load(id: string) {
    this.rows = undefined;
    this.index = undefined;
    this.error = "";
    try {
      const rows = await api.getFlags(id);
      if (id !== this.loadedFor) return;
      this.index = buildIndex(rows.map((r) => r.name));
      this.rows = rows;
    } catch (e) {
      if (id === this.loadedFor) this.error = e instanceof Error ? e.message : String(e);
    }
  }

  private retry() {
    void this.load(this.loadedFor);
  }

  private filtered(): FlagRow[] {
    const rows = this.rows!;
    const p = this.params;
    const key = [rows, p.q, p.status, p.source, p.tier, p.type, p.sort];
    if (key.every((v, i) => v === this.resultKey[i])) return this.results;
    const tierOf = new Map((this.browser?.sources ?? []).map((s) => [s.id, s.tier]));
    const matches = search(this.index!, p.q).filter(({ index }) => {
      const r = rows[index]!;
      if (p.status !== "all" && r.status !== p.status) return false;
      if (p.source.length && !r.sources.some((s) => p.source.includes(s))) return false;
      if (p.tier.length && !r.sources.some((s) => p.tier.includes(tierOf.get(s)!))) return false;
      if (p.type.length && !r.types.some((t) => p.type.includes(t))) return false;
      return true;
    });
    if (p.sort === "last") {
      // Newest change first, flags without a recorded change last; relevance still leads.
      matches.sort(
        (a, b) =>
          a.rank - b.rank ||
          (rows[b.index]!.last?.[0] ?? "").localeCompare(rows[a.index]!.last?.[0] ?? "") ||
          a.index - b.index,
      );
    }
    this.resultKey = key;
    this.results = matches.map((m) => rows[m.index]!);
    return this.results;
  }

  private setParams(patch: Partial<FlagsParams>) {
    if (!this.browser) return;
    navigate(
      { name: "flags", browser: this.browser.id, params: { ...this.params, ...patch } },
      true,
    );
  }

  private showMore() {
    const first = this.limit;
    this.limit += PAGE;
    void this.updateComplete.then(() => {
      // Keep keyboard focus in the list when the button disappears.
      if (this.limit >= this.results.length) {
        this.renderRoot.querySelectorAll<HTMLAnchorElement>("li .name a")[first]?.focus();
      }
    });
  }

  private renderRow(r: FlagRow, sources: ReadonlyMap<string, SourceSpec>) {
    return html`<li>
      <span class="name"
        ><a href=${flagHref(this.browser!.id, r.name)}>${r.name}</a
        ><bf-copy-button .text=${r.name} label="Copy flag name"></bf-copy-button
        ><bf-doc-button .flag=${r.name} .text=${r.doc}></bf-doc-button>
        <span class="badge ${r.status === "removed" ? "removed" : "added"}">${r.status}</span></span
      >
      <span class="display">${r.display}</span>
      ${r.doc ? html`<span class="doc">${r.doc.replace(/\s+/g, " ")}</span>` : nothing}
      <span class="meta">
        <span class="srcs">
          ${r.sources.map((s) => html`<span class="badge plain" title=${s}>${sources.get(s)?.label ?? s}</span>`)}
        </span>
        ${ref(this.browser!.id, "first", r.first)} ${ref(this.browser!.id, "last change", r.last)}
        ${ref(this.browser!.id, "removed", r.removed)}
      </span>
    </li>`;
  }

  override render() {
    const b = this.browser;
    if (!b) return nothing;
    const p = this.params;
    const sources = new Map(b.sources.map((s) => [s.id, s]));
    let body;
    let summary = "Loading flags...";
    if (this.error) {
      summary = "";
      body = html`<div class="state error" role="alert">
        ${this.error} <button @click=${this.retry}>Retry</button>
      </div>`;
    } else if (!this.rows) {
      body = html`<div class="state" aria-busy="true">Loading flags...</div>`;
    } else {
      const results = this.filtered();
      const shown = results.slice(0, this.limit);
      summary = `${results.length.toLocaleString("en-US")} of ${this.rows.length.toLocaleString("en-US")} flags${
        results.length > shown.length
          ? `, showing the first ${shown.length.toLocaleString("en-US")}`
          : ""
      }.`;
      body = results.length
        ? html`<ul>
              ${repeat(
                shown,
                (r) => r.name,
                (r) => this.renderRow(r, sources),
              )}
            </ul>
            ${
              results.length > shown.length
                ? html`<div class="more">
                    <button @click=${this.showMore}>
                      Show ${Math.min(PAGE, results.length - shown.length).toLocaleString("en-US")}
                      more
                    </button>
                  </div>`
                : nothing
            }`
        : html`<div class="state">No flags match these filters.</div>`;
    }
    return html`<h1>All flags</h1>
      <bf-filter-bar
        .q=${p.q}
        .sources=${b.sources}
        .selectedSources=${p.source}
        .selectedTiers=${p.tier}
        .selectedTypes=${p.type}
        @bf-filter=${(e: CustomEvent<FilterPatch>) => this.setParams(e.detail)}
      >
        <div class="field">
          <label for="status">Status</label>
          <select
            id="status"
            .value=${p.status}
            @change=${(e: Event) => this.setParams({ status: (e.target as HTMLSelectElement).value as FlagStatusFilter })}
          >
            <option value="active">Active</option>
            <option value="removed">Removed</option>
            <option value="all">All</option>
          </select>
        </div>
        <div class="field">
          <label for="sort">Sort by</label>
          <select
            id="sort"
            .value=${p.sort}
            @change=${(e: Event) => this.setParams({ sort: (e.target as HTMLSelectElement).value as FlagSort })}
          >
            <option value="name">Name</option>
            <option value="last">Last change</option>
          </select>
        </div>
      </bf-filter-bar>
      <p class="summary" aria-live="polite">${summary}</p>
      ${body}`;
  }
}
customElements.define("bf-flags-view", BfFlagsView);
