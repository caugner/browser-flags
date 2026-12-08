import { css, html, LitElement, nothing } from "lit";
import type { SourceSpec, Tier } from "../data/contract.ts";
import { TIERS } from "../lib/router.ts";
import { VALUE_TYPES } from "../lib/values.ts";
import type { ValueType } from "../lib/values.ts";
import { sharedStyles } from "../styles/shared.ts";

export interface FilterPatch {
  q?: string;
  source?: string[];
  tier?: Tier[];
  type?: ValueType[];
}

const DEBOUNCE_MS = 100;

/** Text filter plus tier, type and source filters; view-specific controls go in the default slot. */
export class BfFilterBar extends LitElement {
  static override properties = {
    q: {},
    label: {},
    placeholder: {},
    sources: { attribute: false },
    selectedSources: { attribute: false },
    selectedTiers: { attribute: false },
    selectedTypes: { attribute: false },
    draft: { state: true },
  };
  declare q: string;
  declare label: string;
  declare placeholder: string;
  declare sources: readonly SourceSpec[];
  declare selectedSources: readonly string[];
  declare selectedTiers: readonly Tier[];
  declare selectedTypes: readonly ValueType[];
  declare draft: string;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    super();
    this.q = "";
    this.label = "Filter by flag name";
    this.placeholder = "e.g. webgpu";
    this.sources = [];
    this.selectedSources = [];
    this.selectedTiers = [];
    this.selectedTypes = [];
    this.draft = "";
  }

  static override styles = [
    sharedStyles,
    css`
      form {
        display: flex;
        flex-wrap: wrap;
        gap: 0.75rem 1.25rem;
        align-items: end;
        padding: 0.75rem;
        background: var(--surface);
        border: 1px solid var(--border);
        border-radius: var(--radius);
      }
      .field {
        display: flex;
        flex-direction: column;
        gap: 0.2rem;
        min-width: 0;
      }
      .search {
        flex: 1 1 14rem;
      }
      input[type="search"] {
        width: 100%;
      }
      label,
      legend {
        font-size: 0.8rem;
        font-weight: 600;
        color: var(--muted);
      }
      fieldset {
        border: 0;
        margin: 0;
        padding: 0;
        min-width: 0;
      }
      .checks {
        display: flex;
        flex-wrap: wrap;
        gap: 0.25rem 0.75rem;
      }
      .checks label {
        font-weight: 400;
        color: var(--text);
        font-size: 0.9rem;
        display: inline-flex;
        gap: 0.3rem;
        align-items: center;
      }
      details {
        position: relative;
      }
      summary {
        cursor: pointer;
        font-size: 0.9rem;
        padding: 0.3rem 0.6rem;
        border: 1px solid var(--border);
        border-radius: var(--radius);
        background: var(--bg);
        min-height: 2rem;
        display: flex;
        align-items: center;
      }
      .sources {
        position: absolute;
        z-index: 5;
        margin-top: 0.25rem;
        background: var(--bg);
        border: 1px solid var(--border);
        border-radius: var(--radius);
        padding: 0.5rem 0.75rem;
        max-height: 20rem;
        overflow: auto;
        min-width: 16rem;
        max-width: calc(100vw - 2rem);
        display: grid;
        gap: 0.25rem;
      }
      .sources label {
        font-weight: 400;
        color: var(--text);
        font-size: 0.9rem;
        display: flex;
        gap: 0.4rem;
        align-items: center;
      }
      .sources small {
        color: var(--muted);
      }
    `,
  ];

  override willUpdate(changed: Map<string, unknown>) {
    // Adopt `q` from the URL unless the user is mid-typing the same value.
    if (changed.has("q") && this.q !== this.lastEmitted) this.draft = this.q;
  }
  private lastEmitted = "";

  override disconnectedCallback() {
    super.disconnectedCallback();
    clearTimeout(this.timer);
  }

  private emit(patch: FilterPatch) {
    this.dispatchEvent(
      new CustomEvent<FilterPatch>("bf-filter", { detail: patch, bubbles: true, composed: true }),
    );
  }

  private onInput(e: Event) {
    this.draft = (e.target as HTMLInputElement).value;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      this.lastEmitted = this.draft;
      this.emit({ q: this.draft });
    }, DEBOUNCE_MS);
  }

  private toggle<T extends string>(current: readonly T[], value: T, on: boolean): T[] {
    const set = new Set(current);
    if (on) set.add(value);
    else set.delete(value);
    return [...set];
  }

  override render() {
    const tiers = new Set(this.sources.map((s) => s.tier));
    const selected = this.selectedSources.length;
    return html`<form role="search" @submit=${(e: Event) => e.preventDefault()}>
      <div class="field search">
        <label for="q">${this.label}</label>
        <input
          id="q"
          type="search"
          autocomplete="off"
          spellcheck="false"
          .value=${this.draft}
          placeholder=${this.placeholder}
          @input=${this.onInput}
        />
      </div>
      ${
        tiers.size > 1
          ? html`<fieldset class="field">
              <legend>Tier</legend>
              <div class="checks">
                ${TIERS.filter((t) => tiers.has(t)).map(
                  (t) =>
                    html`<label>
                      <input
                        type="checkbox"
                        .checked=${this.selectedTiers.includes(t)}
                        @change=${(e: Event) =>
                          this.emit({
                            tier: this.toggle(
                              this.selectedTiers,
                              t,
                              (e.target as HTMLInputElement).checked,
                            ),
                          })}
                      />
                      ${t}
                    </label>`,
                )}
              </div>
            </fieldset>`
          : nothing
      }
      <fieldset class="field">
        <legend>Type</legend>
        <div class="checks">
          ${VALUE_TYPES.map(
            (t) =>
              html`<label>
                <input
                  type="checkbox"
                  .checked=${this.selectedTypes.includes(t)}
                  @change=${(e: Event) =>
                    this.emit({
                      type: this.toggle(
                        this.selectedTypes,
                        t,
                        (e.target as HTMLInputElement).checked,
                      ).sort((a, b) => VALUE_TYPES.indexOf(a) - VALUE_TYPES.indexOf(b)),
                    })}
                />
                ${t}
              </label>`,
          )}
        </div>
      </fieldset>
      ${
        this.sources.length > 1
          ? html`<div class="field">
              <details>
                <summary>Sources${selected ? ` (${selected} selected)` : " (all)"}</summary>
                <div class="sources">
                  ${this.sources.map(
                    (s) =>
                      html`<label>
                        <input
                          type="checkbox"
                          .checked=${this.selectedSources.includes(s.id)}
                          @change=${(e: Event) =>
                            this.emit({
                              source: this.toggle(
                                this.selectedSources,
                                s.id,
                                (e.target as HTMLInputElement).checked,
                              ),
                            })}
                        />
                        <span>${s.label} <small>${s.tier}</small></span>
                      </label>`,
                  )}
                </div>
              </details>
            </div>`
          : nothing
      }
      <slot></slot>
    </form>`;
  }
}
customElements.define("bf-filter-bar", BfFilterBar);
