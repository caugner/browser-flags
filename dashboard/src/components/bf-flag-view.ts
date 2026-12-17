import { css, html, LitElement, nothing } from "lit";
import { repeat } from "lit/directives/repeat.js";
import { api } from "../data/api.ts";
import type { Commit, SourceSpec, Variant } from "../data/contract.ts";
import type { BrowserIndex, FlagRow, HistoryEntry, HistoryEvent } from "../data/prepared.ts";
import { browserDisplay } from "../lib/browsers.ts";
import { expiredSince } from "../lib/expiry.ts";
import { formatDate, plural } from "../lib/format.ts";
import { commitUrl, fileUrl, lineUrl } from "../lib/links.ts";
import { formatRoute } from "../lib/router.ts";
import { defaultFlagsParams } from "../lib/router.ts";
import { variantAttrs, whenLabel } from "../lib/values.ts";
import { sharedStyles } from "../styles/shared.ts";
import { renderValue } from "./bf-variants.ts";
import "./bf-commit-card.ts";
import "./bf-copy-button.ts";

const defaultsNote = (browser: string) => {
  const note = browserDisplay(browser).defaultsNote;
  return note ? html`<p class="muted">${note}</p>` : nothing;
};

interface Group {
  commit: Commit;
  events: HistoryEvent[];
}

/** Events of one commit are adjacent (a flag can change in several sources at once). */
function groupByCommit(events: readonly HistoryEvent[]): Group[] {
  const groups: Group[] = [];
  for (const ev of events) {
    const last = groups[groups.length - 1];
    if (last && last.commit.sha === ev.commit.sha) last.events.push(ev);
    else groups.push({ commit: ev.commit, events: [ev] });
  }
  return groups;
}

/** Current definitions and event timeline of one flag. */
export class BfFlagView extends LitElement {
  static override properties = {
    browser: { attribute: false },
    flag: {},
    row: { state: true },
    entry: { state: true },
    loading: { state: true },
    error: { state: true },
  };
  declare browser: BrowserIndex | undefined;
  declare flag: string;
  declare row: FlagRow | undefined;
  declare entry: HistoryEntry | undefined;
  declare loading: boolean;
  declare error: string;
  private loadedKey = "";

  constructor() {
    super();
    this.flag = "";
    this.loading = true;
    this.error = "";
  }

  static override styles = [
    sharedStyles,
    css`
      .back {
        display: inline-block;
        margin-bottom: 0.5rem;
        font-size: 0.9rem;
      }
      h1 {
        font-family: var(--font-mono);
        font-size: 1.3rem;
        overflow-wrap: anywhere;
      }
      h1 .badge {
        font-family: var(--font-sans);
        vertical-align: 2px;
        margin-left: 0.4rem;
      }
      h2 {
        font-size: 1.1rem;
        margin: 1.5rem 0 0.5rem;
      }
      dl {
        display: grid;
        grid-template-columns: max-content minmax(0, 1fr);
        gap: 0.2rem 1rem;
        margin: 0.75rem 0 0;
      }
      dt {
        color: var(--muted);
      }
      dd {
        margin: 0;
      }
      .doc {
        margin: 0 0 0.75rem;
        white-space: pre-wrap;
        overflow-wrap: anywhere;
        max-width: 80ch;
      }
      .doc-source {
        margin: 0.5rem 0 0.15rem;
        font-size: 0.85rem;
        color: var(--muted);
      }
      .table-wrap {
        overflow-x: auto;
        margin-bottom: 1rem;
      }
      table {
        border-collapse: collapse;
        width: 100%;
        font-size: 0.9rem;
      }
      caption {
        text-align: left;
        font-weight: 600;
        padding: 0.25rem 0;
      }
      th,
      td {
        text-align: left;
        vertical-align: top;
        padding: 0.35rem 0.6rem;
        border: 1px solid var(--border);
      }
      thead th {
        background: var(--surface);
        font-size: 0.8rem;
        color: var(--muted);
      }
      td.cond {
        font-family: var(--font-mono);
        font-size: 0.85rem;
        overflow-wrap: anywhere;
      }
      td.type {
        white-space: nowrap;
      }
      td.cond {
        min-width: 8rem;
      }
      ol {
        list-style: none;
        margin: 0;
        padding: 0;
        display: grid;
        gap: 0.6rem;
      }
    `,
  ];

  focusHeading() {
    const h1 = this.renderRoot.querySelector("h1");
    h1?.setAttribute("tabindex", "-1");
    h1?.focus();
  }

