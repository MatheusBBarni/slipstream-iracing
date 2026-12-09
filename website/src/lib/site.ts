// Links used across the site. Download buttons point at the releases page
// until `src/scripts/release.ts` finds a published installer.
export const REPO = "MatheusBBarni/slipstream-iracing";
export const REPO_URL = `https://github.com/${REPO}`;
export const RELEASES_URL = `${REPO_URL}/releases`;
export const ISSUES_URL = `${REPO_URL}/issues`;
export const CHANGELOG_URL = `${REPO_URL}/blob/main/CHANGELOG.md`;
// Locale-free path; pass it through localizePath() before linking.
export const STREAMING_GUIDE_PATH = "/guides/streaming-and-vr";
export const WINGET_COMMAND = "winget install Slipstream.Slipstream";
export const BUILD_COMMANDS = [
  `git clone ${REPO_URL}`,
  "cd slipstream-iracing",
  "cargo run --release -p slipstream-app",
].join("\n");
