// Static build for Cloudflare Pages: root directory `website`,
// build command `npm run build`, output directory `dist`.
import { defineConfig } from "astro/config";

export default defineConfig({
  output: "static",
});
