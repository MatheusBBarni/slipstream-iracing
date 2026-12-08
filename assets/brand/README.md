# Brand files

The source copies of the Slipstream logo and icon. The app, the installer
and the docs take them from here. See [`docs/brand-guide.md`](../../docs/brand-guide.md)
for how to use them.

| File | Use |
| --- | --- |
| `slipstream-icon.svg` | App, tray and window icon, favicon, avatar |
| `slipstream-logo-dark.svg` | Horizontal lockup on dark backgrounds |
| `slipstream-logo-light.svg` | Horizontal lockup on light backgrounds |

The website serves its own copies from `website/public/`
(`brand/icon.svg`, `brand/logo-*.svg` and `favicon.svg`, which is the icon).
When a file here changes, copy it there too.

## Before the app can use the icon

The `S` and the wordmark are live SVG text set in Exo 2, not outlines. A
browser falls back to Arial without Exo 2, and the app's renderer and the
Windows `.ico` need fixed shapes. Convert the text to outlines (for example
Inkscape's Path > Object to Path) and save over these files before using them
for the tray, the window icon or the installer. The tray currently draws a
generated status dot as a placeholder.
