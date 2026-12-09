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

## How the app uses the icon

`slipstream-app`'s build script rasterises `slipstream-icon.svg`: it embeds an
`.ico` as the exe's icon resource (window, taskbar, Alt+Tab, Explorer) and
gives the tray a frame per size, which draws a connection badge on it. Edit
the SVG and rebuild; there are no generated files to commit.

The icon's `S` is outlined from Exo 2 ExtraBold Italic, so it draws the same
everywhere. The logos' wordmarks are still live text in Exo 2: convert them to
outlines (for example Inkscape's Path > Object to Path) before the installer
or any renderer without the font uses them.