  override willUpdate() {
    const key = `${this.browser?.id}/${this.flag}`;
    if (key === this.loadedKey || !this.browser) return;
    this.loadedKey = key;
    void this.load(this.browser.id, this.flag, key);
  }

  private async load(browser: string, name: string, key: string) {
    this.loading = true;
    this.error = "";
    this.row = undefined;
    this.entry = undefined;
    try {
      const rows = await api.getFlags(browser);
      const row = binarySearchByName(rows, name);
      if (key !== this.loadedKey) return;
      if (!row) {
        this.loading = false;
        return;
      }
      const history = await api.getHistory(browser, row.bucket);
      if (key !== this.loadedKey) return;
      this.row = row;
      this.entry = history[name];
      if (!this.entry) this.error = `The history of ${name} is missing from bucket ${row.bucket}.`;
    } catch (e) {
      if (key === this.loadedKey) this.error = e instanceof Error ? e.message : String(e);
    }
    if (key === this.loadedKey) this.loading = false;
  }

  private retry() {
    this.loadedKey = "";
    this.requestUpdate();
  }

  private lastSha(source: string): string | undefined {
    const evs = this.entry?.events ?? [];
    for (let i = evs.length - 1; i >= 0; i--) {
      const e = evs[i]!;
      if (e.source === source && e.action !== "removed") return e.commit.sha;
    }
    return undefined;
  }

  /** The comment above the pref in the source, per source that has one. */
  private renderDoc(row: FlagRow, entry: HistoryEntry, sources: ReadonlyMap<string, SourceSpec>) {
    const doc = entry.doc ?? {};
    const ids = row.sources.filter((id) => doc[id]);
    if (!ids.length) return nothing;
    const labelled = ids.length > 1;
    return html`<h2>Description</h2>
      ${ids.map(
        (id) =>
          html`${labelled ? html`<p class="doc-source">${sources.get(id)?.label ?? id}</p>` : nothing}
            <p class="doc">${doc[id]}</p>`,
      )}`;
  }

  private renderDefs(row: FlagRow, entry: HistoryEntry, sources: ReadonlyMap<string, SourceSpec>) {
    const b = this.browser!;
    const ids = row.sources.length ? row.sources : Object.keys(entry.defs);
    return html`${ids.map((id) => {
      const spec = sources.get(id);
      const variants: Variant[] = entry.defs[id] ?? [];
      // Active flags link to the file at the data's last commit; removed ones to their last definition.
      const sha = row.status === "active" ? b.meta.last_commit : this.lastSha(id);
      const path = spec?.paths[0];
      const lines = row.status === "active" && sha && path ? entry.lines?.[id] : undefined;
      return html`<div class="table-wrap">
        <table>
          <caption>
            ${spec?.label ?? id}
            ${
              sha && path
                ? html`<a
                    class="muted"
                    href=${
                      lines?.length
                        ? lineUrl(b.meta.urls, sha, path, Math.min(...lines))
                        : fileUrl(b.meta.urls, sha, path)
                    }
                    >(view file)</a
                  >`
                : nothing
            }
            ${
              spec?.format === "lookandfeel-cpp"
                ? html`<span class="muted">(override prefs, no default value)</span>`
                : nothing
            }
          </caption>
          <thead>
            <tr>
              <th scope="col">Condition</th>
              <th scope="col">Value</th>
              <th scope="col">Type</th>
              <th scope="col">Attributes</th>
              ${lines ? html`<th scope="col">Line</th>` : nothing}
            </tr>
          </thead>
          <tbody>
            ${variants.map(
              (v, i) =>
                html`<tr>
                  <td class="cond">
                    ${
                      v.when
                        ? whenLabel(v.when) === v.when
                          ? v.when
                          : html`<span title=${v.when}>${whenLabel(v.when)}</span>`
                        : html`<span class="muted">always</span>`
                    }
                  </td>
                  <td>${renderValue(v.value, v.type)}</td>
                  <td class="type"><code>${v.type}</code></td>
                  <td>${variantAttrs(v).join(", ") || html`<span class="muted">none</span>`}</td>
                  ${
                    lines
                      ? html`<td>
                          ${
                            lines[i] !== undefined
                              ? html`<a
                                  href=${lineUrl(b.meta.urls, sha!, path!, lines[i]!)}
                                  aria-label="Line ${lines[i]} of ${path}"
                                  >${lines[i]}</a
                                >`
                              : nothing
                          }
                        </td>`
                      : nothing
                  }
                </tr>`,
            )}
          </tbody>
        </table>
      </div>`;
    })}`;
  }

