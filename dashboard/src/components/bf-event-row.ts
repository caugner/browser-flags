import { css, html, LitElement, nothing } from "lit";
import type { Change, FlagEvent, SourceSpec, Variant } from "../data/contract.ts";
import { changeKind } from "../lib/kinds.ts";
import { isSimple } from "../lib/values.ts";
import { flagHref } from "../lib/router.ts";
import { sharedStyles } from "../styles/shared.ts";
import "./bf-copy-button.ts";
import "./bf-variants.ts";

export type RowEvent = Omit<FlagEvent, "commit" | "flag"> & { flag?: string };

const DETAIL_CHANGES: readonly Change[] = ["type", "attrs", "meta"];

/** One flag event: action badge, flag link, source and the variants involved. */
export class BfEventRow extends LitElement {
  static override properties = {
    event: { attribute: false },
    browser: {},
    sources: { attribute: false },
  };
  declare event: RowEvent | undefined;
  declare browser: string;
  declare sources: ReadonlyMap<string, SourceSpec>;

  constructor() {
    super();
    this.browser = "";
    this.sources = new Map();
  }

  static override styles = [
    sharedStyles,
    css`
      .row {
        display: grid;
        grid-template-columns: 5.5rem minmax(0, 1fr);
        gap: 0.25rem 0.75rem;
        padding: 0.4rem 0;
        align-items: start;
      }
      .badge {
        justify-self: start;
      }
      .head {
        display: flex;
        flex-wrap: wrap;
        gap: 0.1rem 0.6rem;
        align-items: baseline;
      }
      .flag {
        font-family: var(--font-mono);
        font-size: 0.9rem;
        font-weight: 600;
        overflow-wrap: anywhere;
      }
      .src {
        color: var(--muted);
        font-size: 0.85rem;
      }
      .vals {
        display: flex;
        flex-wrap: wrap;
        gap: 0.25rem 0.5rem;
        align-items: baseline;
        margin-top: 0.15rem;
      }
      .row > div {
        min-width: 0;
      }
      .ba {
        display: grid;
        grid-template-columns: repeat(auto-fit, minmax(min(100%, 22rem), 1fr));
        gap: 0.4rem 1rem;
        margin: 0.15rem 0 0;
      }
      .ba > div {
        min-width: 0;
      }
      .ba dt {
        color: var(--muted);
        font-size: 0.75rem;
        font-weight: 600;
        text-transform: uppercase;
        letter-spacing: 0.03em;
      }
      .ba dd {
        margin: 0;
        min-width: 0;
      }
      .arrow {
        color: var(--muted);
      }
      .changes {
        color: var(--muted);
        font-size: 0.8rem;
      }
      @media (max-width: 480px) {
        .row {
          grid-template-columns: minmax(0, 1fr);
        }
      }
    `,
  ];

  private label(id: string) {
    const s = this.sources.get(id);
    return html`<span title=${id}>${s?.label ?? id}</span>`;
  }

  override render() {
    const e = this.event;
    if (!e) return nothing;
    const detail = (e.changes ?? []).some((c) => DETAIL_CHANGES.includes(c));
    const showBefore =
      e.before && (e.action === "changed" || (e.action === "moved" && e.changes?.length));
    const kind = changeKind(e);
    const simple = (vs: readonly Variant[] | undefined) => !vs?.length || isSimple(vs);
    const multi = showBefore && !(simple(e.before) && simple(e.after));
    return html`<div class="row">
      <span class="badge ${kind}">${kind}</span>
      <div>
        <slot></slot>
        <div class="head">
          ${
            e.flag
              ? html`<span
                  ><a class="flag" href=${flagHref(this.browser, e.flag)}>${e.flag}</a
                  ><bf-copy-button .text=${e.flag} label="Copy flag name"></bf-copy-button
                ></span>`
              : nothing
          }
          <span class="src">
            ${
              e.action === "moved" && e.from
                ? html`${this.label(e.from)} -> ${this.label(e.source)}`
                : html`in ${this.label(e.source)}`
            }
          </span>
          ${
            e.changes?.length
              ? html`<span class="changes">changed: ${e.changes.join(", ")}</span>`
              : nothing
          }
        </div>
        ${
          multi
            ? html`<dl class="ba">
                <div>
                  <dt>Before</dt>
                  <dd>
                    <bf-variants list .variants=${e.before} ?detail=${detail}></bf-variants>
                  </dd>
                </div>
                <div>
                  <dt>After</dt>
                  <dd>
                    <bf-variants
                      list
                      .variants=${e.after ?? []}
                      .baseline=${e.before}
                      ?detail=${detail}
                    ></bf-variants>
                  </dd>
                </div>
              </dl>`
            : html`<div class="vals">
                ${
                  showBefore
                    ? html`<bf-variants .variants=${e.before} ?detail=${detail}></bf-variants>
                        <span class="arrow" aria-label="becomes">→</span>`
                    : nothing
                }
                ${
                  e.action === "removed"
                    ? html`<bf-variants
                        .variants=${e.before ?? []}
                        ?detail=${detail}
                      ></bf-variants>`
                    : html`<bf-variants .variants=${e.after ?? []} ?detail=${detail}></bf-variants>`
                }
              </div>`
        }
      </div>
    </div>`;
  }
}
customElements.define("bf-event-row", BfEventRow);
