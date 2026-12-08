import { css } from "lit";

/** Styles every component includes; theme values come from `tokens.css` custom properties. */
export const sharedStyles = css`
  :host {
    display: block;
    color: var(--text);
  }
  a {
    color: var(--link);
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  a:hover {
    text-decoration-thickness: 2px;
  }
  :focus-visible {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  code,
  .mono {
    font-family: var(--font-mono);
    font-size: 0.9em;
    overflow-wrap: anywhere;
  }
  h1,
  h2,
  h3 {
    line-height: 1.2;
    margin: 0;
  }
  h1 {
    font-size: 1.4rem;
  }
  h1:focus {
    outline: none;
  }
  .muted {
    color: var(--muted);
  }
  .badge {
    display: inline-block;
    padding: 0 0.45em;
    border-radius: 999px;
    border: 1px solid transparent;
    font-size: 0.75rem;
    font-weight: 600;
    line-height: 1.5;
    white-space: nowrap;
    background: var(--surface-2);
    color: var(--text);
  }
  .badge.added {
    background: var(--added-bg);
    color: var(--added-fg);
  }
  .badge.removed {
    background: var(--removed-bg);
    color: var(--removed-fg);
  }
  .badge.changed {
    background: var(--changed-bg);
    color: var(--changed-fg);
  }
  .badge.enabled {
    background: var(--enabled-bg);
    color: var(--enabled-fg);
  }
  .badge.shipping {
    background: var(--shipping-bg);
    color: var(--shipping-fg);
  }
  .badge.disabled {
    background: var(--disabled-bg);
    color: var(--disabled-fg);
  }
  .badge.moved {
    background: var(--moved-bg);
    color: var(--moved-fg);
  }
  .badge.backout {
    background: var(--backout-bg);
    color: var(--backout-fg);
  }
  .badge.plain {
    background: transparent;
    border-color: var(--border);
    color: var(--muted);
    font-weight: 500;
  }
  button,
  select,
  input[type="search"] {
    font: inherit;
    color: var(--text);
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 0.3rem 0.6rem;
    min-height: 2rem;
  }
  button {
    cursor: pointer;
    background: var(--surface);
  }
  button:hover {
    background: var(--surface-2);
  }
  button[disabled] {
    cursor: default;
    color: var(--muted);
  }
  .state {
    padding: 1rem;
    border: 1px dashed var(--border);
    border-radius: var(--radius);
    color: var(--muted);
  }
  .state.error {
    border-style: solid;
    color: var(--removed-fg);
    background: var(--removed-bg);
  }
  .state.error button {
    margin-left: 0.5rem;
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  ul.plain {
    list-style: none;
    margin: 0;
    padding: 0;
  }
`;

/** Collapsible box: a `details` whose `summary` is a one-line flex row with a triangle marker. */
export const disclosureStyles = css`
  details {
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
  }
  summary {
    display: flex;
    flex-wrap: wrap;
    gap: 0.1rem 0.6rem;
    align-items: baseline;
    padding: 0.4rem 0.75rem;
    cursor: pointer;
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary::before {
    content: "▸";
    color: var(--muted);
    width: 1em;
    margin-right: -0.3rem;
    font-size: 1.1rem;
    line-height: 1;
  }
  details[open] > summary::before {
    content: "▾";
  }
  summary:hover {
    background: var(--surface);
  }
`;
