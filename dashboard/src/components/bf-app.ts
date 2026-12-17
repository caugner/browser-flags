import { css, html, LitElement, nothing } from "lit";
import { api } from "../data/api.ts";
import type { BrowserIndex, IndexFile } from "../data/prepared.ts";
import { browserDisplay } from "../lib/browsers.ts";
import { formatDate } from "../lib/format.ts";
import { commitUrl } from "../lib/links.ts";
import {
  currentRoute,
  defaultChangesParams,
  defaultFlagsParams,
  formatRoute,
  navigate,
} from "../lib/router.ts";
import type { Route } from "../lib/router.ts";
import { sharedStyles } from "../styles/shared.ts";
import "./bf-changes-view.ts";
import "./bf-flag-view.ts";
import "./bf-flags-view.ts";
import "./bf-theme-toggle.ts";

interface FocusableView extends HTMLElement {
  focusHeading(): void;
}

/** App shell: landmarks, navigation, route-to-view mapping. */
export class BfApp extends LitElement {
  static override properties = {
    route: { state: true },
    index: { state: true },
    error: { state: true },
  };
  declare route: Route;
  declare index: IndexFile | undefined;
  declare error: string;
  private focusKey = "";

  constructor() {
    super();
    this.route = currentRoute();
    this.error = "";
  }

  static override styles = [
    sharedStyles,
    css`
      :host {
        min-height: 100vh;
      }
      .skip {
        position: absolute;
        left: 0.5rem;
        top: -4rem;
        background: var(--bg);
        padding: 0.5rem 0.75rem;
        border: 2px solid var(--focus);
        border-radius: var(--radius);
        z-index: 10;
      }
      .skip:focus {
        top: 0.5rem;
      }
      header {
        background: var(--surface);
        border-bottom: 1px solid var(--border);
      }
      .bar,
      main,
      footer {
        max-width: var(--content-width);
        margin: 0 auto;
        padding-left: 1rem;
        padding-right: 1rem;
      }
      .bar {
        display: flex;
        flex-wrap: wrap;
        gap: 0.4rem 1.25rem;
        align-items: center;
        padding-top: 0.6rem;
        padding-bottom: 0.6rem;
      }
      .brand {
        font-weight: 700;
        font-size: 1.05rem;
        color: var(--text);
        text-decoration: none;
      }
      nav {
        display: flex;
        flex-wrap: wrap;
        gap: 0.25rem 1rem;
        flex: 1;
      }
      nav .group {
        display: flex;
        gap: 0.25rem 0.75rem;
        align-items: baseline;
      }
      nav .label {
        color: var(--muted);
        font-size: 0.85rem;
      }
      nav a {
        padding: 0.2rem 0.1rem;
        text-decoration: none;
        border-bottom: 2px solid transparent;
      }
      nav a[aria-current="page"] {
        border-bottom-color: var(--accent);
        font-weight: 600;
        color: var(--text);
      }
      nav a:hover {
        text-decoration: underline;
      }
      main {
        padding-top: 1.25rem;
        padding-bottom: 3rem;
        min-height: 60vh;
      }
      main:focus {
        outline: none;
      }
      footer {
        padding-top: 1rem;
        padding-bottom: 2rem;
        color: var(--muted);
        font-size: 0.85rem;
        border-top: 1px solid var(--border);
      }
    `,
  ];

  private onHash = () => {
    this.route = currentRoute();
  };

  override connectedCallback() {
    super.connectedCallback();
    window.addEventListener("hashchange", this.onHash);
    void this.loadIndex();
  }

  override disconnectedCallback() {
    super.disconnectedCallback();
    window.removeEventListener("hashchange", this.onHash);
  }

  private async loadIndex() {
    this.error = "";
    try {
      this.index = await api.getIndex();
    } catch (e) {
      this.error = e instanceof Error ? e.message : String(e);
    }
  }

  override willUpdate() {
    const first = this.index?.browsers[0];
    if (this.route.name === "home" && first) {
      navigate({ name: "changes", browser: first.id, params: defaultChangesParams() }, true);
    }
  }

