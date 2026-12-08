import { css, html, LitElement, nothing } from "lit";
import { repeat } from "lit/directives/repeat.js";
import type { Meta, SourceSpec } from "../data/contract.ts";
import type { FlagGroup } from "../lib/changes.ts";
import { sharedStyles } from "../styles/shared.ts";
import "./bf-flag-card.ts";

const PAGE = 50;

/** Flag cards, 50 at a time. */
export class BfFlagList extends LitElement {
  static override properties = {
    flags: { attribute: false },
    urls: { attribute: false },
    browser: {},
    sources: { attribute: false },
    limit: { state: true },
  };
  declare flags: readonly FlagGroup[];
  declare urls: Meta["urls"] | undefined;
  declare browser: string;
  declare sources: ReadonlyMap<string, SourceSpec>;
  declare limit: number;

  constructor() {
    super();
    this.flags = [];
    this.browser = "";
    this.sources = new Map();
    this.limit = PAGE;
  }

  static override styles = [
    sharedStyles,
    css`
      ul {
        margin: 0;
        padding: 0;
        list-style: none;
        display: grid;
        grid-template-columns: minmax(0, 1fr);
        gap: 0.35rem;
      }
      .more {
        margin-top: 0.6rem;
      }
    `,
  ];

  override render() {
    const flags = this.flags;
    const rest = flags.length - this.limit;
    return html`<ul>
        ${repeat(
          flags.slice(0, this.limit),
          (f) => f.flag,
          (f) =>
            html`<li>
              <bf-flag-card
                .group=${f}
                .urls=${this.urls}
                .browser=${this.browser}
                .sources=${this.sources}
              ></bf-flag-card>
            </li>`,
        )}
      </ul>
      ${
        rest > 0
          ? html`<button class="more" @click=${() => (this.limit += PAGE)}>
              Show ${Math.min(PAGE, rest).toLocaleString("en-US")} more
              (${rest.toLocaleString("en-US")} remaining)
            </button>`
          : nothing
      }`;
  }
}
customElements.define("bf-flag-list", BfFlagList);
