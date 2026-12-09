<div align="center">

# Slipstream

**A native, GPU-rendered overlay suite for iRacing. Broadcast-grade HUD, near-zero FPS cost.**

![Status: pre-alpha](https://img.shields.io/badge/status-pre--alpha-orange)
![Platform: Windows](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-blue)
![Rust](https://img.shields.io/badge/built%20with-Rust%20%2B%20GPUI-dea584)
![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-green)

[Overview](#overview) • [Features](#features) • [How it works](#how-it-works) • [Development](#development) • [Roadmap](#roadmap) • [Credits](#credits)

</div>

> [!IMPORTANT]
> Slipstream is **pre-alpha** and runs from source only. The workspace has all 15 widgets, the layout editor, profiles, replay and the tray app, driven by live iRacing, an `.ibt` file or a built-in mock sim. It also has a stream canvas for OBS, an opt-out update check and opt-in crash reports. The Velopack installer and release workflow are written but no release has been published yet, and live behaviour over iRacing still needs testing. The [product requirements document](docs/inital-prd/PRD%20—%20Native%20iRacing%20Overlay%20Suite%20(Rust%20+%20GPUI).md) is the source of truth, and [the M0 spike results](docs/m0-spikes.md) record what has been measured so far.

## Overview

Slipstream is a free, open-source overlay suite for iRacing. It draws the HUD sim racers expect (lap timer, standings, relative, track map, a composable dashboard, radar bars) in transparent, click-through windows on top of the sim.

Most free overlays are built on Electron or WebView, so each one ships a Chromium runtime and costs RAM, CPU and GPU time on the machine that runs the sim. Paid tools work well but lock features behind a price or a subscription. Slipstream is written in Rust and rendered on the GPU with [GPUI](https://www.gpui.rs/) via [GPUI Kit](https://gpui-kit.com). It has no browser runtime, and its performance goals have numbers you can measure:

| Budget | Target |
| --- | --- |
| Sim FPS impact (Broadcast preset) | ≤ 1% average, ≤ 2% on 1% lows |
| CPU, whole app | ≤ 1% of total CPU |
| Memory (working set) | ≤ 150 MB |
| GPU time per frame, all overlays | ≤ 0.5 ms at 1440p |
| Telemetry-to-pixel latency | ≤ 1 frame at 60 Hz (p95) |

> [!NOTE]
> Slipstream only reads the official iRacing SDK telemetry, read-only. It does not inject into the sim, hook DLLs, or modify game files.

## Features

Planned for v1:

- **Lap Timer**: current, best, last and predicted laps, live delta, stint time and laps, tyre sets.
- **Standings**: multi-class standings with licence, iRating, gaps, intervals, lap-down badges and pit status.
- **Relative**: the cars around you on track, colour-coded for lapping and lapped cars.
- **DDU composer**: build your own driver display from tiles bound to telemetry, derived metrics or small expressions, with colour rules.
- **Input Trace, Tachometer and shift lights**: pedal and steering trace, RPM bar with car-specific shift points.
- **Fuel Calculator**: per-lap use from clean laps, laps and time of fuel left, fuel to add, pit window.
- **Radar Bars**: a side indicator when a car is alongside.
- **Session Header, Track Map, Flags, Pitlane Helper, Weather, Garage Cover, Telemetry Inspector.**
- **Layout editor**: drag, resize, snap and theme widgets in an edit mode, with no code. Includes three presets: Broadcast, Minimal and Endurance.
- **Profiles**: separate layouts per session type and per car, switched automatically or by hotkey, and shared as one `.slip.toml` file.
- **Replay mode**: play any `.ibt` telemetry file with play, pause, seek and speed controls. All widgets behave as they do live.
- **Streaming**: an optional stream canvas window for OBS capture, which can show a different profile from the driver's screen.

The full widget catalog, with data sources and acceptance criteria, is in the [PRD](docs/inital-prd/PRD%20—%20Native%20iRacing%20Overlay%20Suite%20(Rust%20+%20GPUI).md#functional-requirements-widget-catalog).

## How it works

iRacing publishes live telemetry and session data to a Windows memory-mapped file through its official SDK. Slipstream reads that file on a background thread and turns each frame into one immutable `RaceSnapshot` (gaps, standings, fuel, lap model). GPUI widgets render from that snapshot.

```
iRacing SDK / .ibt file
        │  (read-only)
        ▼
 TelemetrySource adapter ──► derivation engine ──► Arc<RaceSnapshot> (latest-value channel)
   [telemetry thread, tokio]                                   │
                                                               ▼
                                  GPUI main thread: one transparent canvas per monitor
                                  widgets = pure views of (snapshot, settings)
```

- **Telemetry:** [pitwall](https://docs.rs/crate/pitwall/latest) behind an internal `TelemetrySource` trait, with [kerb](https://github.com/mvoof/kerb) kept compiling as a fallback adapter.
- **UI:** [GPUI Kit](https://gpui-kit.com) at a pinned version, so the whole app uses one GPUI version.
- **Overlay windows:** a small Win32 crate makes each window topmost, click-through, unfocusable and hidden from the taskbar.

## Development

Slipstream is designed so contributors do not need iRacing, or even Windows. Every algorithm and widget can be developed and tested against recorded `.ibt` files on macOS and Linux.

### Prerequisites

- [Rust](https://rustup.rs/) (stable toolchain)
- Windows 10 22H2 or Windows 11 for live overlays. macOS or Linux works for replay mode.
- An `.ibt` telemetry file. The repository will ship anonymised fixtures in `fixtures/`.

### Workspace

```
crates/
  slipstream-app/        binary: windows, tray, hotkeys, settings UI
  slipstream-telemetry/  TelemetrySource trait, pitwall + kerb adapters, replay, mock
  slipstream-model/      pure racing logic -> RaceSnapshot
  slipstream-widgets/    GPUI views, one module per widget
  slipstream-ddu/        tile grid, bindings, expression evaluator
  slipstream-win/        Win32 overlay styles, monitor/DPI helpers
  slipstream-config/     serde types, migrations, profiles, import/export
apps/gallery/            widget gallery for development
tools/ibt-anonymise/     strips driver names and IDs from .ibt fixtures
tools/dwm-spike/         M0 benchmark: one canvas vs one window per widget
tools/soak/              NFR-10 soak test: hours of races through every widget
fixtures/                anonymised .ibt recordings
```

### Commands

```bash
cargo test --workspace                     # unit, property and golden-snapshot tests
cargo run -p gallery                       # browse every widget and preset with sample data
cargo run -p slipstream-app -- --mock      # the overlay app, driven by the mock sim
cargo run -p slipstream-app -- --replay session.ibt
cargo bench                                # derivation engine and decode budgets
cargo run --release -p soak -- --hours 10  # soak test: crashes and heap growth (NFR-10)
```

The app also takes `--edit` (start in the layout editor), `--minimised` (start in the tray) and `--safe-mode` (all widgets off, default theme). Settings, profiles and logs live in `%APPDATA%\Slipstream`. Streaming and VR setup is in [docs/streaming-and-vr.md](docs/streaming-and-vr.md).

Before a pull request, run:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo deny check
```

`default-members` leaves out the GPUI crates, so a plain `cargo test` builds quickly on any OS. Pass `--workspace` to include them.

## Roadmap

About 17 weeks to v1.0, in five milestones:

| Milestone | Goal |
| --- | --- |
| **M0 Spikes** | Prove a GPUI Kit window can be transparent, topmost, click-through and never take focus. Confirm pitwall exposes the `CarIdx*` arrays and session YAML. Measure the DWM cost of a full-screen canvas. |
| **M1 Foundation** | End-to-end telemetry, model and canvas. Lap Timer, Input Trace, Tachometer, Radar Bars. Replay on macOS. |
| **M2 Race data** | Relative, Standings, Session Header, fuel model and default DDU meet accuracy targets (alpha). |
| **M3 Editor** | Layout editor, DDU composer, profiles, presets, Track Map, Flags. |
| **M4 Beta** | Signed installer with delta updates, closed beta, all performance budgets met (1.0 gate). |

Out of scope for v1: other sims, native VR rendering (VR works through OpenKneeboard window capture), browser-source output, and features that need the iRacing Data API.

## Credits

- [irDashies](https://github.com/tariknz/irdashies) (MIT) is the functional reference. Slipstream ports its widget specifications and settings model, not its code.
- [pitwall](https://docs.rs/crate/pitwall/latest) and [kerb](https://github.com/mvoof/kerb) for iRacing telemetry in Rust.
- [GPUI Kit](https://gpui-kit.com) by Longbridge and [GPUI](https://www.gpui.rs/) by Zed Industries.

> [!CAUTION]
> Slipstream is built for iRacing and is not affiliated with or endorsed by iRacing.com Motorsport Simulations. It ships no iRacing or manufacturer logos or artwork.