  override updated() {
    // Move focus to the view heading when the view changes, not on filter edits.
    const r = this.route;
    const key =
      r.name === "flag"
        ? `flag:${r.browser}:${r.flag}`
        : "browser" in r
          ? `${r.name}:${r.browser}`
          : r.name;
    if (key === this.focusKey || !this.index) return;
    const first = this.focusKey === "";
    this.focusKey = key;
    if (first) return;
    const view = this.renderRoot.querySelector<FocusableView>("main > *");
    void (
      view as (FocusableView & { updateComplete?: Promise<unknown> }) | null
    )?.updateComplete?.then(() => view?.focusHeading?.());
  }

  private skip(e: Event) {
    e.preventDefault();
    const main = this.renderRoot.querySelector<HTMLElement>("main");
    main?.focus();
  }

  private renderNav() {
    const r = this.route;
    const view = r.name === "flags" ? "flags" : r.name === "changes" ? "changes" : "";
    const active = "browser" in r ? r.browser : "";
    const multi = (this.index?.browsers.length ?? 0) > 1;
    return html`<nav aria-label="Main">
      ${(this.index?.browsers ?? []).map(
        (b) =>
          html`<span class="group">
            ${multi ? html`<span class="label">${b.meta.label}</span>` : nothing}
            <a
              href=${formatRoute({ name: "changes", browser: b.id, params: defaultChangesParams() })}
              aria-current=${active === b.id && view === "changes" ? "page" : nothing}
              >Changes</a
            >
            <a
              href=${formatRoute({ name: "flags", browser: b.id, params: defaultFlagsParams() })}
              aria-current=${active === b.id && view === "flags" ? "page" : nothing}
              >Flags</a
            >
          </span>`,
      )}
    </nav>`;
  }

  private renderView(browsers: BrowserIndex[]) {
    const r = this.route;
    if (r.name === "home") return html`<div class="state" aria-busy="true">Loading...</div>`;
    if (r.name === "notfound") {
      return html`<div class="state">
        This page does not exist. <a href="#/">Go to the start page</a>.
      </div>`;
    }
    const browser = browsers.find((b) => b.id === r.browser);
    if (!browser) {
      return html`<div class="state">
        Unknown browser <code>${r.browser}</code>. <a href="#/">Go to the start page</a>.
      </div>`;
    }
    switch (r.name) {
      case "changes":
        return html`<bf-changes-view .browser=${browser} .params=${r.params}></bf-changes-view>`;
      case "flags":
        return html`<bf-flags-view .browser=${browser} .params=${r.params}></bf-flags-view>`;
      case "flag":
        return html`<bf-flag-view .browser=${browser} .flag=${r.flag}></bf-flag-view>`;
    }
  }

  private renderFooter() {
    const active = this.index?.browsers.find(
      (b) => "browser" in this.route && b.id === this.route.browser,
    );
    const m = (active ?? this.index?.browsers[0])?.meta;
    if (!m) return nothing;
    return html`<footer>
      Data of ${m.label} up to
      <time datetime=${m.last_commit_date}>${formatDate(m.last_commit_date)}</time>
      (${browserDisplay(m.browser).trunk(m.version)}, commit
      <a class="mono" href=${commitUrl(m.urls, m.last_commit)}>${m.last_commit.slice(0, 12)}</a>).
    </footer>`;
  }

  override render() {
    let content;
    if (this.error) {
      content = html`<div class="state error" role="alert">
        ${this.error} <button @click=${() => void this.loadIndex()}>Retry</button>
      </div>`;
    } else if (!this.index) {
      content = html`<div class="state" aria-busy="true">Loading...</div>`;
    } else if (!this.index.browsers.length) {
      content = html`<div class="state">No data is available yet.</div>`;
    } else {
      content = this.renderView(this.index.browsers);
    }
    return html`<a class="skip" href="#main" @click=${this.skip}>Skip to content</a>
      <header>
        <div class="bar">
          <a class="brand" href="#/">Browser flags</a>
          ${this.renderNav()}
          <bf-theme-toggle></bf-theme-toggle>
        </div>
      </header>
      <main id="main" tabindex="-1">${content}</main>
      ${this.renderFooter()}`;
  }
}
customElements.define("bf-app", BfApp);
