import { css, html, LitElement, nothing } from "lit";
import { repeat } from "lit/directives/repeat.js";
import { api } from "../data/api.ts";
import type { Shard, SourceSpec } from "../data/contract.ts";
import type { BrowserIndex } from "../data/prepared.ts";
import { browserDisplay } from "../lib/browsers.ts";
import { groupWeeks } from "../lib/changes.ts";
import type { WeekGroup } from "../lib/changes.ts";
import { plural } from "../lib/format.ts";
import { KINDS } from "../lib/kinds.ts";
import type { ChangeKind } from "../lib/kinds.ts";
import { navigate, WEEKS_PAGE } from "../lib/router.ts";
import type { ChangeGrouping, ChangeSort, ChangesParams } from "../lib/router.ts";
import { sharedStyles } from "../styles/shared.ts";
import type { FilterPatch } from "./bf-filter-bar.ts";
import "./bf-filter-bar.ts";
import "./bf-week-group.ts";

const defaultsNote = (browser: string) => {
  const note = browserDisplay(browser).defaultsNote;
  return note ? html`<p class="muted">${note}</p>` : nothing;
};

/** Recent flag changes, one section per ISO week, newest first. */
export class BfChangesView extends LitElement {
  static override properties = {
    browser: { attribute: false },
    params: { attribute: false },
    shards: { state: true },
    loading: { state: true },
    error: { state: true },
  };
  declare browser: BrowserIndex | undefined;
  declare params: ChangesParams;
  declare shards: ReadonlyMap<string, Shard>;
  declare loading: boolean;
  declare error: string;
  private token = 0;
  private loadedKey = "";
  private groupsKey: unknown[] = [];
  private groupsValue: WeekGroup[] = [];

  constructor() {
    super();
    this.shards = new Map();
    this.loading = true;
    this.error = "";
  }

  static override styles = [
    sharedStyles,
    css`
      h1 {
        margin-bottom: 0.75rem;
      }
      .controls {
        display: flex;
        flex-wrap: wrap;
        gap: 0.5rem 1rem;
        align-items: center;
      }
      .controls label {
        display: inline-flex;
        gap: 0.35rem;
        align-items: center;
        font-size: 0.9rem;
        font-weight: 400;
        color: var(--text);
      }
      .summary {
        margin: 0.75rem 0 0;
        color: var(--muted);
      }
      .more {
        margin: 1.5rem 0;
        display: flex;
        gap: 0.75rem;
        align-items: center;
        flex-wrap: wrap;
      }
    `,
  ];

  focusHeading() {
    const h1 = this.renderRoot.querySelector("h1");
    h1?.setAttribute("tabindex", "-1");
    h1?.focus();
  }

  override willUpdate() {
    const key = `${this.browser?.id}:${this.params.weeks}`;
    if (key === this.loadedKey) return;
    if (!this.loadedKey.startsWith(`${this.browser?.id}:`)) this.shards = new Map();
    this.loadedKey = key;
    void this.load();
  }

  private async load() {
    const b = this.browser;
    if (!b) return;
    const token = ++this.token;
    const wanted = b.weeks.slice(0, this.params.weeks).map((w) => w.week);
    this.loading = true;
    this.error = "";
    const results = await Promise.allSettled(wanted.map((w) => api.getWeek(b.id, w)));
    if (token !== this.token) return;
    const next = new Map<string, Shard>();
    const failed: string[] = [];
    results.forEach((r, i) => {
      if (r.status === "fulfilled") next.set(wanted[i]!, r.value);
      else failed.push(wanted[i]!);
    });
    this.shards = next;
    this.error = failed.length
      ? `Could not load ${plural(failed.length, "week")} (${failed.join(", ")}).`
      : "";
    this.loading = false;
  }

  private groups(): WeekGroup[] {
    const b = this.browser!;
    const p = this.params;
    const shards = b.weeks.map((w) => this.shards.get(w.week)).filter((s): s is Shard => !!s);
    const key = [
      shards.length,
      this.shards,
      p.source,
      p.tier,
      p.type,
      p.action,
      p.backouts,
      p.q,
      p.sort,
    ];
    if (key.every((v, i) => v === this.groupsKey[i])) return this.groupsValue;
    this.groupsKey = key;
    this.groupsValue = groupWeeks(shards, b.sources, p);
    return this.groupsValue;
  }

  private setParams(patch: Partial<ChangesParams>) {
    if (!this.browser) return;
    navigate(
      { name: "changes", browser: this.browser.id, params: { ...this.params, ...patch } },
      true,
    );
  }

