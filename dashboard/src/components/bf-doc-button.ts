import { css, html, LitElement, nothing, svg } from "lit";
import { sharedStyles } from "../styles/shared.ts";

/** Info icon opening a popover with a flag's description, positioned below the icon. */
export class BfDocButton extends LitElement {
  static override properties = {
    flag: {},
    text: {},
    open: { state: true },
  };
  declare flag: string;
  declare text: string;
  declare open: boolean;

  constructor() {
    super();
    this.flag = "";
    this.text = "";
    this.open = false;
  }

  static override styles = [
    sharedStyles,
    css`
      :host {
        display: inline-block;
        vertical-align: middle;
      }
      button {
        display: inline-flex;
        align-items: center;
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
      button:hover,
      button[aria-expanded="true"] {
        color: var(--text);
        border-color: var(--border);
        background: var(--surface);
      }
      svg {
        width: 0.95rem;
        height: 0.95rem;
      }
      [popover] {
        position: fixed;
        inset: auto;
        margin: 0;
        width: max-content;
        max-width: min(40rem, calc(100vw - 1rem));
        max-height: min(24rem, 60vh);
        overflow: auto;
        padding: 0.6rem 0.75rem;
        border: 1px solid var(--border);
        border-radius: var(--radius);
        background: var(--bg);
        color: var(--text);
        box-shadow: 0 4px 16px rgb(0 0 0 / 0.15);
        font-family: var(--font-sans);
        font-weight: 400;
        font-size: 0.9rem;
        line-height: 1.45;
      }
      .title {
        margin: 0 0 0.3rem;
        font-family: var(--font-mono);
        font-size: 0.85rem;
        font-weight: 600;
        overflow-wrap: anywhere;
      }
      .text {
        margin: 0;
        white-space: pre-wrap;
        overflow-wrap: anywhere;
      }
    `,
  ];

  private get pop() {
    return this.renderRoot.querySelector<HTMLElement>("[popover]");
  }

  override disconnectedCallback() {
    super.disconnectedCallback();
    window.removeEventListener("scroll", this.close, true);
  }

  // A fixed popover would drift away from its icon while the page scrolls.
  private close = () => this.pop?.hidePopover();

  private toggle(e: Event) {
    // Inside a `summary`, a click would otherwise also toggle the `details`.
    e.preventDefault();
    e.stopPropagation();
    if (this.open) this.close();
    else this.pop?.showPopover();
  }

  private onToggle = (e: Event) => {
    this.open = (e as ToggleEvent).newState === "open";
    if (this.open) {
      this.place();
      window.addEventListener("scroll", this.close, true);
    } else {
      window.removeEventListener("scroll", this.close, true);
    }
  };

  private place() {
    const pop = this.pop;
    const button = this.renderRoot.querySelector("button");
    if (!pop || !button) return;
    const r = button.getBoundingClientRect();
    const w = pop.offsetWidth;
    const h = pop.offsetHeight;
    const left = Math.max(8, Math.min(r.left, window.innerWidth - w - 8));
    const below = r.bottom + 4;
    const top = below + h > window.innerHeight - 8 ? Math.max(8, r.top - h - 4) : below;
    pop.style.left = `${left}px`;
    pop.style.top = `${top}px`;
  }

  override render() {
    if (!this.text) return nothing;
    return html`<button
        type="button"
        aria-label="Description"
        aria-expanded=${this.open ? "true" : "false"}
        aria-controls="pop"
        title="Description"
        @click=${this.toggle}
      >
        <svg
          viewBox="0 0 16 16"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          stroke-linecap="round"
          aria-hidden="true"
        >
          ${svg`<circle cx="8" cy="8" r="6.25" /><path d="M8 7.25v4" /><circle cx="8" cy="4.9" r="0.4" fill="currentColor" />`}
        </svg>
      </button>
      <div
        id="pop"
        popover
        role="dialog"
        aria-label="Description of ${this.flag}"
        @toggle=${this.onToggle}
      >
        <p class="title">${this.flag}</p>
        <p class="text">${this.text}</p>
      </div>`;
  }
}
customElements.define("bf-doc-button", BfDocButton);
