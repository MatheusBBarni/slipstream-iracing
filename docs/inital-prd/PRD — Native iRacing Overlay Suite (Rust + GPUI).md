# PRD — Native iRacing Overlay Suite (Rust + GPUI)

Dec 7, 2026 · @Matheus

## Overview

We will build **Slipstream**: a free, open-source, native Windows overlay suite for iRacing, written in Rust with GPUI. It lets drivers compose a broadcast-grade HUD like the reference screenshot (lap timer, standings, relative, track map, DDU dashboard, radar) from configurable widgets.

The product ports the proven feature set of the open-source [irDashies](https://github.com/tariknz/irdashies) (React + Electron, MIT) to a native GPU-rendered stack. We keep its product decisions and replace its runtime.

### Problem

- Paid tools (iR DRIVE at 25 EUR lifetime, RaceLab, iOverlay Pro) gate features or require subscriptions.
- Free open-source tools are mostly Electron/WebView based. Each overlay ships a Chromium runtime, which costs RAM, CPU and GPU time on the same machine that runs the sim.
- Sim racers care about every frame. An overlay that costs 2-5 FPS or adds stutter is a reason to uninstall.

### Vision

A HUD that costs near zero performance, looks as good as commercial tools, and lets any user build their own layout without code. Open source so the community can add widgets.

### How it works, in one paragraph

iRacing publishes live telemetry and session data to a Windows memory-mapped file (`Local\IRSDKMemMapFileName`) through its official SDK. Slipstream reads that file read-only on a background thread, derives racing state (gaps, standings, fuel), and renders widgets in transparent, always-on-top, click-through windows drawn by GPUI. No game files are modified and nothing is injected into the sim process.

## Goals and non-goals

v1 ships the reference-screenshot HUD, fully configurable, at under 1% of one CPU core and under 150 MB RAM.

### Goals (v1)

1. **Parity with the reference HUD.** Every element in the reference screenshot that comes from an overlay has a widget (see Reference baseline).
2. **Native performance.** GPU-rendered, no WebView, no Chromium. Measurable budgets in Non-functional requirements.
3. **Build-your-own layout.** Users drag, resize, theme and toggle widgets in an in-app edit mode, and compose a custom DDU from telemetry tiles. No code needed.
4. **Profiles.** Separate layouts per session type (race, qualify, practice) and per car, switchable by hotkey.
5. **Zero-risk to the account.** Read-only SDK access. No memory writes, no DLL injection, no game file edits.
6. **Developer-friendly.** Full development and testing on macOS/Linux via `.ibt` replay, so contributors do not need iRacing running.
7. **Open source.** MIT/Apache-2.0 dual license, public roadmap, contributor docs.

### Non-goals (v1)

- Other sims (ACC, LMU, AC Evo). The telemetry layer is abstracted so they can come later.
- VR rendering inside the headset. v1 documents the OpenKneeboard window-capture path only.
- Browser-source overlays for OBS. v1 supports OBS window capture; a web/NDI output is a later phase.
- iRacing Data API features (iRating history, results, series schedules). These need OAuth client IDs, which iRacing has paused.
- Setup editing, car control, pit commands sent to the sim (the SDK broadcast API). Out of scope for v1.
- Cloud accounts, telemetry upload, social features.
- Mobile companion app.

## Target users and personas

The primary user is a competitive iRacing driver on a single or triple monitor setup who wants commercial-grade info with no FPS cost.

| Persona | Setup | Needs | Top widgets |
| --- | --- | --- | --- |
| Competitive driver | 1 or 3 monitors, borderless window, 120+ FPS | Relative, fuel strategy, delta, radar. Minimal clutter. Zero stutter. | Relative, DDU, Lap timer, Radar |
| Streamer / content creator | Single monitor + OBS, webcam | Broadcast look, standings with licenses and iRating, setup screen hiding | Standings, Session header, Track map, Input trace |
| Endurance / team driver | Long stints, driver swaps | Fuel and pit window, stint timer, tyre sets, incident count | Fuel calculator, Lap timer (stint), Pit helper |
| Rookie | Learning racecraft | Simple presets, readable defaults, spotter cues | Relative, Radar, Flags |
| Contributor (developer) | macOS, Linux or Windows, often no iRacing running | Clear architecture, replay fixtures, widget template | Widget SDK, `.ibt` replay, gallery |

### Key user stories

- As a driver, I enable the overlay once and it appears automatically when I get in the car, and hides in menus and the garage.
- As a driver, I see who is around me on track and the gap to each car, updated at least 10 times per second.
- As a driver, I know how many laps of fuel I have and how much to add at the next stop.
- As a streamer, I drag widgets to where my camera layout needs them, and switch to a "stream" profile with a hotkey.
- As any user, I build my own DDU by picking tiles (Fuel/Lap, TC, ABS, Brake bias...) and their colors.
- As a contributor, I run the app on my Mac against a recorded `.ibt` file and see every widget move.

## Reference baseline

irDashies is the functional reference. Slipstream ports its widget behaviour and settings model to Rust, and the reference screenshot (an iR DRIVE layout) defines the v1 visual target.

### Why irDashies

| Criterion | irDashies |
| --- | --- |
| License | MIT: behaviour and specs can be ported with attribution |
| Community | 256 stars, 86 forks, active releases (v3.x) |
| Scope | \~25 widgets: input trace, tachometer, standings, relative, track map, fuel, blind spot, pit helper, lap timer, sector delta, flags, weather and more |
| Architecture we keep | Strict split: telemetry backend vs UI, shared types, communication over a message boundary |
| Dev experience we keep | Mock SDK for macOS, widget gallery (Storybook), unit tests |
| Settings we keep | Profiles with cloning and import/export, key bindings, themes, autostart, tray, always on top |

We port **specifications, not code**: each irDashies widget becomes a spec in this PRD (fields, settings, edge cases), then a GPUI view. The project README credits irDashies and links to it.

### Reference screenshot mapping

The table maps each element of the reference screenshot to a Slipstream widget. Priorities: P0 = v1 must-have, P1 = v1 should-have, P2 = after v1.

| # | Screen area | What it shows | Slipstream widget | irDashies equivalent | Priority |
| --- | --- | --- | --- | --- | --- |
| 1 | Top-left | Current lap time, live delta (+0.166), best (purple when session best), last, predicted, stint time; laps total and laps in stint; tyre set and lap counter | Lap Timer | Lap Timer + Sector Delta | P0 |
| 2 | Top-centre bar | Air/track temps (21/31 C), session elapsed, session type, sim time of day, incidents (0x), session fastest lap with driver and time | Session Header | Information Bar | P0 |
| 3 | Left | Track outline, every car as a numbered dot by position, player in accent colour, start/finish marker | Track Map | Track Map | P1 |
| 4 | Bottom-left | Header (session, elapsed, clock, incidents, class, temps). Rows: position, driver, lap-down badge (L1/L2) with gap, car brand, licence class + SR, iRating, car number, pit/status flag, interval. Player row highlighted | Standings | Standings | P0 |
| 5 | Bottom-centre | Pedal trace graph, pedal bars, steering icon, speed, RPM bar with shift lights, big gear, DDU tiles: Fuel/Lap, Fuel, Laps Left, Fuel Left (time), MAP, TC2, TC, ABS, BB, custom tile | DDU (composable) + Input Trace + Tachometer | Tachometer + Input Trace + Fuel Calculator | P0 |
| 6 | Centre | Yellow side bars when a car is alongside | Radar Bars (blind spot) | Blind Spot Monitor | P0 |
| 7 | Top-right | FPS and network graph | Not built: iRacing native display | n/a | n/a |
| 8 | Bottom-right | Lap timing box | Not built: iRacing native black box. Covered by Lap Timer and Relative | n/a | n/a |
| 9 | Webcam | Streamer camera | Not built: OBS source | n/a | n/a |

### irDashies widgets beyond the screenshot

| Widget | Priority | Note |
| --- | --- | --- |
| Relative | P0 | Not in the screenshot but the most used overlay in iRacing |
| Fuel Calculator (full) | P0 | Pit window, fuel to add, history |
| Flags | P1 | LED-style, priority handling |
| Pitlane Helper | P1 | Speed limit, box distance, limiter alert |
| Weather / Wind | P1 | Temps, wetness, wind compass |
| Garage Cover | P1 | Streamer: hide setup screen |
| Telemetry Inspector | P1 | Developer and power-user tool |
| Faster Cars From Behind, Slow Car Ahead, Battle, Rejoin Indicator, Corner Name | P2 | Port after v1 |
| Twitch Chat, Heart Rate, Setup Comparison, The Gantry | Out of scope v1 | Web-dependent or separate product surface |

The reference screenshot follows.

&#91;image: Reference HUD: lap timer top-left, session header top-centre, track map left, standings bottom-left, DDU bottom-centre, radar bars centre\]

## Technology decisions

Stack: **pitwall** for telemetry (behind our own trait, with **kerb** as the fallback adapter), **GPUI Kit** as the UI layer on its pinned GPUI release, and a small in-house Win32 crate for overlay window behaviour.

### Telemetry crate

| Crate | Latest release | Docs coverage | Live (Windows) | `.ibt` replay | API style | Main risk |
| --- | --- | --- | --- | --- | --- | --- |
| [pitwall](https://docs.rs/crate/pitwall/latest) | 0.1.0, 2025-10-31 | 80.6% | Yes | Yes, any OS | Async streams (tokio), derive macro for typed frames, rate control (`UpdateRate::Max(30)`) | One release, one maintainer |
| [kerb](https://github.com/mvoof/kerb) | 0.4.0, 2026-09-19 | 71.1% | Yes (iRacing, AC Evo, LMU) | Not documented | Sync `read_frame(ms)`, \~330 typed fields, parsed session YAML, broadcast commands | 1 star, connection is not `Send`, no built-in reconnect |
| [iracing](https://docs.rs/iracing) | 0.4.1 | 24.9% | Yes | No | Blocking client, session and setup files | Thin docs, older |
| [iracing-telem](https://docs.rs/iracing-telem) | 0.2.1 | n/a | Yes | No | Near 1:1 port of the C++ SDK, mostly `unsafe` | Low-level, older |

**Decision: pitwall.** It has the best documentation coverage, a typed derive API that fits a widget-per-struct model, and cross-platform `.ibt` replay, which lets contributors develop on macOS or Linux. Its author reports 320 ns per live frame.

No Rust iRacing crate has a real contributor base. So the app never imports pitwall directly outside one adapter: everything goes through a `TelemetrySource` trait (see Architecture). A kerb adapter is kept compiling in CI as the fallback, and it is also the path to other sims later.

Spike items (M0): confirm pitwall exposes `CarIdx*` arrays (64-car vectors) and the full session YAML (`DriverInfo`, `SessionInfo.Sessions[].ResultsPositions`). If anything is missing, contribute upstream first, vendor a fork second.

### UI framework

| Option | Status | Fit |
| --- | --- | --- |
| Official `gpui` on crates.io | 0.2.2; lags the source Zed uses. Zed is moving GPUI to its own repository with a new release promised in weeks (announced Nov 2026) | Target for later; not ready to build on today |
| [GPUI Kit](https://gpui-kit.com) (Longbridge, ex gpui-component) | v0.12.0, 18.7k stars, 1.2k forks, Apache-2.0, Windows/macOS/Linux | 75+ components incl. virtualised Table/DataTable and charts, themes, UI integration tests; pins a matching GPUI so there is one type universe |
| fc-gpui / adabraka-gpui forks | Single-maintainer forks; fc-gpui 0.13 docs build failed | Have overlay + click-through built in, but each is its own GPUI type universe, incompatible with GPUI Kit |

**Decision: GPUI Kit, version pinned.** It is the best-documented and most-used GPUI distribution, and its Table and chart components cover Standings, Relative and the input trace. Re-evaluate when the official standalone GPUI ships; GPUI Kit is expected to follow it.

### Overlay window behaviour

GPUI already supports transparent windows (`WindowBackgroundAppearance::Transparent`), and per-pixel composited transparency on Windows landed upstream in 2025. What it lacks is overlay behaviour.

**Decision: an in-house crate `slipstream-win`** that takes each GPUI window's native `HWND` and applies extended styles:

- `WS_EX_TOPMOST`: stays above the borderless sim window.
- `WS_EX_LAYERED | WS_EX_TRANSPARENT`: click-through when the layout is locked; removed in edit mode.
- `WS_EX_NOACTIVATE`: never steals focus from the sim (focus loss can drop inputs).
- `WS_EX_TOOLWINDOW`: no taskbar or Alt-Tab entry.

Tray icon and global hotkeys use the maintained `tray-icon` and `global-hotkey` crates rather than a GPUI fork. Fallback if `HWND` access proves impossible on the pinned GPUI: switch the window layer to fc-gpui and drop GPUI Kit components we cannot port.

### Window model

**One transparent full-display canvas window per monitor**, hosting all widgets on that monitor (the irDashies model), not one OS window per widget. Reasons: one swapchain per monitor instead of \~10, layout editing happens inside one canvas, and z-order is handled once. Canvas windows are destroyed when a monitor has no enabled widgets. The M0 spike measures DWM composition cost of a full-screen transparent window against per-widget windows and confirms or reverses this.

### Other building blocks

| Need | Choice |
| --- | --- |
| Async runtime for telemetry | tokio on a dedicated thread (pitwall requires it); GPUI keeps its own executor |
| Config | `serde` + TOML files in `%APPDATA%\Slipstream`, versioned schema with migrations |
| Logging | `tracing` + rolling file appender; log export button |
| Session YAML | `serde_yaml_ng` typed structs (shared with pitwall) |
| Fonts | Bundled Inter + a tabular-numbers mono font for timing |
| Installer and updates | See Packaging |

## Architecture

Telemetry moves in one direction: an adapter reads the live sim or an `.ibt` file, the derivation engine builds one immutable `RaceSnapshot`, and GPUI widgets only read it. Config, tray/hotkeys and the Win32 crate act on the app from the side. The crate layout is in Packaging.

&#91;embedded content: Runtime architecture · 2 threads, 1 snapshot channel\]

### Threading rules

- The telemetry thread owns the SDK connection and the tokio runtime; nothing else touches the memory map.
- The derivation engine runs on the telemetry thread right after each frame and publishes `Arc<RaceSnapshot>` into a latest-value channel.
- The GPUI main thread awaits the channel, swaps the snapshot into the App state entity, and notifies only widgets whose decimated inputs changed.
- Widgets are pure views of `(snapshot, settings)`. They hold no racing state of their own, except render caches such as graph paths.

## Functional requirements: overlay platform

The platform shows the right widgets at the right time, never takes focus or clicks from the sim, and makes every widget movable and configurable without restarting.

### Visibility and sim state

| ID | Requirement | Acceptance criteria | Priority |
| --- | --- | --- | --- |
| PLAT-01 | Detect iRacing start/stop and connect automatically | Connects within 2 s of telemetry appearing; reconnects after a sim restart without user action | P0 |
| PLAT-02 | Show overlays only when relevant | Default: visible when `IsOnTrack` or spectating; hidden in menus, loading screens and (configurable) the garage. Per-widget override: always / on track / in garage / never | P0 |
| PLAT-03 | Per-session-type visibility | Each widget has toggles for Race, Lone Qualify, Open Qualify, Practice, Offline Testing (as irDashies) | P0 |
| PLAT-04 | Connection status | Tray icon colour and a status line in Settings: Waiting for iRacing / Connected / Replay | P0 |
| PLAT-05 | Exclusive full-screen warning | If the sim window is exclusive full screen, show a one-time notice to switch to borderless | P1 |

### Windows and input

| ID | Requirement | Acceptance criteria | Priority |
| --- | --- | --- | --- |
| PLAT-10 | Transparent, always-on-top canvas per monitor | Widgets render above the borderless sim on every monitor that hosts at least one enabled widget | P0 |
| PLAT-11 | Click-through when locked | In locked mode, mouse and keyboard input reaches the sim with no exceptions; the sim keeps focus | P0 |
| PLAT-12 | Edit mode | Hotkey or tray toggles edit mode: canvas becomes interactive, widgets show outlines and handles, a toolbar appears | P0 |
| PLAT-13 | Multi-monitor and DPI | Positions stored per monitor (by device id + resolution) and in logical pixels; correct at 100-200% scaling and on triple screens | P0 |
| PLAT-14 | Never steal focus | No overlay window ever becomes the foreground window while locked | P0 |
| PLAT-15 | Recover layout | If a saved monitor is missing, widgets move to the primary monitor, keeping relative position | P1 |

### Profiles and settings

| ID | Requirement | Acceptance criteria | Priority |
| --- | --- | --- | --- |
| PLAT-20 | Profiles | Create, clone, rename, delete, import/export (single `.toml` file) | P0 |
| PLAT-21 | Auto-switch rules | Optional rules pick a profile by session type, car or car class (e.g. Race + MX-5 Cup → "Sprint") | P1 |
| PLAT-22 | Hot reload | Any setting change applies live, no restart, in under 100 ms | P0 |
| PLAT-23 | Settings window | A normal (non-overlay) GPUI window with sections: General, Profiles, Widgets, Theme, Hotkeys, Advanced | P0 |
| PLAT-24 | Global theme | Font scale, background opacity, corner radius, accent colour, player highlight colour, friend highlight colour, light/dark text | P0 |
| PLAT-25 | Units | Metric or imperial for speed, fuel, temperature; per-user, overridable per widget | P0 |
| PLAT-26 | Config safety | Schema-versioned config, automatic migration, last 5 versions backed up | P1 |

### Hotkeys, tray and lifecycle

| ID | Requirement | Acceptance criteria | Priority |
| --- | --- | --- | --- |
| PLAT-30 | Global hotkeys | Defaults: toggle all overlays, toggle edit mode, cycle profile, toggle each widget. All rebindable; keyboard combos in v1, wheel/controller buttons in P1 | P0 |
| PLAT-31 | Tray menu | Show/hide all, edit mode, profile picker, settings, open logs, quit | P0 |
| PLAT-32 | Lifecycle | Single instance; autostart with Windows (opt-in); start minimised; close to tray | P0 |
| PLAT-33 | Safe mode | Launch flag and tray item that starts with all widgets off and default theme | P1 |
| PLAT-34 | Replay mode | Open an `.ibt` file from Settings and play it with play/pause/seek/speed (0.5x-8x); all widgets behave as live | P0 |

## Functional requirements: widget catalog

Each widget below has a spec: what it shows, its settings, its data sources and the checks that prove it works. All widgets share common settings: enabled, position and size, scale, background opacity, per-session-type visibility, and update rate.

### W1 Lap Timer (P0)

- **Shows:** current lap time; live delta with colour (green faster, red slower) against a selectable reference (personal best, session best, last lap, optimal); best lap (purple when it is the session best overall), last lap, predicted lap; stint time; laps completed total and in this stint; tyre set counter.
- **Settings:** delta reference; which rows to show; delta bar (horizontal bar under the time) on/off; decimals (2 or 3).
- **Data:** `LapCurrentLapTime`, `LapBestLapTime`, `LapLastLapTime`, `LapDeltaToBestLap` (+ `_OK`), `LapDeltaToSessionBestLap`, `LapDeltaToOptimalLap`, `LapCompleted`, `OnPitRoad` (stint reset), `CarIdxBestLapTime` (session best).
- **Acceptance:** predicted lap = best lap + live delta and matches iRacing's own delta within 0.05 s; stint counter resets when the car leaves the pit box; values freeze (not blank) when `_OK` is false.

### W2 Session Header (P0)

- **Shows:** air / track temperature, session elapsed or remaining time (or laps remaining), session type, sim time of day, own incident count, session fastest lap (driver, car brand, time).
- **Settings:** item order, show/hide each item, elapsed vs remaining.
- **Data:** `AirTemp`, `TrackTempCrew`, `SessionTime`, `SessionTimeRemain`, `SessionLapsRemainEx`, `SessionNum` + YAML `SessionInfo.Sessions[].SessionType`, `SessionTimeOfDay`, `PlayerCarMyIncidentCount`, fastest lap from YAML results or computed from `CarIdxBestLapTime`.
- **Acceptance:** fastest lap updates within 1 s of a new session best; incident count matches the sim's black box.

### W3 Standings (P0)

- **Shows:** header (session, elapsed, local clock, incidents, class name, temps); one row per car: position (class colour), driver name, lap-down badge (L1, L2...) or gap to leader, car brand mark, licence class + safety rating, iRating (e.g. 1.2k), car number, pit / out-lap status, interval to car ahead, last lap; player row highlighted; friend highlighting.
- **Settings:** columns on/off and order (irDashies offers \~21 columns); rows before/after the player; max rows ("row budget"); multi-class: all classes vs own class only; live positions vs start/finish positions; gap vs interval.
- **Data:** `CarIdxPosition`, `CarIdxClassPosition`, `CarIdxLap`, `CarIdxLapCompleted`, `CarIdxLapDistPct`, `CarIdxF2Time`, `CarIdxLastLapTime`, `CarIdxBestLapTime`, `CarIdxOnPitRoad`, `CarIdxTrackSurface`; YAML `DriverInfo.Drivers[]` (`UserName`, `CarNumber`, `IRating`, `LicString`, `LicColor`, `CarClassShortName`, `CarClassColor`, `CarScreenNameShort`), `SessionInfo...ResultsPositions`.
- **Acceptance:** with 60 cars, rendering stays under the frame budget (virtualised rows); positions match the sim's standings at each start/finish crossing; disconnected drivers are greyed, not removed; pace car and spectators never appear.

### W4 Relative (P0)

- **Shows:** N cars ahead and behind on track (not by position), with position, number, name, licence, iRating, gap in seconds; colour coding: lapping you (red), being lapped (blue), same lap (white), in pit (dimmed).
- **Settings:** cars ahead/behind (default 3/3), columns, header/footer items, minimap strip on/off.
- **Data:** `CarIdxLapDistPct`, `CarIdxEstTime`, `CarIdxLap`, `CarIdxOnPitRoad`, `CarIdxTrackSurface`, YAML drivers; gap algorithm in Data model.
- **Acceptance:** gaps within 0.1 s of the sim's relative black box on a recorded race; ordering is stable at the start/finish line and at race starts (no flicker); updates at 10 Hz minimum.

### W5 Input Trace (P0)

- **Shows:** scrolling graph of throttle, brake, clutch (optional), steering; current pedal bars; ABS-active marker on the brake trace.
- **Settings:** window length (3-15 s), lines on/off, colours, line width, bars on/off.
- **Data:** `Throttle`, `Brake`, `Clutch`, `SteeringWheelAngle` / `SteeringWheelAngleMax`, `BrakeABSactive`.
- **Acceptance:** samples at the sim's 60 Hz with no gaps; graph renders as a single path per series (no per-sample elements).

### W6 Tachometer and shift lights (P0)

- **Shows:** RPM bar with car-specific shift-light zones and blink at shift point, RPM number, speed, gear; optional oil/water temps.
- **Settings:** style (bar or LED row), custom shift points per car, colours per zone.
- **Data:** `RPM`, `Gear`, `Speed`, `OilTemp`, `WaterTemp`; YAML `DriverInfo.DriverCarSLFirstRPM`, `DriverCarSLShiftRPM`, `DriverCarSLLastRPM`, `DriverCarSLBlinkRPM`, `DriverCarRedLine`.
- **Acceptance:** shift zones match the in-car display for the 10 most popular cars; custom shift points persist per car.

### W7 DDU dashboard (P0)

The central dashboard in the reference screenshot. It is built with the tile composer (next section) and ships with a default preset: big gear in the centre; speed and RPM bar on top; Fuel/Lap, Fuel, Laps Left, Fuel Left (time) on the top row; MAP, TC2, TC, ABS, BB and one free tile on the bottom row; an input trace strip above it.

- **Acceptance:** the default preset reproduces the reference layout; tiles that the current car does not support show `--` and a dimmed border, never a wrong value.

### W8 Fuel Calculator (P0)

- **Shows:** fuel level, average and last-lap consumption, laps of fuel left, time of fuel left, laps/time remaining in session, fuel to finish, fuel to add at next stop (with safety margin), pit window open/close lap, history graph of per-lap use.
- **Settings:** average over last N clean laps (default 5); exclude laps with pit stops, yellow flags or off-tracks; safety margin in laps (default 1).
- **Data:** `FuelLevel`, `FuelLevelPct`, `FuelUsePerHour`, `LapCompleted`, `SessionTimeRemain`, `SessionLapsRemainEx`, `SessionFlags`, `OnPitRoad`; YAML `DriverCarFuelMaxLtr`, `DriverCarMaxFuelPct`.
- **Acceptance:** on a recorded stint, laps-left estimate within 2% of actual after 3 clean laps; fuel-to-add never exceeds tank capacity.

### W9 Radar Bars / Blind Spot (P0)

- **Shows:** a bar on the left and/or right side when a car is alongside; double bar for two cars; optional distance fill using lap-distance gap.
- **Settings:** placement (split around screen centre or compact), colours, sticky time, size.
- **Data:** `CarLeftRight` (off, clear, car left, car right, cars both sides, 2 cars left, 2 cars right); for distance fill: `CarIdxLapDistPct` of nearest cars and `WeekendInfo.TrackLength`.
- **Acceptance:** latency from telemetry change to pixel under 1 frame at 60 Hz; never shows a car alongside while the player is in the pit lane. Note: the SDK gives no lateral position of other cars, so a full circular radar is a P2 estimate, not a v1 promise.

### W10 Track Map (P1)

- **Shows:** track outline; each car as a dot with position number; player in accent colour; class colours; start/finish and pit entry/exit markers; optional turn labels.
- **Settings:** dot size, labels (position, number, none), rotation, highlight own class.
- **Data:** `CarIdxLapDistPct` mapped onto a stored track path; `WeekendInfo.TrackID` to pick the path.
- **Track paths:** recorded by Slipstream from the player's own laps (integrating `VelocityX/Y` and `Yaw`, or `Lat`/`Lon` from `.ibt` files), normalised to 0-1 lap distance and cached per track id. A community path pack can ship later if licensing allows.
- **Acceptance:** after one clean lap on a new track, the map is drawn and dots move smoothly at 30 Hz.

### W11 Flags (P1)

- **Shows:** current flag as an LED-style panel (green, yellow, local yellow, blue, white, chequered, black, meatball, debris), with priority when several apply.
- **Data:** `SessionFlags` bitfield.
- **Acceptance:** priority order documented and unit-tested against each bit combination.

### W12 Pitlane Helper (P1)

- **Shows:** pit speed limit, current speed vs limit, limiter on/off warning, distance to own pit box, cars in pit lane ahead.
- **Data:** `OnPitRoad`, `Speed`, `EngineWarnings` (pit limiter bit), `PlayerCarPitSvStatus`, `CarIdxLapDistPct`, `CarIdxOnPitRoad`; YAML `TrackPitSpeedLimit`, `DriverPitTrkPct`.

### W13 Weather and Wind (P1)

- **Data:** `AirTemp`, `TrackTempCrew`, `RelativeHumidity`, `Precipitation`, `TrackWetness`, `WindVel`, `WindDir`, `YawNorth` (wind relative to car heading).

### W14 Garage Cover (P1)

Shows a user-chosen image over the garage screen while `IsInGarage` is true, so streamers do not leak setups.

### W15 Telemetry Inspector (P1)

A searchable live table of every SDK variable with name, unit, type and value, plus the raw session YAML. Used for debugging and for picking variables in the DDU composer.

## Layout editor and DDU composer

Users build a HUD like the reference in two tools: the layout editor places widgets on each monitor, and the DDU composer builds dashboards from tiles bound to telemetry. Neither needs code.

### Layout editor (edit mode)

| ID | Requirement | Acceptance criteria | Priority |
| --- | --- | --- | --- |
| EDIT-01 | Direct manipulation | Drag to move, handles to resize, arrow keys nudge 1 px (Shift: 10 px) | P0 |
| EDIT-02 | Snapping | Snap to an 8 px grid, to screen edges and centre lines, and to other widgets' edges, with visible guides; Alt disables snapping | P0 |
| EDIT-03 | Widget library | Side panel lists all widget types; drag one onto the canvas to add an instance. Multiple instances allowed (e.g. overall standings + class standings) | P0 |
| EDIT-04 | Inspector | Selecting a widget opens its settings, generated from the widget's settings schema; changes preview live | P0 |
| EDIT-05 | Preview data | When the sim is not running, widgets render realistic sample data (replay snapshot) so the layout can be built offline | P0 |
| EDIT-06 | Undo/redo | 50 steps, Ctrl+Z / Ctrl+Y, covers move, resize, add, delete and settings | P1 |
| EDIT-07 | Multi-select and align | Shift-click to select several; align left/right/top/bottom, distribute; group move | P1 |
| EDIT-08 | Per-widget lock | A locked widget cannot be moved by accident while editing others | P1 |
| EDIT-09 | Presets | Ship three layouts: Broadcast (reference screenshot), Minimal (relative + DDU + radar), Endurance (fuel, pit helper, standings) | P0 |
| EDIT-10 | Share | Export/import a layout as one `.slip.toml` file including DDU definitions and theme | P0 |

### DDU composer

A DDU is a grid container (rows × columns, each cell can span). Each cell holds one tile.

| Tile type | What it draws | Key settings |
| --- | --- | --- |
| Value | Label + formatted value + unit, as Fuel/Lap 0.81 | Binding, format (decimals, time mm:ss.SSS, k-suffix), unit, colour rules |
| Gear | Large gear glyph (R, N, 1-9) | Colour by shift state |
| Bar | Horizontal or vertical bar | Binding, min/max (fixed or from YAML), zones |
| Shift lights | LED row or RPM bar with zones and blink | Uses car shift points by default |
| Trace | Sparkline or multi-series pedal trace | Series bindings, window length |
| Delta bar | Centred +/- bar | Reference, range |
| Text / Spacer | Static label or empty cell | Text, alignment |

**Bindings.** A tile binds to one of:

1. A raw SDK variable (picked from the Telemetry Inspector list, with unit and type).
2. A derived metric from the Data model (fuel per lap, laps of fuel, fuel to add, predicted lap, gap ahead/behind...).
3. A small expression over 1 and 2, e.g. `Speed * 3.6` or `FuelLevel / fuel_per_lap`. Expressions use a sandboxed evaluator (arithmetic, comparison, `min`/`max`/`clamp`, `if`), no I/O, evaluated at the tile's update rate.

**Colour rules.** Ordered list of `condition → background, border, text colour`, e.g. `dcTractionControl > 0 → red background` or `laps_of_fuel < 2 → flashing amber`. This reproduces the coloured borders and the red TC tile in the reference screenshot.

**Car awareness.** Tiles bound to a variable the current car does not publish show `--` with a dimmed border. A DDU can be saved as "for all cars" or "for this car", and the car-specific version wins.

**Acceptance:** a user rebuilds the reference DDU from an empty grid in under 10 minutes in usability testing; an invalid expression is flagged in the editor and never crashes rendering.

## Data model and derived computations

All racing logic lives in a pure, UI-free crate (`slipstream-model`) that turns raw frames into an immutable `RaceSnapshot`. Widgets only read snapshots; they never compute gaps or fuel themselves. This keeps logic testable against `.ibt` fixtures.

### Core types

| Type | Source | Rate | Contents |
| --- | --- | --- | --- |
| `PlayerFrame` | SDK telemetry | 60 Hz | Speed, RPM, gear, pedals, steering, lap timing, fuel, `dc*` controls, flags, `CarLeftRight` |
| `FieldFrame` | SDK `CarIdx*` arrays (64 slots) | 60 Hz in, decimated per consumer | Lap, lap distance %, position, class position, est. time, F2 time, last/best lap, pit road, track surface |
| `SessionInfo` | SDK session YAML | On change (`SessionInfoUpdate` counter) | Weekend, track, drivers, classes, sessions, results, car shift points, fuel capacity |
| `RaceSnapshot` | Derivation engine | Published at up to 60 Hz | Standings rows, relative rows, lap model, fuel model, session summary, sequence number |

`RaceSnapshot` is published as `Arc<RaceSnapshot>` through a single-slot "latest value" channel (`tokio::sync::watch`). Slow consumers skip frames; they never queue them.

### Algorithms

**Relative gap.** For each car, `gap = CarIdxEstTime[car] − CarIdxEstTime[player]`, wrapped into `(−L/2, +L/2]` where `L` is the player's estimated lap time (`DriverInfo.DriverCarEstLapTime`). Cars whose `CarIdxLap` + lap distance put them a lap ahead or behind get the lapping / lapped colour. Ordering uses lap distance with a 0.5% hysteresis at the start/finish line to prevent flicker.

**Standings.** Race: live order by `laps completed + lap distance %`, or official order from `CarIdxPosition` (setting). Interval = `CarIdxF2Time[car] − CarIdxF2Time[car ahead]`; lap-down badge = leader laps − car laps when the car is a full lap behind. Qualify and practice: order by best lap; gap to the fastest lap.

**Fuel model.** At each lap crossing (`LapCompleted` increments), record `FuelLevel` and lap time. A lap is excluded when it touched pit road, ran under caution (`SessionFlags` caution bits), included a tow or reset (fuel went up or lap distance jumped), or was the out-lap. Then:

- `fuel_per_lap` = mean of the last N clean laps (default 5); before 1 clean lap, use `FuelUsePerHour × lap time`.
- `laps_of_fuel` = `FuelLevel / fuel_per_lap`; `time_of_fuel` = `laps_of_fuel × avg clean lap time`.
- `laps_to_finish` = `SessionLapsRemainEx` in lap races; for timed races, `SessionTimeRemain / avg lap time`, rounded up, + 1 if the leader will start another lap.
- `fuel_to_add` = `clamp((laps_to_finish + margin) × fuel_per_lap − FuelLevel, 0, tank_capacity − FuelLevel)`.

**Lap model.** Predicted lap = `LapBestLapTime + LapDeltaToBestLap` (or the selected reference). Stint resets when the car leaves the pit stall. Session best = min of `CarIdxBestLapTime` over valid cars.

**Discontinuities.** A change of `SessionNum` or `SessionUniqueID` resets lap, fuel and stint models. Replay seeks reset all history. A tow or reset marks the current lap invalid.

**Smoothing.** Displayed gaps use an exponential moving average (time constant 200 ms). Safety signals (radar, flags, pit limiter) are never smoothed.

### Update rates per consumer

| Consumer | Rate |
| --- | --- |
| Input trace, tachometer, radar bars, DDU gear and RPM | 60 Hz |
| Track map | 30 Hz |
| Relative | 20 Hz |
| DDU value tiles | 10 Hz (configurable per tile) |
| Standings | 4 Hz, plus on every lap crossing |
| Session header, weather | 1 Hz |
| Fuel model | On lap crossing, displayed values at 2 Hz |

## Non-functional requirements

The overlay must be invisible in performance terms: with the Broadcast preset on a mid-range PC, it costs the sim no more than 1% of average FPS.

### Performance budgets

Reference machine: 6-core CPU (e.g. Ryzen 5 5600), RTX 3060-class GPU, 16 GB RAM, Windows 11, 1440p, iRacing at 120+ FPS, 40-car race.

| ID | Metric | Budget | How measured |
| --- | --- | --- | --- |
| NFR-01 | Sim FPS impact, Broadcast preset | ≤ 1% average, ≤ 2% on 1% lows | CapFrameX, 3-lap runs with and without overlay, same replay |
| NFR-02 | CPU, whole app | ≤ 1% of total CPU (≈ 6% of one core) average | Windows performance counters over 30 min race |
| NFR-03 | RAM (working set) | ≤ 150 MB | Same run |
| NFR-04 | GPU time per frame, all overlay windows | ≤ 0.5 ms at 1440p | PIX / GPUView |
| NFR-05 | Telemetry-to-pixel latency, 60 Hz widgets | ≤ 1 frame (16.7 ms) p95 | Timestamp in frame vs present time, instrumented build |
| NFR-06 | Derivation engine cost | ≤ 0.5 ms per frame for 64 cars | Criterion benchmarks on `.ibt` fixtures |
| NFR-07 | Idle cost (sim not running) | ≈ 0% CPU; windows destroyed; polls every 1 s | Performance counters |
| NFR-08 | Startup to tray ready | ≤ 1.5 s cold | Stopwatch on reference machine |

Rendering rules that make these budgets reachable:

- Widgets only re-render when their decimated input changed (`cx.notify()` per entity, not per window).
- Text that changes every frame uses pre-shaped glyph runs and tabular figures to avoid re-layout.
- Graphs render as one path per series; no per-sample elements.
- Standings and relative use virtualised lists.

### Reliability

| ID | Requirement |
| --- | --- |
| NFR-10 | No crash in 10 consecutive hours of replayed races (soak test in CI on Windows runner) |
| NFR-11 | A panic in one widget is caught at the widget boundary, logged, and the widget shows an error state; the app keeps running |
| NFR-12 | Malformed or missing telemetry values never panic: every SDK read is fallible and typed |
| NFR-13 | Config corruption falls back to the last good backup and tells the user |

### Security and account safety

| ID | Requirement |
| --- | --- |
| NFR-20 | Read-only access to the SDK memory map. No process injection, no DLL hooks, no writes to sim memory or files |
| NFR-21 | No network access in v1 except the update check (opt-out) and optional crash reports (opt-in) |
| NFR-22 | Expression evaluator is sandboxed: no file, network or process access; bounded execution time |
| NFR-23 | Signed binaries and installer; reproducible release builds from tagged commits |
| NFR-24 | No collection of iRacing names or IDs in telemetry or crash reports |

### Accessibility and readability

| ID | Requirement |
| --- | --- |
| NFR-30 | Colour is never the only signal: lap-down cars also show a badge, flags show text, radar bars use position |
| NFR-31 | Colour-blind palettes (deuteranopia, protanopia, tritanopia) selectable in Theme |
| NFR-32 | Minimum text size 11 px at 100% scale; global font scale 75-200% |
| NFR-33 | Settings window is keyboard-navigable and works with screen readers (GPUI Kit accessibility) |

### Compatibility

- Windows 10 22H2 and Windows 11, x64. iRacing in borderless window mode (exclusive full screen is not supported by any non-injected overlay).
- 1 to 3 monitors, mixed DPI. Development builds on macOS and Linux in replay mode.

## Streaming and VR

v1 supports streamers through a dedicated stream canvas window captured by OBS; VR is supported only through OpenKneeboard window capture. Native outputs (browser source, NDI, OpenXR layer) come after v1.

### Streaming

| ID | Requirement | Priority |
| --- | --- | --- |
| STR-01 | **Stream canvas:** an optional normal (not topmost, not click-through) 1920×1080 window that renders a chosen profile on a solid chroma-key or transparent background. OBS captures it with Window Capture; it can sit on a second monitor or behind other windows | P1 |
| STR-02 | Stream canvas can render a different profile than the driver's screen (e.g. driver sees Minimal, stream shows Broadcast) | P1 |
| STR-03 | Garage Cover widget (W14) available on both screen and stream canvas | P1 |
| STR-04 | "Privacy" toggle hides driver names except the player's (for clips) | P2 |
| STR-05 | Local web output: snapshots served over WebSocket on localhost to a small bundled HTML renderer, for OBS Browser Source (the irDashies model) | P2 |
| STR-06 | NDI or Spout output of the stream canvas | P3 |

Open point: OBS Window Capture of per-pixel transparent windows is unreliable on some GPU drivers, so the chroma-key background is the default.

### VR

| ID | Requirement | Priority |
| --- | --- | --- |
| VR-01 | Document the OpenKneeboard setup: add each overlay (or the stream canvas) as a Window Capture tab | P1 |
| VR-02 | "VR panel" mode: a non-topmost, opaque window per selected widget, sized for kneeboard capture | P2 |
| VR-03 | Native OpenXR API layer rendering widgets into the headset | P3, separate project decision |

## Testing strategy

Recorded `.ibt` sessions are the backbone of testing: every algorithm and every widget is tested against real telemetry replayed on any OS, so CI does not need iRacing.

### Fixture corpus

- A `fixtures/` set of `.ibt` files covering: sprint race (MX-5), multi-class endurance stint (GT3 + LMP2), oval with cautions, qualifying, practice with tows/resets, wet session, a 60-car field.
- An `ibt-anonymise` tool rewrites driver names and customer IDs in the session YAML before a fixture is committed.
- Contributors donate fixtures through a documented process; each fixture has a short README of what happens in it (lap of pit stop, caution, etc.).

### Test layers

| Layer | Tooling | What it covers | Gate |
| --- | --- | --- | --- |
| Unit | `cargo test` | Gap wrapping, flag priority, fuel exclusions, formatters, expression evaluator | Every PR |
| Property | `proptest` | Relative ordering never flickers across S/F; fuel to add within tank limits; expression evaluator never panics | Every PR |
| Golden snapshots | `insta` | `RaceSnapshot` at chosen timestamps of each fixture, serialised and reviewed on change | Every PR |
| View | GPUI test context + GPUI Kit UI integration tests | Widgets render given snapshots; edit mode interactions (drag, resize, undo) | Every PR |
| Visual | Widget gallery app (`cargo run -p gallery`), screenshots on Windows CI | Look of each widget and preset at 100% and 150% scale | Release |
| Performance | `criterion` + instrumented build | NFR-05 / NFR-06 budgets; fails CI on > 10% regression | Every PR (bench job) |
| Soak | Windows runner, looped fixtures | NFR-10: 10 h without crash or memory growth > 10% | Nightly |
| Live manual | Checklist on real iRacing sessions | Top 10 cars × 5 tracks × race/qualify/practice; triple screen; DPI 150% | Release candidate |

### Accuracy checks against the sim

For Relative, Standings and Lap Timer, a capture mode records the sim's own values (from the black boxes, entered manually or via screenshots in beta) alongside ours, to verify the acceptance thresholds (0.1 s gaps, 0.05 s delta).

### Beta programme

Closed beta of 30-50 drivers recruited from iRacing forums and Discord, with an in-app "report a problem" that bundles logs and the last 60 s of telemetry (opt-in).

## Packaging, distribution and updates

Slipstream ships as a signed Windows installer with in-app delta updates, plus a portable zip and a winget package, all built by CI from tagged commits.

| ID | Requirement | Priority |
| --- | --- | --- |
| PKG-01 | Per-user installer (no admin rights) built in GitHub Actions on `windows-latest`; target download ≤ 25 MB | P0 |
| PKG-02 | Auto-update with delta packages (e.g. Velopack, which has a Rust SDK); checks on start, installs on next launch, never during a session | P0 |
| PKG-03 | Release channels: Stable and Beta, switchable in Settings | P1 |
| PKG-04 | Code signing of exe and installer through a free open-source signing service (e.g. SignPath Foundation) to avoid SmartScreen warnings | P0 |
| PKG-05 | Portable zip build (config next to the exe) | P1 |
| PKG-06 | winget manifest published per stable release | P1 |
| PKG-07 | Opt-in crash reports (minidump + logs, no personal data) | P1 |
| PKG-08 | macOS and Linux builds produced in CI as developer artefacts only (replay mode), not published as user releases | P1 |
| PKG-09 | Changelog generated from conventional commits and shown in-app after an update | P1 |

### Repository and workspace layout

```
slipstream/
  crates/
    slipstream-app/        # binary: windows, tray, hotkeys, settings UI
    slipstream-telemetry/  # TelemetrySource trait, pitwall + kerb adapters, replay, mock
    slipstream-model/      # pure racing logic -> RaceSnapshot
    slipstream-widgets/    # GPUI views, one module per widget, settings schemas
    slipstream-ddu/        # tile grid, bindings, expression evaluator
    slipstream-win/        # Win32 overlay styles, monitor/DPI helpers
    slipstream-config/     # serde types, migrations, profiles, import/export
  apps/gallery/            # widget gallery for development (Storybook equivalent)
  tools/ibt-anonymise/
  fixtures/                # anonymised .ibt files
  docs/                    # contributor guide, widget authoring guide
```

## Compliance, licensing and legal

Slipstream stays on the safe side by reading only the public SDK, shipping no iRacing or manufacturer assets, and keeping every dependency licence compatible with MIT OR Apache-2.0. A legal review happens before 1.0.

### iRacing

- Uses only the official, public SDK memory map, read-only. No injection, no modification of sim files, no automation of driving inputs.
- Does not use the iRacing Data API (OAuth client creation is paused by iRacing) and does not scrape iRacing websites.
- Ships no iRacing art, car liveries, track maps exported from the sim, or logos. The name and icon do not use the iRacing trademark; text says "for iRacing" and "not affiliated with or endorsed by iRacing.com".
- Streamer docs point to the [iRacing Broadcast Policy](https://ir-core-sites.iracing.com/members/pdfs/20210405-iRacing_Broadcast_Policy_dated_Apr_02_2021.pdf) for crediting rules.

### Third-party marks

The reference screenshot shows car manufacturer logos in Standings. Those are trademarks, so v1 shows the manufacturer as a short text badge (e.g. "MZD") and supports a user-installed icon pack. Slipstream does not distribute brand logos.

### Licences

| Component | Licence | Obligation |
| --- | --- | --- |
| Slipstream code | MIT OR Apache-2.0 (dual) | Standard Rust ecosystem choice |
| GPUI Kit, GPUI | Apache-2.0 | Keep LICENSE and NOTICE files in distributions |
| pitwall, kerb | MIT | Keep copyright notices |
| irDashies (reference) | MIT | Credit in README; if any data file (e.g. car shift points, track data) is copied, include its copyright notice and check the upstream sources it cites |
| Fonts (Inter, mono) | SIL OFL 1.1 | Ship licence text |

A `cargo-deny` check in CI blocks dependencies with incompatible licences (GPL/AGPL) and known advisories.

### Privacy

- Driver names and IDs from the session are displayed locally only and never sent anywhere.
- Logs and crash reports strip names and customer IDs; the in-app bug report shows the user exactly what will be sent.

## Milestones and roadmap

v1.0 is planned in five phases over about 17 weeks, assuming one full-time developer plus occasional contributors. The first gate can still reverse the stack choices before feature work starts.

&#91;embedded content: Roadmap to 1.0 · 5 phases, 3 gates, week counts are estimates\]

### Exit criteria

1. **M0 Spikes:** a GPUI Kit window is transparent, topmost, click-through and never takes focus over borderless iRacing; pitwall reads `CarIdx*` arrays and session YAML live and from `.ibt`; DWM cost of a full-screen canvas measured against NFR-04. If any fails, apply the fallback in Technology decisions and re-run.
2. **M1 Foundation:** telemetry, model and canvas windows run end to end; Lap Timer, Input Trace, Tachometer and Radar Bars meet their acceptance criteria; replay mode works on macOS.
3. **M2 Race data (Alpha gate):** Relative, Standings, Session Header, fuel model and default DDU meet accuracy targets on the fixture suite and in 5 live races.
4. **M3 Editor:** layout editor, DDU composer, profiles and the three presets complete; Track Map and Flags done; usability test of the DDU rebuild (≤ 10 min).
5. **M4 Beta (1.0 gate):** signed installer and updates; closed beta with 30-50 drivers for 3 weeks; all P0 NFR budgets met on the reference machine; no open P0 bugs.

## Success metrics

v1 succeeds if it meets its performance budgets in public benchmarks and keeps beta drivers using it race after race. Usage is measured only from opt-in, anonymous signals (update checks and voluntary surveys); no tracking of iRacing identities.

| Area | Metric | Target 3 months after 1.0 |
| --- | --- | --- |
| Performance | Published FPS impact, Broadcast preset (NFR-01) | ≤ 1% on reference machine, reproduced by 3 community testers |
| Performance | RAM vs the leading Electron overlay, same widgets | ≤ 40% of it |
| Adoption | Weekly active installs (distinct update checks) | 1,000 |
| Retention | Beta drivers still using it after 4 weeks | ≥ 60% |
| Quality | Crash-free sessions (opt-in reports) | ≥ 99.5% |
| Accuracy | Relative gap error vs sim, fixture suite | ≤ 0.1 s p95 |
| Usability | Time to rebuild the reference DDU from empty (usability test, 5 users) | ≤ 10 min median |
| Community | External contributors with a merged PR | ≥ 10 |
| Community | GitHub stars | ≥ 500 |

## Risks and mitigations

The biggest risks are ecosystem risks: GPUI is pre-1.0 and fragmented across forks, and every Rust iRacing crate is a one-person project. The M0 spike exists to retire the top three before feature work starts.

| # | Risk | Likelihood | Impact | Mitigation |
| --- | --- | --- | --- | --- |
| R1 | GPUI API breaks or the official standalone GPUI diverges from GPUI Kit | High | High | Pin GPUI Kit version; widgets depend on a thin internal UI facade for layout primitives; budget one upgrade sprint per quarter |
| R2 | Native `HWND` not reachable on pinned GPUI, or styles reset by GPUI | Medium | High | M0 spike; fallback to fc-gpui window layer; last resort: small upstream patch carried as a fork |
| R3 | pitwall abandoned or missing `CarIdx`/YAML coverage | Medium | High | `TelemetrySource` trait; kerb adapter compiled in CI; willingness to vendor a fork |
| R4 | Full-screen transparent canvas costs too much under DWM | Medium | Medium | M0 benchmark; switch to per-widget windows if over NFR-04 |
| R5 | Topmost windows lose z-order to the sim after alt-tab or resolution change | Medium | Medium | Re-assert `HWND_TOPMOST` on foreground-change events; manual test matrix |
| R6 | Accuracy gaps vs paid tools (relative, fuel) hurt trust | Medium | High | Golden fixtures, accuracy checks, public comparison in beta |
| R7 | iRacing changes SDK or policy on overlays | Low | High | Read-only design; follow iRacing SDK forum; abstraction isolates changes |
| R8 | Trademark complaints (logos, name) | Low | Medium | No logos shipped; neutral name; legal review before 1.0 |
| R9 | Small team, wide scope | High | Medium | P0 scope fixed for v1; P1/P2 open to contributors with widget authoring guide |
| R10 | OBS capture of transparent windows unreliable | Medium | Low | Chroma-key stream canvas default; web output in P2 |

## Open questions

- [ ] Name is Slipstream. Still to do: a formal trademark check (an unrelated retro racing game uses the same name), the icon, and the GitHub org / domain.
- [x] Does pitwall's derive macro support `CarIdx*` arrays as `Vec`/fixed arrays, and does it expose the full session YAML? (M0 spike) Answered in `docs/m0-spikes.md`: the adapter decodes `CarIdx*` from the raw row by offset, and reads the raw YAML through `WindowsConnection` and its own `.ibt` header parser, because pitwall drops YAML that is not UTF-8.
- [x] Can we reach the `HWND` of a window created by the GPUI version pinned by GPUI Kit, and do extended styles survive GPUI's own window updates? (M0 spike) Yes: `Window` implements `HasWindowHandle`, and GPUI sets `GWL_EXSTYLE` only at creation (`docs/m0-spikes.md`).
- [x] Per-monitor canvas vs per-widget windows: which wins on DWM cost? (M0 benchmark) The canvas: 0.029 ms of DWM time per refresh against 0.050 ms for 6 windows, and 0.14 ms against 0.18 ms app-side, at 1080p (`docs/m0-spikes.md`).
- [ ] Track paths: record from the player's laps only, or also ship a community path pack? Under which licence? v1 records from the player's own first clean lap only and caches per `TrackID`; a community pack is still open.
- [x] Expression language: adopt an existing crate (e.g. `evalexpr`) or write a minimal parser for tighter sandboxing? A minimal in-house parser (`slipstream-ddu::expr`): no loops, no I/O, bounded depth.
- [ ] Is OBS Browser Source output (STR-05) worth pulling into v1 for streamers?
- [ ] Wheel/controller buttons as hotkeys: read via DirectInput/SDL ourselves, or rely on the user mapping keys in their wheel software?
- [ ] Team: who owns the Win32 layer and who owns the widget set? Target dates for M0 and M1.

## Appendix

### Telemetry variables by group

Variable availability varies by car; the Telemetry Inspector (W15) is the source of truth at runtime.

| Group | Variables | Used by |
| --- | --- | --- |
| Driver inputs | `Throttle`, `Brake`, `Clutch`, `SteeringWheelAngle`, `SteeringWheelAngleMax`, `BrakeABSactive` | W5, W7 |
| Engine and car | `Speed`, `RPM`, `Gear`, `OilTemp`, `WaterTemp`, `EngineWarnings` | W6, W7, W12 |
| In-car controls | `dcBrakeBias`, `dcABS`, `dcTractionControl`, `dcTractionControl2`, other `dc*` | W7 |
| Lap timing | `Lap`, `LapCompleted`, `LapCurrentLapTime`, `LapLastLapTime`, `LapBestLapTime`, `LapDeltaToBestLap(_OK)`, `LapDeltaToSessionBestLap`, `LapDeltaToOptimalLap` | W1, W7 |
| Fuel | `FuelLevel`, `FuelLevelPct`, `FuelUsePerHour` | W7, W8 |
| Session | `SessionNum`, `SessionTime`, `SessionTimeRemain`, `SessionLapsRemainEx`, `SessionState`, `SessionFlags`, `SessionTimeOfDay`, `SessionUniqueID` | W2, W8, W11 |
| Player state | `IsOnTrack`, `IsInGarage`, `IsReplayPlaying`, `OnPitRoad`, `PlayerCarMyIncidentCount`, `PlayerCarPitSvStatus`, `CarLeftRight` | Platform, W2, W9, W12, W14 |
| Field (64-slot arrays) | `CarIdxLap`, `CarIdxLapCompleted`, `CarIdxLapDistPct`, `CarIdxPosition`, `CarIdxClassPosition`, `CarIdxEstTime`, `CarIdxF2Time`, `CarIdxLastLapTime`, `CarIdxBestLapTime`, `CarIdxOnPitRoad`, `CarIdxTrackSurface` | W3, W4, W9, W10, W12 |
| Environment | `AirTemp`, `TrackTempCrew`, `RelativeHumidity`, `Precipitation`, `TrackWetness`, `WindVel`, `WindDir`, `YawNorth` | W2, W13 |
| Session YAML | `WeekendInfo` (track id, name, length, pit speed limit), `DriverInfo` (player car idx, shift-light RPMs, fuel capacity, est. lap time, `Drivers[]`), `SessionInfo.Sessions[]` (type, results) | All |

### Glossary

| Term | Meaning |
| --- | --- |
| DDU | Driver Display Unit: the in-car style dashboard of tiles |
| Relative | Cars near you on track, ordered by track position, with time gaps |
| iRating / SR | iRacing skill rating / safety rating (licence class letter + number) |
| `.ibt` | iRacing binary telemetry file recorded to disk, replayable by pitwall |
| `CarIdx` | Index (0-63) of a car in the SDK's per-car arrays |
| Click-through | Window that lets mouse input pass to the window below it |
| Borderless | Window mode the sim must run in for overlays to show |
| Stint | Laps driven since the last pit stop |
| Pit window | Laps on which a stop still lets the car finish on fuel |

### Sources

- [irDashies repository](https://github.com/tariknz/irdashies)
- [iR DRIVE product page](https://irdrive.de/) (reference screenshot product)
- [pitwall crate](https://docs.rs/crate/pitwall/latest) and [We Race Pitwall page](https://werace.au/opensource/pitwall)
- [kerb repository](https://github.com/mvoof/kerb) and [kerb crate](https://docs.rs/crate/kerb/latest)
- [iracing crate](https://docs.rs/iracing), [iracing-telem crate](https://docs.rs/iracing-telem)
- [GPUI Kit](https://gpui-kit.com) and [repository](https://github.com/longbridge/gpui-component)
- [gpui crate 0.2.2](https://docs.rs/crate/gpui/latest), [GPUI standalone repository announcement](https://zeli.app/story/50619103.md)
- [fc-gpui docs](https://docs.rs/fc-gpui/latest/gpui/), [adabraka-gpui docs](https://docs.rs/adabraka-gpui)
- [GPUI per-pixel transparency on Windows (Zed #26645)](https://git.secluded.site/zed/commit/94b75f3ad95eadc29b76218696fbd054642ace45)
- [iRacing OAuth client credentials notice](https://support.iracing.com/support/solutions/articles/31000177790-oauth-client-credentials)
- [iRacing Broadcast Policy](https://ir-core-sites.iracing.com/members/pdfs/20210405-iRacing_Broadcast_Policy_dated_Apr_02_2021.pdf)
