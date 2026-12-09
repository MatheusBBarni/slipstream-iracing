# Slipstream — Brand & Design Guide

**Version:** 1.0 concept  
**Product:** Native, GPU-rendered overlay suite for iRacing  
**Brand idea:** Racing information, delivered with precision and almost no overhead.

## 1. Brand foundation

Slipstream is a technical tool for sim racers who want broadcast-grade information without giving up system resources. The identity should feel like a focused motorsport instrument: fast, deliberate, legible and dependable. It should not look like an esports team, a car manufacturer or a generic gaming launcher.

**Brand attributes**
- **Precise:** telemetry and timing are presented clearly, without visual noise.
- **Lightweight:** the visual language is compact and economical, reflecting the product's performance goals.
- **Modular:** each widget is part of one coherent system, but remains independently useful.
- **Broadcast-ready:** hierarchy and contrast work at a glance, including while racing.

**Suggested descriptor:** `iRacing Overlay Suite`  
**Optional product line:** `Native performance. Race-ready information.`

## 2. Logo system

The logo combines an italic wordmark with an aerodynamic `S` symbol and a small violet checkered-grid motif. The `S` suggests airflow and a racing line; the square accents hint at the start/finish grid and telemetry markers.

### Approved variants

The files are in [`assets/brand/`](../assets/brand/).

- `slipstream-logo-dark.svg` — primary lockup for dark backgrounds.
- `slipstream-logo-light.svg` — alternate lockup for light backgrounds.
- `slipstream-icon.svg` — app, tray, favicon and avatar icon.

### Usage rules
- Prefer the horizontal lockup in headers, documentation and release material.
- Use the standalone icon only when the brand name is already clear from context, or when space is constrained.
- Keep clear space around the logo equal to at least the height of the violet square motif.
- Use the icon at 32 px or larger where possible; simplify to the S silhouette alone at very small sizes.
- Do not stretch, rotate, outline, add shadows, or rebuild the checkered motif with unrelated colors.
- Do not place the white logo over a light surface or the dark logo over a dark surface.
- Do not incorporate iRacing, car-maker, team or circuit logos into Slipstream's mark.

## 3. Color palette

| Token | Hex | Role |
|---|---|---|
| `brand.primary` | `#7C3AED` | Primary brand accent, active states, selected controls |
| `brand.accent` | `#A78BFA` | Secondary accent, highlights, secondary telemetry emphasis |
| `surface.base` | `#0B0F14` | Main dark surface and overlay background |
| `text.muted` | `#6B7280` | Secondary labels and supporting information |
| `text.primary` | `#F8FAFC` | Main text, key values and dark-background logo |

### Color application
- Use graphite as the structural foundation and violet as a deliberate signal, not as a background for every component.
- Keep important telemetry values white or near-white; use violet for emphasis, selected state and delta accents.
- Use the muted grey for labels and inactive controls, not for critical values.
- Maintain clear contrast at typical cockpit viewing distance.
- Race flags, incident indicators and fuel warnings must retain familiar semantic colors; never recolor them violet just to match the brand.

## 4. Typography

| Use | Typeface | Recommended treatment |
|---|---|---|
| Wordmark and display headings | Exo 2 | SemiBold/Bold Italic |
| UI, labels and body copy | Inter | Regular/Medium |
| Telemetry values | Inter | Bold, tabular numerals |

Use tabular numerals for lap times, gaps, fuel, RPM and speed so changing values do not cause visual jitter. Keep labels short and consistently aligned. Avoid using the display face for dense body text.

## 5. UI design language

### Surfaces and geometry
- Base surface: `#0B0F14`.
- Widget surface: graphite with enough opacity to separate information from the sim while preserving awareness of the track.
- Borders and separators: subtle neutral grey; reserve violet borders for selected or active widgets.
- Prefer compact rectangular panels and restrained corner radii (approximately 4–8 px).
- Use spacing increments of 4 px; common gaps are 8, 12 and 16 px.
- Avoid large shadows, glass blur, decorative gradients and oversized rounded cards in race overlays.

### Information hierarchy
1. **Primary value:** lap time, delta, fuel remaining, RPM or relative gap.
2. **Context:** label, unit, car/driver, lap or session state.
3. **Supporting detail:** best/last/predicted values, stint information and secondary indicators.

Numbers should be easy to scan before labels. Keep units visible where ambiguity is possible. Align decimal places and use tabular figures for live-updating metrics.

### Widget behavior
- Widgets should share consistent title placement, padding, border treatment and typography.
- Active/selected states use the primary violet; hover states should be subtle and never distract from driving.
- Warning and race-state colors must follow established motorsport meaning.
- Provide a compact mode for dense layouts and a more spacious mode for broadcast layouts.
- Avoid animation that does not communicate a real state change; favor quick, restrained transitions.

## 6. Iconography and data visualization

- Use simple geometric line icons with consistent stroke weight.
- Prefer recognizable metaphors: flag, fuel pump, stopwatch, steering wheel, pedals, track outline and radar.
- Keep icons secondary to the data; do not use emoji in the product interface.
- Track maps should prioritize car position and track legibility over decorative detail.
- RPM bars and delta indicators may use violet as a brand highlight, but shift points and warnings should remain semantically clear.

## 7. Motion and sound

Motion should communicate state, not add spectacle. Use short transitions for focus, selection and panel changes. Avoid pulsing or continuous motion for static data. Audio cues, if introduced later, should be optional and sparse.

## 8. Brand voice

Use concise, factual language. Prefer specific telemetry terminology over marketing adjectives. The brand should sound confident and technical, not loud or boastful.

**Good:** “Fuel to add”, “Best lap”, “Relative gap”, “Replay telemetry”.  
**Avoid:** vague labels such as “Ultimate speed mode” or exaggerated claims such as “The fastest overlay ever”.

## 9. Application examples

- **App and tray:** standalone icon, graphite background, violet active indicator.
- **Settings and layout editor:** Inter typography, restrained violet focus/selection, neutral structure.
- **In-race HUD:** high-contrast values, compact panels, minimal decoration.
- **OBS stream canvas:** broadcast preset can use stronger hierarchy and larger values, while retaining the same widget language.
- **GitHub and documentation:** horizontal logo, graphite/white surfaces, violet links and section markers.

## 10. Non-affiliation notice

Slipstream is an independent project for iRacing. It is not affiliated with or endorsed by iRacing.com Motorsport Simulations. Do not use official iRacing or manufacturer logos or artwork as part of the Slipstream identity.

---

## Design tokens (CSS)

```css
:root {
  --ss-brand-primary: #7C3AED;
  --ss-brand-accent: #A78BFA;
  --ss-surface-base: #0B0F14;
  --ss-text-muted: #6B7280;
  --ss-text-primary: #F8FAFC;

  --ss-space-1: 4px;
  --ss-space-2: 8px;
  --ss-space-3: 12px;
  --ss-space-4: 16px;
  --ss-radius-sm: 4px;
  --ss-radius-md: 8px;
}
```

## Files in this repository

- `assets/brand/slipstream-logo-dark.svg`
- `assets/brand/slipstream-logo-light.svg`
- `assets/brand/slipstream-icon.svg`
- `docs/brand-guide.md` (this file)

The website copies the three SVGs into `website/public/brand/` before each build. Its favicon, `website/public/favicon.svg`, is the icon with the S outlined, because browsers don't load web fonts for favicons.

The brand board and the first mark study that came with this guide are not in the repository.
