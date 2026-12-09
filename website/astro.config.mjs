// Static build for Cloudflare Workers static assets: `npm run deploy` builds
// `dist` and uploads it (see wrangler.jsonc).
import { defineConfig } from "astro/config";

export default defineConfig({
  // The production domain. Keep in step with `routes` in wrangler.jsonc.
  site: "https://slipstream.matheusbbarni.dev",
  output: "static",
  // English lives at the root, Brazilian Portuguese under /pt-br/.
  // Keep in step with src/i18n/locales.ts.
  i18n: {
    defaultLocale: "en",
    locales: ["en", "pt-br"],
    routing: { prefixDefaultLocale: false },
  },
});
