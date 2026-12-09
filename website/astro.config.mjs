// Static build for Cloudflare Pages: root directory `website`,
// build command `npm run build`, output directory `dist`.
import { defineConfig } from "astro/config";

export default defineConfig({
  output: "static",
  // English lives at the root, Brazilian Portuguese under /pt-br/.
  // Keep in step with src/i18n/locales.ts.
  i18n: {
    defaultLocale: "en",
    locales: ["en", "pt-br"],
    routing: { prefixDefaultLocale: false },
  },
});
