# Slipstream website

The download page for Slipstream, built with [Astro](https://astro.build) as a static site and hosted on Cloudflare Pages.

## Develop

Needs Node 22.23.4 or later (`.nvmrc` pins 24).

```bash
cd website
npm install
npm run dev       # http://localhost:4321
npm run build     # static files in website/dist
npm run preview   # serve the build
```

## Deploy on Cloudflare Pages

Connect the GitHub repository in Cloudflare Pages with these build settings:

| Setting | Value |
| --- | --- |
| Framework preset | Astro |
| Root directory | `website` |
| Build command | `npm run build` |
| Build output directory | `dist` |
| Environment variable | `NODE_VERSION` = `24` |

Cloudflare then publishes `main` and builds a preview for every pull request. To skip builds for changes outside the site, set **Build watch paths** to include `website/*`.

## Downloads

The page never hard-codes a version. On load, `src/scripts/release.ts` asks the GitHub API for the newest release with a `*-Setup.exe` asset, prefers stable over beta, and points every download button at it. The asset names come from the Velopack step in `.github/workflows/release.yml`. If no release exists, or GitHub can't be reached, the buttons open the releases page. Publishing a release needs no change here.

## Brand

Colours, type and logo follow [`docs/brand-guide.md`](../docs/brand-guide.md). The logo files are in `public/brand/`. Fonts (Exo 2 and Inter) are bundled from Fontsource, so the page loads no third-party font CDN.

Page copy is written for sim racers, not developers: say what Slipstream does for them and avoid naming frameworks. Don't add iRacing, car-maker or circuit logos, and keep the non-affiliation notice in the footer.