  private renderExpired(row: FlagRow | undefined, entry: HistoryEntry | undefined) {
    const b = this.browser;
    if (!b || !row || !entry || row.status !== "active" || !browserDisplay(b.id).expiry) {
      return nothing;
    }
    const since = expiredSince(entry.defs, Number(b.meta.version));
    return since === null
      ? nothing
      : html`<span class="badge removed" title="expired since M${since}">expired</span>`;
  }

  private renderRef(label: string, r: { date: string; version: string } | null, sha?: string) {
    if (!r) return nothing;
    const u = this.browser!.meta.urls;
    return html`<dt>${label}</dt>
      <dd>
        <time datetime=${r.date}>${formatDate(r.date)}</time
        >${r.version ? ` (${browserDisplay(this.browser!.id).refVersion(r.version)})` : ""}
        ${sha ? html`<a class="mono" href=${commitUrl(u, sha)}>${sha.slice(0, 12)}</a>` : nothing}
      </dd>`;
  }

  override render() {
    const b = this.browser;
    if (!b) return nothing;
    const flagsHref = formatRoute({ name: "flags", browser: b.id, params: defaultFlagsParams() });
    const back = html`<a class="back" href=${flagsHref}>← All flags</a>`;
    const row = this.row;
    const entry = this.entry;
    let body;
    if (this.error) {
      body = html`<div class="state error" role="alert">
        ${this.error} <button @click=${this.retry}>Retry</button>
      </div>`;
    } else if (this.loading) {
      body = html`<div class="state" aria-busy="true">Loading flag...</div>`;
    } else if (!row || !entry) {
      body = html`<div class="state">
        No flag named <code>${this.flag}</code> exists in ${b.meta.label}.
      </div>`;
    } else {
      const sources = new Map(b.sources.map((s) => [s.id, s]));
      const first = this.entry!.events[0];
      const lastEvent = this.entry!.events[this.entry!.events.length - 1];
      const refOf = (c: Commit | undefined, fallback: [string, string] | null) =>
        c
          ? { date: c.date, version: c.version ?? "" }
          : fallback
            ? { date: fallback[0], version: fallback[1] }
            : null;
      const groups = groupByCommit(entry.events).reverse();
      body = html`<dl>
          <dt>Sources</dt>
          <dd>${row.sources.map((s) => sources.get(s)?.label ?? s).join(", ")}</dd>
          ${this.renderRef("First seen", refOf(first?.commit, row.first), first?.commit.sha)}
          ${this.renderRef("Last change", refOf(lastEvent?.commit, row.last), lastEvent?.commit.sha)}
          ${row.removed ? this.renderRef("Removed", refOf(undefined, row.removed)) : nothing}
          <dt>Events</dt>
          <dd>${entry.events.length.toLocaleString("en-US")}</dd>
        </dl>
        ${this.renderDoc(row, entry, sources)}
        <h2>${row.status === "removed" ? "Last known definitions" : "Current definitions"}</h2>
        ${this.renderDefs(row, entry, sources)}
        <h2>History (${plural(groups.length, "commit")})</h2>
        ${
          groups.length
            ? html`<ol>
                ${repeat(
                  groups,
                  (g) => g.commit.sha,
                  (g) =>
                    html`<li>
                      <bf-commit-card
                        .commit=${g.commit}
                        .events=${g.events}
                        .urls=${b.meta.urls}
                        .browser=${b.id}
                        .sources=${sources}
                        .collapsible=${false}
                      ></bf-commit-card>
                    </li>`,
                )}
              </ol>`
            : html`<p class="muted">No recorded events.</p>`
        }`;
    }
    return html`${back}
      <h1>
        ${this.flag}<bf-copy-button .text=${this.flag} label="Copy flag name"></bf-copy-button>
        ${row ? html`<span class="badge ${row.status === "removed" ? "removed" : "added"}">${row.status}</span>` : nothing}
        ${this.renderExpired(row, this.entry)}
      </h1>
      ${defaultsNote(b.id)} ${body}`;
  }
}
customElements.define("bf-flag-view", BfFlagView);

function binarySearchByName(rows: readonly FlagRow[], name: string): FlagRow | undefined {
  let lo = 0;
  let hi = rows.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const n = rows[mid]!.name;
    if (n === name) return rows[mid];
    // Same ordering as the data: plain code unit comparison, not locale-aware.
    if (n < name) lo = mid + 1;
    else hi = mid - 1;
  }
  return rows.find((r) => r.name === name);
}
