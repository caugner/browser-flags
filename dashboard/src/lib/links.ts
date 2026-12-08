import type { Meta } from "../data/contract.ts";

type Urls = Meta["urls"];

export const commitUrl = (urls: Urls, sha: string): string => urls.commit.replace("{sha}", sha);
export const bugUrl = (urls: Urls, bug: number): string => urls.bug.replace("{bug}", String(bug));
export const revisionUrl = (urls: Urls, revision: string): string =>
  urls.revision.replace("{revision}", revision);
export const fileUrl = (urls: Urls, sha: string, path: string): string =>
  urls.file.replace("{sha}", sha).replace("{path}", encodeURI(path));
/** The `#L<n>` anchor assumes a GitHub-style file URL. */
export const lineUrl = (urls: Urls, sha: string, path: string, line: number): string =>
  `${fileUrl(urls, sha, path)}#L${line}`;
