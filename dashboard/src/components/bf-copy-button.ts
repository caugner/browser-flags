import { css, html, LitElement, svg } from "lit";
import { sharedStyles } from "../styles/shared.ts";

const RESET_MS = 1500;

/** Icon-only button copying `text`; announces the result to screen readers. */
export class BfCopyButton extends LitElement {
  static override properties = {
    text: {},
    label: {},
    state: { state: true },
  };
  declare text: string;
  /** Accessible name, e.g. `Copy flag name`. */
  declare label: string;
  declare state: "idle" | "copied" | "failed";
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    super();
    this.text = "";
    this.label = "Copy";
    this.state = "idle";
  }

  static override styles = [
    sharedStyles,
    css`
      :host {
        display: inline-block;
        vertical-align: middle;
        margin-left: 0.1rem;
      }
      button {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        min-width: 0;
        min-height: 0;
        padding: 0.2rem;
        border: 1px solid transparent;
        border-radius: var(--radius);
        background: transparent;
        color: var(--muted);
        cursor: pointer;
        line-height: 0;
      }
      button:hover {
        color: var(--text);
        border-color: var(--border);
        background: var(--surface);
      }
      svg {
        width: 0.95rem;
        height: 0.95rem;
      }
      .copied {
        color: var(--added-fg);
      }
      .failed {
        color: var(--removed-fg);
      }
    `,
  ];

  override disconnectedCallback() {
    super.disconnectedCallback();
    clearTimeout(this.timer);
  }

  private async copy(e: Event) {
    // Inside a `summary`, a click would otherwise also toggle the `details`.
    e.preventDefault();
    e.stopPropagation();
    try {
      await navigator.clipboard.writeText(this.text);
      this.state = "copied";
    } catch {
      this.state = "failed";
    }
    clearTimeout(this.timer);
    this.timer = setTimeout(() => (this.state = "idle"), RESET_MS);
  }

  override render() {
    const icon =
      this.state === "copied"
        ? svg`<path d="M3 8.5l3.5 3.5L13 5" />`
        : svg`<rect x="5.5" y="5.5" width="8" height="8" rx="1.5" /><path
              d="M10.5 5.5V3.5A1 1 0 0 0 9.5 2.5H3.5a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2"
            />`;
    return html`<button
        type="button"
        class=${this.state}
        aria-label=${this.label}
        title=${this.state === "failed" ? "Copying failed" : this.label}
        @click=${this.copy}
      >
        <svg
          viewBox="0 0 16 16"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          ${icon}
        </svg></button
      ><span class="visually-hidden" role="status"
        >${this.state === "copied" ? "Copied" : this.state === "failed" ? "Copying failed" : ""}</span
      >`;
  }
}
customElements.define("bf-copy-button", BfCopyButton);
