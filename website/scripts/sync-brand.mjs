// Copies the brand SVGs from assets/brand (the copy docs/brand-guide.md names)
// into public/brand before `dev` and `build`, so the site can't drift from it.
// Cloudflare Pages clones the whole repository, so ../assets is there at build
// time. If it isn't (the site copied on its own), the committed files are kept.
import { copyFile, mkdir } from "node:fs/promises";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

const source = fileURLToPath(new URL("../../assets/brand/", import.meta.url));
const target = fileURLToPath(new URL("../public/brand/", import.meta.url));
const files = ["icon", "logo-dark", "logo-light"];

if (!existsSync(source)) {
  console.warn(`sync-brand: ${source} not found, keeping public/brand as committed`);
  process.exit(0);
}

await mkdir(target, { recursive: true });
for (const name of files) {
  await copyFile(`${source}slipstream-${name}.svg`, `${target}${name}.svg`);
}
console.log(`sync-brand: copied ${files.length} files from assets/brand`);
