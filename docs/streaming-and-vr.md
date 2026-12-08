# Streaming and VR

Slipstream draws overlays in its own windows. OBS and OpenKneeboard both capture windows, so both work without plugins.

## Streaming with OBS (STR-01 to STR-03)

The overlays on your screen are click-through, topmost windows. OBS can capture them, but a separate **stream canvas** is easier to work with:

- It is a normal window: it is not topmost and not click-through, so it never covers the sim. Put it on a second monitor, or leave it behind other windows.
- It can show a different profile from yours. For example, you drive with Minimal while the stream shows Broadcast.
- It shows the Garage Cover widget when the profile places one, so the stream hides your setup screen.

### Set it up

1. Open **Settings > Streaming** and turn on **Show the stream canvas**. The tray menu has the same switch.
2. Pick a **Profile**. "Same as the driver's screen" follows the active profile.
3. Leave **Background** on **Chroma key colour** unless you know your setup captures transparency.
4. In OBS, add a **Window Capture** source and choose **Slipstream stream canvas**. Set the capture method to **Windows 10 (1903 and up)**, which also captures the window while it is behind others.
5. For a chroma-key background, add a **Chroma Key** filter to the source with **Key Color Type: Custom**, set to the colour in Settings (default `#00B140`).
6. Fit the source to the scene: right-click it, then **Transform > Fit to screen**.

### Size

The canvas is laid out for 1920×1080. It shows the profile's layout from its main monitor, scaled to fit. On a 1080p monitor, Windows keeps the title bar on screen, so the window is slightly shorter than 1080 and the layout scales down to fit. Resize the window or move it to a larger monitor for an exact 1920×1080. OBS scales either way.

### Transparent background

**Transparent** keeps per-pixel alpha, so no chroma key is needed and soft edges stay clean. Some GPU drivers drop the alpha channel in Window Capture. If the widgets appear on black, switch back to the chroma key.

## VR with OpenKneeboard (VR-01)

Slipstream has no native VR renderer in v1. [OpenKneeboard](https://openkneeboard.com) shows any desktop window inside the headset:

1. Start Slipstream and turn on the stream canvas (Settings > Streaming). It is a normal window, which OpenKneeboard captures reliably. Choose a profile that holds only what you want in the headset, such as Relative and the Fuel Calculator.
2. In OpenKneeboard, open **Settings > Tabs**, add a **Window Capture** tab and pick **Slipstream stream canvas**.
3. OpenKneeboard shows the window as it is captured. A chroma-key background appears as a solid panel, so pick a dark key colour (for example `#101010`) if you want the panel to read as a backdrop. Or set the background to transparent if your driver keeps alpha.
4. Place and size the kneeboard in the headset with OpenKneeboard's own controls.

The on-screen overlay windows can also be captured. They are full-monitor transparent windows, though, so a dedicated stream canvas profile usually gives a tidier kneeboard.

A per-widget "VR panel" mode (VR-02) and a native OpenXR layer (VR-03) come after v1.
