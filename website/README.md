# Slipstream website

The download page for Slipstream, built with [Astro](https://astro.build) as a static site and served at <https://slipstream.matheusbbarni.dev> by Cloudflare Workers static assets.

## Develop

Needs Node 22.23.4 or later (`.nvmrc` pins 24).

```bash
cd website
npm install
npm run dev       # http://localhost:4321
npm run build     # static files in website/dist
npm run preview   # serve the build
```

## Deploy on Cloudflare

```bash
npx wrangler login   # once per machine
npm run deploy       # builds, then uploads dist
```

`wrangler.jsonc` names the Worker (`slipstream-website`), the folder to upload and the custom domain.
The domain's zone has to be in the Cloudflare account you log in with: the first deploy creates the DNS record and the certificate.
The site has no Worker script, only static files.

Nothing deploys on a push yet, so run `npm run deploy` after merging a change to the site.
If the domain changes, update `routes` in `wrangler.jsonc` and `site` in `astro.config.mjs` together.

## Downloads

The page never hard-codes a version. On load, `src/scripts/release.ts` asks the GitHub API for the newest release with a `*-Setup.exe` asset, prefers stable over beta, and points every download button at it. The asset names come from the Velopack step in `.github/workflows/release.yml`. If no release exists, or GitHub can't be reached, the buttons open the releases page. Publishing a release needs no change here.

## Languages

English is the default and lives at `/`; Brazilian Portuguese lives under `/pt-br/`. Astro's i18n routing is set in `astro.config.mjs`, and `src/i18n/locales.ts` lists the same locales with path helpers.

- Page copy is in `src/i18n/en.ts` and `src/i18n/pt-br.ts`. The Portuguese file is typed against the English one, so a missing or extra key fails the build.
- Strings the browser scripts need (release line, copy button) are in `src/i18n/client.ts`.
- Long pages such as the streaming guide have one body component per language in `src/components/guides/`.
- Route files in `src/pages/` and `src/pages/pt-br/` are one-line wrappers around `src/components/pages/`.
- The app is English-only, so the Portuguese pages keep widget names, layout names and setting labels in English.
- Keys ending in `Html` are trusted HTML from these files, rendered with `set:html`.

To add a language, add it to both `LOCALES` lists, add a dictionary and a guide body, and add route files under `src/pages/<locale>/`. The pages emit `hreflang` links built from `site` in `astro.config.mjs`.

## Brand

Colours, type and logo follow [`docs/brand-guide.md`](../docs/brand-guide.md). The logo files live in `assets/brand/` at the repository root; `npm run dev` and `npm run build` copy them into `public/brand/` first (`scripts/sync-brand.mjs`), so change them there, not here. The favicon is the icon with its S converted to an outline, because browsers don't load web fonts for favicons: redo the outline if the icon's S changes. Fonts (Exo 2 and Inter) are bundled from Fontsource, so the page loads no third-party font CDN.

Page copy is written for sim racers, not developers: say what Slipstream does for them and avoid naming frameworks. Don't add iRacing, car-maker or circuit logos, and keep the non-affiliation notice in the footer.
