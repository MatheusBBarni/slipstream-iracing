// Points the download buttons at the newest published installer.
//
// The release workflow (.github/workflows/release.yml) uploads Velopack
// assets named `Slipstream-<channel>-Setup.exe` and
// `Slipstream-<channel>-Portable.zip`. The newest stable release wins; a beta
// is used only when no stable release has an installer. If GitHub can't be
// reached, the buttons keep pointing at the releases page.
import { REPO } from "../lib/site";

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

function megabytes(bytes: number): string {
  return `${(bytes / 1_048_576).toFixed(1)} MB`;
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
  const isWindows = /Windows/i.test(navigator.userAgent);
  const windowsNote = isWindows ? "" : " Slipstream runs on Windows 10 and 11.";

  let release: Release | null;
  try {
    release = await findRelease();
  } catch {
    return;
  }

  if (!release) {
    setText(
      "[data-release-line]",
      `No version has been published yet. You can build it from the source code today.${windowsNote}`,
    );
    setText("[data-release-meta]", "Not published yet. The button opens the releases page.");
    return;
  }

  const setup = release.assets.find((a) => SETUP.test(a.name));
  setLinks("setup", setup);
  setLinks("portable", release.assets.find((a) => PORTABLE.test(a.name)));

  const version = release.tag_name.replace(/^v/, "");
  const channel = release.prerelease ? "Beta" : "Stable";
  const date = release.published_at
    ? new Date(release.published_at).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" })
    : "";
  const parts = [`Version ${version}`, channel, setup ? megabytes(setup.size) : "", date].filter(Boolean);
  setText("[data-release-line]", `${parts.join(" · ")}.${windowsNote}`);
  setText("[data-release-meta]", parts.join(" · "));
}

void main();
