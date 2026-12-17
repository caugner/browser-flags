import { css, html, LitElement, nothing } from "lit";
import type { TemplateResult } from "lit";
import type { Variant } from "../data/contract.ts";
import { sharedStyles } from "../styles/shared.ts";
import {
  conditionLabel,
  hasTypedLabel,
  isUnconditionalSingle,
  substitutionLabel,
  valueLabel,
  variantAttrs,
  whenLabel,
} from "../lib/values.ts";

const EMPTY_TITLES: Record<string, string> = {
  status: "No status in runtime_enabled_features.json5: off by default",
  milestone: "No expiry milestone",
};

export function renderValue(raw: string, type = ""): TemplateResult {
  if (hasTypedLabel(raw, type)) {
    const label = valueLabel(raw, type);
    return raw === ""
      ? html`<span class="muted" title=${EMPTY_TITLES[type] ?? ""}>${label}</span>`
      : html`<code class="value" title=${raw}>${label}</code>`;
  }
  if (raw === "") {
    return html`<span class="muted" title="Override pref read by LookAndFeel; no default value"
      >${valueLabel(raw)}</span
    >`;
  }
  const label = substitutionLabel(raw);
  return label
    ? html`<code class="value" title=${raw}>${label}</code>`
    : html`<code class="value">${raw}</code>`;
}

const pairKey = (v: Variant) => `${v.when ?? ""}\u0000${v.value}`;

/** Compact variant list: one value or `conditionLabel` pair inline, otherwise `when: value` rows. */
export class BfVariants extends LitElement {
  static override properties = {
    variants: { attribute: false },
    detail: { type: Boolean },
    list: { type: Boolean },
    baseline: { attribute: false },
  };
  declare variants: readonly Variant[];
  declare detail: boolean;
  /** Always render rows, even for a single unconditional variant. */
  declare list: boolean;
  /** When set, rows whose (when, value) pair is absent here are emphasised. */
  declare baseline: readonly Variant[] | undefined;

  constructor() {
    super();
    this.variants = [];
    this.detail = false;
    this.list = false;
  }

  static override styles = [
    sharedStyles,
    css`
      :host {
        display: inline-block;
        max-width: 100%;
        vertical-align: top;
      }
      ul {
        margin: 0;
        padding: 0;
        list-style: none;
      }
      li {
        margin: 0.1rem 0;
        overflow-wrap: anywhere;
      }
      li.new .value {
        font-weight: 700;
      }
      .when {
        color: var(--muted);
        font-family: var(--font-mono);
        font-size: 0.85em;
        overflow-wrap: anywhere;
      }
      .attrs {
        color: var(--muted);
        font-size: 0.8rem;
        margin-left: 0.4em;
      }
    `,
  ];

  private extras(v: Variant) {
    if (!this.detail) return nothing;
    const parts = [v.type, ...variantAttrs(v)];
    return html`<span class="attrs">${parts.join(", ")}</span>`;
  }

  override render() {
    const vs = this.variants;
    if (!vs.length) return nothing;
    if (!this.list && isUnconditionalSingle(vs)) {
      return html`${renderValue(vs[0]!.value, vs[0]!.type)}${this.extras(vs[0]!)}`;
    }
    const cond = this.list ? null : conditionLabel(vs);
    if (cond) {
      const raw = vs.map((v) => `${whenLabel(v.when!)}: ${valueLabel(v.value, v.type)}`).join("\n");
      return html`<code class="value" title=${raw}>${cond}</code>${this.extras(vs[0]!)}`;
    }
    const known = this.baseline && new Set(this.baseline.map(pairKey));
    return html`<ul>
      ${vs.map(
        (v) =>
          html`<li class=${known && !known.has(pairKey(v)) ? "new" : nothing}>
            ${v.when ? html`<span class="when" title=${whenLabel(v.when) === v.when ? nothing : v.when}>${whenLabel(v.when)}:</span> ` : nothing}${renderValue(v.value, v.type)}${this.extras(v)}
          </li>`,
      )}
    </ul>`;
  }
}
customElements.define("bf-variants", BfVariants);
