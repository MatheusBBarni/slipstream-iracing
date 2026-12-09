// Points the download buttons at the newest published installer.
//
// The release workflow (.github/workflows/release.yml) uploads Velopack
// assets named `Slipstream-<channel>-Setup.exe` and
// `Slipstream-<channel>-Portable.zip`. The newest stable release wins; a beta
// is used only when no stable release has an installer. If GitHub can't be
// reached, the buttons keep pointing at the releases page.
import { REPO } from "../lib/site";
import { clientStrings, intlTag } from "../i18n/client";

interface Asset {
  name: string;
  browser_download_url: string;
  size: number;
}

interface Release {
  tag_name: string;
  draft: boolean;
  prerelease: boolean;
  published_at: string | null;
  assets: Asset[];
}

const SETUP = /-Setup\.exe$/i;
const PORTABLE = /-Portable\.zip$/i;

async function findRelease(): Promise<Release | null> {
  const response = await fetch(`https://api.github.com/repos/${REPO}/releases?per_page=20`, {
    headers: { Accept: "application/vnd.github+json" },
  });
  if (!response.ok) throw new Error(`GitHub answered ${response.status}`);
  const releases = (await response.json()) as Release[];
  const usable = releases.filter((r) => !r.draft && r.assets.some((a) => SETUP.test(a.name)));
  return usable.find((r) => !r.prerelease) ?? usable[0] ?? null;
}

function megabytes(bytes: number, tag: string): string {
  const value = new Intl.NumberFormat(tag, { maximumFractionDigits: 1, minimumFractionDigits: 1 }).format(bytes / 1_048_576);
  return `${value} MB`;
}

function setLinks(kind: "setup" | "portable", asset: Asset | undefined) {
  if (!asset) return;
  for (const link of document.querySelectorAll<HTMLAnchorElement>(`[data-download="${kind}"]`)) {
    link.href = asset.browser_download_url;
  }
}

function setText(selector: string, text: string) {
  for (const el of document.querySelectorAll(selector)) el.textContent = text;
}

async function main() {
  // Pages without download buttons (the guides) don't spend a GitHub API
  // request: unauthenticated callers get 60 an hour per IP.
  if (!document.querySelector("[data-download], [data-release-line]")) return;

  const text = clientStrings();
  const tag = intlTag();
  const isWindows = /Windows/i.test(navigator.userAgent);
  const windowsNote = isWindows ? "" : ` ${text.windowsNote}`;

  let release: Release | null;
  try {
    release = await findRelease();
  } catch {
    return;
  }

  if (!release) {
    setText("[data-release-line]", `${text.noRelease}${windowsNote}`);
    setText("[data-release-meta]", text.noReleaseMeta);
    return;
  }

  const setup = release.assets.find((a) => SETUP.test(a.name));
  setLinks("setup", setup);
  setLinks("portable", release.assets.find((a) => PORTABLE.test(a.name)));

  const version = release.tag_name.replace(/^v/, "");
  const channel = release.prerelease ? text.beta : text.stable;
  const date = release.published_at
    ? new Date(release.published_at).toLocaleDateString(tag, { day: "numeric", month: "short", year: "numeric" })
    : "";
  const parts = [`${text.version} ${version}`, channel, setup ? megabytes(setup.size, tag) : "", date].filter(Boolean);
  setText("[data-release-line]", `${parts.join(" · ")}.${windowsNote}`);
  setText("[data-release-meta]", parts.join(" · "));
}

void main();
