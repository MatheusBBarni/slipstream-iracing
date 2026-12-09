# M0 spikes

PRD "Milestones" puts three spikes before any widget work. This page records what each one found, on which build, and what is still to confirm. Re-run them whenever the pinned GPUI Kit version changes.

Build: gpui-kit 0.13.0 (gpui-pre 0.3.16), pitwall 0.1.0, Windows 11 Pro 26300.

## Spike 1: transparent, topmost, click-through, never focused

**Question (PRD open question):** can we reach the `HWND` of a window that the GPUI version pinned by GPUI Kit creates, and do extended styles survive GPUI's own window updates?

**Result: pass.**

- `gpui::Window` implements `HasWindowHandle`, so `slipstream_win::NativeWindow::from_handle` gets the `HWND`.
- GPUI's Windows backend sets `GWL_EXSTYLE` only when it creates the window, so styles applied afterwards survive its later updates.
- `slipstream_win::fit_to_monitor` strips the frame GPUI adds to a `PopUp` window, so the canvas covers the monitor exactly. The window then measures 1920×1080 with style `0x94000000` (`WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS`).
- Read back from a running canvas in locked mode: `TOPMOST, LAYERED, TRANSPARENT, NOACTIVATE, TOOLWINDOW`, and the canvas is not the foreground window (PLAT-10, PLAT-11, PLAT-14).
- In edit mode, `TRANSPARENT` and `NOACTIVATE` are removed so the canvas takes input (PLAT-12). Locking again restores them.

**Caveats**

- GPUI answers `WM_MOUSEACTIVATE` with `MA_ACTIVATE`. Focus is therefore protected by click-through, not by `WS_EX_NOACTIVATE` alone. A locked canvas never receives the click that would activate it.
- `SetWindowPos` sends messages that GPUI handles synchronously. Calling it inside an App update makes GPUI log "RefCell already borrowed". The app runs every Win32 call on the next turn of the main loop instead (`win32_later` in `slipstream-app`).
- Not yet checked over a running borderless iRacing window. That check needs the sim and stays on the M1 checklist.
- The spike read the styles back but never looked at the pixels. GPUI Kit wraps every window in a `Root` whose component style fills it with the theme background, so the canvas covered the desktop with an opaque dark sheet that also hid the settings window. The canvas and the stream canvas now open through `overlay::open_see_through_window`, which gives the `Root` a transparent background. Checked on Windows 11: empty canvas areas read the same colour as the desktop with no canvas open, and widgets still draw. The styles above are unchanged.

## Spike 2: pitwall exposes `CarIdx*` arrays and the session YAML

**Question (PRD open question):** does pitwall's derive macro support `CarIdx*` arrays as `Vec` or fixed arrays, and does it expose the full session YAML?

**Result: pass, with two workarounds inside the adapter.**

- **CarIdx arrays.** We do not use the derive macro for these. `slipstream-telemetry` reads the raw row and the variable header table. `FrameDecoder` resolves each variable to a byte offset once per layout, then reads all 64 `CarIdx*` slots with bounds-checked little-endian reads. A variable the car does not publish decodes to `None`.
- **Session YAML.** pitwall's `LiveConnection` only publishes its own parsed `SessionInfo`. It publishes nothing when the YAML is not UTF-8, and the sim writes ISO-8859-1 by default. Its `IbtReader` rejects the same YAML. To work around this:
  - the live adapter wraps the lower-level `pitwall::WindowsConnection`;
  - `ibt.rs` parses the `.ibt` headers itself;
  - both hand the raw bytes to `slipstream_model::session`, which decodes them with `serde_yaml_ng`.
- **`LiveConnection` would also have hurt reliability:** it panics in `subscribe` on a schema mismatch and waits up to five minutes for a session. The adapter fails fast instead, so the service can poll every second (PLAT-01, NFR-07, NFR-12).
- **Verification.** Tested against synthetic `.ibt` files written by `test_support::IbtBuilder`. No real recording is committed yet (`fixtures/README.md`), and the live path has not run against iRacing on this machine.

The pitwall dependency stays behind `TelemetrySource` as planned. The kerb adapter still compiles behind the `kerb` feature.

## Spike 3: DWM cost of one canvas per monitor vs one window per widget

**Question (PRD open question, risk R4):** which costs less in DWM, one full-screen transparent canvas per monitor or one window per widget? Measured against NFR-04: at most 0.5 ms of GPU time per frame for all overlay windows, at 1440p.

**Tool.** `tools/dwm-spike` opens a preset layout (default: Broadcast, 6 widgets) in one of two modes:

- `canvas`: one transparent window covering the monitor;
- `windows`: one window per widget.

In both modes the mock sim drives the widgets and the windows carry the locked overlay styles. With `--stress`, every window also redraws on every frame. `tools/dwm-spike/measure.ps1` samples the 3D-engine utilisation counters of `dwm.exe` and of the spike process. It converts the busy share into GPU milliseconds per frame, using the frame rate the spike logs.

```powershell
cargo build -p dwm-spike --release
./tools/dwm-spike/measure.ps1 -Mode none
./tools/dwm-spike/measure.ps1 -Mode canvas -Stress
./tools/dwm-spike/measure.ps1 -Mode windows -Stress
```

**Results** (AMD Radeon RX 9060 XT, 1920×1080 at 144 Hz, release build, 20 s samples after 5 s warm-up, monitor awake). DWM time per frame is per display refresh (6.9 ms); app time is per frame the spike draws.

| Mode | Windows | 3D busy, DWM | DWM GPU per refresh | 3D busy, app | Frames/s per window | App GPU per frame, all windows |
| --- | --- | --- | --- | --- | --- | --- |
| none (baseline) | 0 | 0.01 % | 0.001 ms | — | — | — |
| canvas | 1 | 0.42 % | 0.029 ms | 0.38 % | 30 | 0.13 ms |
| canvas, stress | 1 | 0.42 % | 0.029 ms | 0.41 % | 30 | 0.14 ms |
| windows | 6 | 0.34 % | 0.024 ms | 0.28 % | 14.8 | 0.19 ms |
| windows, stress | 6 | 0.72 % | 0.050 ms | 0.54 % | 30 | 0.18 ms |

- **Compare the stress rows:** only there do both modes draw at the same rate. Six windows cost DWM 0.050 ms per refresh against 0.029 ms for the canvas (+72 %), and cost the app 0.18 ms per frame against 0.14 ms. Without stress the windows mode draws half as often, which makes its DWM figure look lower.
- **Budget (NFR-04, 0.5 ms at 1440p):** scaling the canvas by pixel area (×1.78) gives about 0.24 ms app time plus 0.05 ms DWM time, about 0.29 ms per frame. That is within budget.
- **Frame rate:** the spike drew 30 frames per second with the display awake too. So 30 is the spike's own redraw rate, not a sign that the display was asleep, as an earlier run of this note guessed. An earlier run with the display asleep read 0 % for DWM in every mode; these figures replace it.

**Decision: keep one canvas per monitor** (the PRD default). It costs less than per-widget windows on both the app side and in DWM, and fits NFR-04. The R4 fallback (per-widget windows) is not needed.

**Still to do:**

- Re-run on a 1440p display when one is available, and over borderless iRacing, where DWM also composes the sim.
- Confirm with PIX or GPUView, as NFR-04 specifies. Utilisation counters are only a proxy.