  private onFilter = (e: CustomEvent<FilterPatch>) => this.setParams(e.detail);

  private toggleAction(a: ChangeKind, on: boolean) {
    const set = new Set(this.params.action);
    if (on) set.add(a);
    else set.delete(a);
    this.setParams({ action: KINDS.filter((x) => set.has(x)) });
  }

  override render() {
    const b = this.browser;
    if (!b) return nothing;
    const p = this.params;
    const sourceMap = new Map<string, SourceSpec>(b.sources.map((s) => [s.id, s]));
    const hasWeeks = b.weeks.length > 0;
    const groups = hasWeeks ? this.groups() : [];
    const totalEvents = groups.reduce((n, g) => n + g.total, 0);
    const commits = groups.reduce((n, g) => n + g.commits.length, 0);
    const flags = groups.reduce((n, g) => n + g.flags.length, 0);
    const more = b.weeks.length > p.weeks;
    return html`<h1>Recent changes</h1>
      ${defaultsNote(b.id)}
      <bf-filter-bar
        .q=${p.q}
        .sources=${b.sources}
        .selectedSources=${p.source}
        .selectedTiers=${p.tier}
        .selectedTypes=${p.type}
        @bf-filter=${this.onFilter}
      >
        <fieldset class="controls" style="border:0;margin:0;padding:0">
          <legend class="visually-hidden">Actions</legend>
          ${KINDS.map(
            (a) =>
              html`<label>
                <input
                  type="checkbox"
                  .checked=${p.action.includes(a)}
                  @change=${(e: Event) => this.toggleAction(a, (e.target as HTMLInputElement).checked)}
                />
                <span class="badge ${a}">${a}</span>
              </label>`,
          )}
          <label>
            <input
              type="checkbox"
              .checked=${p.backouts}
              @change=${(e: Event) => this.setParams({ backouts: (e.target as HTMLInputElement).checked })}
            />
            Show backouts
          </label>
        </fieldset>
        <div class="field">
          <label for="group">Group by</label>
          <select
            id="group"
            .value=${p.group}
            @change=${(e: Event) => this.setParams({ group: (e.target as HTMLSelectElement).value as ChangeGrouping })}
          >
            <option value="flag">Flag</option>
            <option value="bug">${browserDisplay(b.id).bugName}</option>
          </select>
        </div>
        <div class="field">
          <label for="sort">Sort by</label>
          <select
            id="sort"
            .value=${p.sort}
            @change=${(e: Event) => this.setParams({ sort: (e.target as HTMLSelectElement).value as ChangeSort })}
          >
            <option value="name">
              ${p.group === "bug" ? `${browserDisplay(b.id).bugName} number` : "Name"}
            </option>
            <option value="date">Date</option>
          </select>
        </div>
      </bf-filter-bar>
      <p class="summary" aria-live="polite">
        ${
          !hasWeeks
            ? "No changes recorded yet."
            : this.loading && !this.shards.size
              ? "Loading changes..."
              : `${plural(totalEvents, "event")} on ${plural(flags, "flag")} in ${plural(commits, "commit")} across ${plural(groups.length, "week")} (of ${b.weeks.length.toLocaleString("en-US")}).`
        }
      </p>
      ${
        this.error
          ? html`<div class="state error" role="alert">
              ${this.error} <button @click=${() => void this.load()}>Retry</button>
            </div>`
          : nothing
      }
      ${
        this.loading && !this.shards.size && hasWeeks
          ? html`<div class="state" aria-busy="true">
              Loading the newest ${Math.min(p.weeks, b.weeks.length)} weeks...
            </div>`
          : nothing
      }
      ${repeat(
        groups,
        (g) => g.week,
        (g) =>
          html`<bf-week-group
            .group=${g}
            .urls=${b.meta.urls}
            .browser=${b.id}
            .sources=${sourceMap}
            .mode=${p.group}
          ></bf-week-group>`,
      )}
      ${
        more
          ? html`<div class="more">
              <button
                ?disabled=${this.loading}
                @click=${() => this.setParams({ weeks: p.weeks + WEEKS_PAGE })}
              >
                ${this.loading ? "Loading older weeks..." : "Load older weeks"}
              </button>
              <span class="muted"
                >${Math.min(p.weeks, b.weeks.length)} of ${b.weeks.length.toLocaleString("en-US")}
                weeks loaded</span
              >
            </div>`
          : nothing
      }`;
  }
}
customElements.define("bf-changes-view", BfChangesView);
