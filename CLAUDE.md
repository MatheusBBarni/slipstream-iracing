# CLAUDE.md

Guidance for Claude Code when working in this repository.

## Project

**Slipstream**: a free, open-source, native Windows overlay suite for iRacing, written in Rust with GPUI (through GPUI Kit). It ports the widget specifications of [irDashies](https://github.com/tariknz/irdashies) (React + Electron, MIT) to a GPU-rendered native stack. Port the specifications, never copy the code.

**Source of truth:** [`docs/inital-prd/PRD — Native iRacing Overlay Suite (Rust + GPUI).md`](docs/inital-prd/PRD%20—%20Native%20iRacing%20Overlay%20Suite%20(Rust%20+%20GPUI).md). Read the relevant PRD section before designing or building anything. Requirement IDs (`PLAT-*`, `EDIT-*`, `NFR-*`, `STR-*`, `VR-*`, `PKG-*`) and widget IDs (`W1`-`W15`) come from it; cite them in commits, PRs and code comments where they apply.

**Visual target:** `reference-hud.png` (an iR DRIVE layout). The PRD's "Reference screenshot mapping" table maps each element to a widget. This image is reference only: never commit it into docs, the README or assets we ship, because it contains a real person and third-party branding.

## Current status

**Pre-alpha. The workspace below exists and builds.** All 15 widgets, the layout editor, profiles, replay, tray, hotkeys and settings window run from source. The stream canvas (STR), the Velopack update check and opt-in crash reports (PKG-02, PKG-07), the release workflow with winget manifests (PKG), the criterion regression gate on pull requests and the nightly soak test (NFR-10) exist too. Not done yet: no release has been published, the release and CI workflows have not run on GitHub, and there are no real `.ibt` fixtures.

M0 spike results are in [`docs/m0-spikes.md`](docs/m0-spikes.md):

1. Transparent, topmost, click-through, never focused: passes (styles read back from a running canvas). Not yet checked over borderless iRacing.
2. pitwall `CarIdx*` arrays and session YAML: passes, through the adapter's own row decoder and raw YAML reads.
3. DWM cost, canvas vs per-widget windows: passes. With the display awake, the canvas costs less than six per-widget windows both in DWM (0.029 vs 0.050 ms per refresh) and app-side (0.14 vs 0.18 ms per frame), about 0.29 ms at 1440p against the 0.5 ms budget.

If a re-run fails, apply the fallback in PRD "Technology decisions". Do not work around a failure silently.

## Architecture rules (non-negotiable)

- **One-way data flow.** `TelemetrySource` adapter → derivation engine → `Arc<RaceSnapshot>` in a `tokio::sync::watch` latest-value channel → GPUI widgets. Slow consumers skip frames and never queue them.
- **Two threads.** The telemetry thread owns the SDK connection and a tokio runtime, and nothing else touches the memory map. The GPUI main thread keeps its own executor. Do not run tokio on the GPUI thread.
- **pitwall stays behind the adapter.** Only `slipstream-telemetry` may import `pitwall` (or `kerb`). Everything else uses the `TelemetrySource` trait. The kerb adapter must keep compiling.
- **All racing logic lives in `slipstream-model`**, a pure crate with no UI. Gaps, standings, fuel, lap and stint models are computed there and tested against `.ibt` fixtures.
- **Widgets are pure views of `(snapshot, settings)`.** They hold no racing state, only render caches such as graph paths, and never compute gaps or fuel themselves.
- **Re-render only on change.** Each widget is notified only when its decimated input changed (`cx.notify()` per entity). Respect the per-consumer update rates in PRD "Update rates per consumer".
- **One transparent canvas window per monitor** hosts all widgets on that monitor (confirmed by the M0 benchmark, `docs/m0-spikes.md`).
- **Read-only and account-safe (NFR-20).** No writes to sim memory or files, no injection, no DLL hooks, no SDK broadcast commands in v1.
- **No network access (NFR-21)** except the opt-out update check and opt-in crash reports. Never log or send driver names or customer IDs (NFR-24).

### Workspace

```
crates/slipstream-app        binary: windows, tray, hotkeys, settings UI
crates/slipstream-telemetry  TelemetrySource trait, pitwall + kerb adapters, replay, mock
crates/slipstream-model      pure racing logic -> RaceSnapshot
crates/slipstream-widgets    GPUI views, one module per widget, settings schemas
crates/slipstream-ddu        tile grid, bindings, sandboxed expression evaluator
crates/slipstream-win        Win32 overlay styles (WS_EX_TOPMOST/LAYERED/TRANSPARENT/NOACTIVATE/TOOLWINDOW), monitor/DPI
crates/slipstream-config     serde + TOML in %APPDATA%\Slipstream, versioned schema, migrations
apps/gallery                 widget gallery (Storybook equivalent)
tools/ibt-anonymise          strips names/IDs from .ibt session YAML before commit
tools/dwm-spike              M0 benchmark: one canvas vs one window per widget
tools/soak                   NFR-10 soak: hours of mock or .ibt races through every widget
fixtures/                    anonymised .ibt files, each with a short README
assets/brand/                Slipstream logo and icon (source copies; the website keeps its own in website/public)
```

Keep platform-specific code in `slipstream-win` behind `cfg(windows)`. Every other crate must build and test on macOS and Linux (replay mode).

## Stack

| Concern | Choice |
| --- | --- |
| UI | GPUI Kit (crate `gpui-kit`), **version pinned**. GPUI is `use gpui_kit::*;`. Do not add a separate `gpui` dependency or a GPUI fork. |
| Telemetry | `pitwall` (async, tokio) behind `TelemetrySource`; `kerb` fallback |
| Session YAML | `serde_yaml_ng` typed structs |
| Tray / hotkeys | `tray-icon`, `global-hotkey` |
| Config | `serde` + TOML |
| Logging | `tracing` + rolling file appender |
| Tests | `cargo test`, `proptest`, `insta`, `criterion`, GPUI Kit UI integration tests |
| Licences | Slipstream is MIT OR Apache-2.0. `cargo-deny` blocks GPL/AGPL. |

## Skills to use

Project skills are installed in `.claude/skills/` and locked in `skills-lock.json`. Load them before the matching work:

- **`gpui-kit`**: before any GPUI or GPUI Kit code. Read its Coding Guides (`references/coding-guides.md`) before architecture, state ownership, public API, naming or testing decisions. Its `references/gpui/*.md` cover actions, async, context, elements, entities, events, focus, globals, layout and style, ElementId and tests. **Never invent a GPUI API.** Check the real signature in the source or docs.
- **`gpui-kit-design-guides`**: before designing or changing any screen, widget look, layout, colour, density or interface copy (settings window, edit mode, widgets).
- **`rust-best-practices`**: when writing or reviewing Rust.
- **`rust-async-patterns`**: for the tokio telemetry thread, channels and the pitwall adapter.
- **`create-readme`**: when regenerating `README.md`.

## Coding conventions

- No `unwrap()`/`expect()`/`panic!` outside tests. Every SDK read is fallible and typed (NFR-12). Use `thiserror` in library crates and `anyhow` only in `slipstream-app`.
- A panic in one widget is caught at the widget boundary, logged, and shown as an error state. The app keeps running (NFR-11).
- Safety signals (radar, flags, pit limiter) are never smoothed. Displayed gaps use an EMA with a 200 ms time constant.
- Tiles or values the current car does not publish show `--` with a dimmed border, never a wrong value.
- Colour is never the only signal (NFR-30).
- Hot paths: graphs render as one path per series, text that changes every frame uses tabular figures and pre-shaped glyph runs, and Standings and Relative use virtualised lists.
- Prefer `#[expect(clippy::...)]` with a reason over `#[allow]`.

## Testing

- Algorithms get unit tests, `proptest` properties (relative ordering never flickers at S/F, fuel to add stays within tank limits, the evaluator never panics) and `insta` golden snapshots of `RaceSnapshot` at fixture timestamps.
- Widgets get GPUI view tests and UI integration tests. Visual checks go through `apps/gallery`.
- Performance budgets (NFR-01 to NFR-08) are enforced with `criterion`. CI fails a pull request on a regression over 10% (`tools/bench-gate.sh`). The nightly `soak` workflow covers NFR-10.
- Never commit an `.ibt` file that has not been run through `ibt-anonymise`.

Commands:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features
cargo run -p slipstream-app -- --mock
cargo deny check
cargo run -p gallery
cargo bench
cargo run --release -p soak -- --hours 10
```

## Legal and assets

- Never ship iRacing art, logos, liveries, sim-exported track maps or car-manufacturer logos. Manufacturers appear as short text badges (e.g. `MZD`), and users can install their own icon packs.
- Text says "for iRacing" and "not affiliated with or endorsed by iRacing.com".
- If any irDashies data file is copied (shift points, track data), include its MIT notice and check the upstream sources it cites.

## Environment

The primary development machine is Windows 11 (PowerShell). Live overlay behaviour can only be verified on Windows with iRacing in borderless mode. Everything else must work in replay mode on any OS.
