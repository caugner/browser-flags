import { css, html, LitElement } from "lit";
import { sharedStyles } from "../styles/shared.ts";

export type Theme = "auto" | "light" | "dark";
const KEY = "bf-theme";

export function storedTheme(): Theme {
  try {
    const v = localStorage.getItem(KEY);
    return v === "light" || v === "dark" ? v : "auto";
  } catch {
    return "auto";
  }
}

export function applyTheme(theme: Theme): void {
  if (theme === "auto") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
  try {
    if (theme === "auto") localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, theme);
  } catch {
    // Storage may be unavailable; the choice then lasts for this page only.
  }
}

export class BfThemeToggle extends LitElement {
  static override properties = { theme: { state: true } };
  declare theme: Theme;

  constructor() {
    super();
    this.theme = storedTheme();
  }

  static override styles = [
    sharedStyles,
    css`
      :host {
        display: inline-flex;
        align-items: center;
        gap: 0.4rem;
      }
      label {
        font-size: 0.85rem;
        color: var(--muted);
      }
    `,
  ];

  override render() {
    return html`<label for="t">Theme</label>
      <select
        id="t"
        .value=${this.theme}
        @change=${(e: Event) => {
          this.theme = (e.target as HTMLSelectElement).value as Theme;
          applyTheme(this.theme);
        }}
      >
        <option value="auto">Auto</option>
        <option value="light">Light</option>
        <option value="dark">Dark</option>
      </select>`;
  }
}
customElements.define("bf-theme-toggle", BfThemeToggle);
