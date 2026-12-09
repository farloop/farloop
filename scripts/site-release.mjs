#!/usr/bin/env node
// Writes site/release.json: what the homepage's download buttons point at.
//
// It asks GitHub for the release it calls the latest (drafts and pre-releases do not
// count) and notes its files. That is the same release `site/install.sh` finds, so the
// page never offers something the one-line install cannot fetch. With no release yet it
// writes `{"released": false}`, and the page then says that nothing can be downloaded yet. Run when the site is
// published: .github/workflows/site.yml does, and so can any other host's build step.
//
//   node scripts/site-release.mjs            needs Node 18 or later, and nothing else
//   GITHUB_TOKEN=…                           optional: a higher rate limit
//   FARLOOP_REPO=owner/name                  optional: another repository
import { writeFileSync } from "node:fs";

const repo = process.env.FARLOOP_REPO || "farloop/farloop";
const out = new URL("../site/release.json", import.meta.url);
const headers = { Accept: "application/vnd.github+json", "User-Agent": "site-release" };
if (process.env.GITHUB_TOKEN) headers.Authorization = `Bearer ${process.env.GITHUB_TOKEN}`;

const answer = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, { headers });
let release = { released: false };
if (answer.ok) {
  const newest = await answer.json();
  if (newest && newest.tag_name && !newest.draft && !newest.prerelease) {
    release = {
      released: true,
      tag: newest.tag_name,
      published: newest.published_at,
      page: newest.html_url,
      assets: newest.assets.map(asset => ({ name: asset.name, url: asset.browser_download_url, size: asset.size })),
    };
  }
} else if (answer.status !== 404) {
  // Not "there is nothing": GitHub did not answer properly. Publishing now could tell
  // people there is nothing to download when there is, so stop here.
  console.error(`site-release: GitHub answered ${answer.status} for ${repo}`);
  process.exit(1);
}
writeFileSync(out, JSON.stringify(release, null, 2) + "\n");
console.log(release.released ? `site-release: ${release.tag}, ${release.assets.length} files` : "site-release: no published release yet");
