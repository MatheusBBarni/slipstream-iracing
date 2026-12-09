// English copy. Plain language for sim racers: say what Slipstream does for
// them and don't name frameworks. Strings that end in `Html` are trusted HTML
// from this file, rendered with set:html.
import { ISSUES_URL, STREAMING_GUIDE_PATH } from "../lib/site";
import { localizePath } from "./locales";

const guide = localizePath(STREAMING_GUIDE_PATH, "en");

export const en = {
  meta: {
    homeTitle: "Slipstream: native overlays for iRacing",
    homeDescription:
      "A free overlay suite for iRacing that runs natively on Windows: lap timer, standings, relative, fuel, radar and more, with very little cost to your frame rate.",
    guideTitle: "Streaming and VR · Slipstream",
    guideDescription:
      "Show Slipstream's iRacing overlays on your OBS stream or inside a VR headset with OpenKneeboard.",
  },
  common: {
    skip: "Skip to content",
    homeLabel: "Slipstream home",
    githubLabel: "Slipstream on GitHub",
    download: "Download",
    tagline: "iRacing overlay suite",
    languageLabel: "Language",
    mainNav: "Main",
  },
  nav: { widgets: "Widgets", performance: "Performance", install: "Install", faq: "FAQ" },
  hero: {
    eyebrow: "iRacing overlay suite",
    title1: "Native performance.",
    title2: "Race-ready information.",
    lede: "Slipstream puts your lap times, standings, relative, fuel and more on top of iRacing. It runs natively on Windows instead of inside a hidden web browser, as many overlays do, so it takes very little from your processor, memory and graphics card.",
    download: "Download for Windows",
    source: "View the source",
    releaseDefault: "Free for Windows 10 and 11. Early preview.",
    trust: [
      "Free and open source",
      "Runs natively on Windows",
      "Reads iRacing's official telemetry only",
      "No account, no tracking",
    ],
  },
  hud: {
    aria: "Example Slipstream widgets: lap timer, standings, track map, gear and speed, and an RPM bar",
    lap: "Lap",
    standings: "Standings",
    track: "Track",
    leader: "Leader",
    you: "You",
    rpm: "RPM",
    unit: "km/h",
  },
  widgets: {
    eyebrow: "Widgets",
    title: "Fifteen widgets, arranged your way",
    lede: "Drag, resize and snap widgets in edit mode. Start from the Broadcast, Minimal or Endurance layout and change what you want.",
    groups: [
      {
        title: "Driving",
        icon: "gauge",
        items: [
          ["Lap Timer", "Current, best, last and predicted laps, with a live delta."],
          ["Input Trace", "Throttle, brake and steering over the last few seconds."],
          ["Tachometer", "RPM bar with shift points for each car."],
          ["Radar Bars", "A marker at the side of the screen when a car is alongside."],
          ["Flags", "The flag that is out, shown as soon as iRacing reports it."],
        ],
      },
      {
        title: "Race",
        icon: "flag",
        items: [
          ["Standings", "Multi-class, with licence, iRating, gaps and who is in the pits."],
          ["Relative", "The cars around you on track, marked when you are lapping or being lapped."],
          ["Session Header", "Session type, time left, laps and incidents."],
          ["Track Map", "Every car's position on the circuit."],
          ["Weather", "Track and air temperature, wetness and wind."],
        ],
      },
      {
        title: "Strategy and tools",
        icon: "fuel",
        items: [
          ["Fuel Calculator", "Fuel per lap, laps left, fuel to add and your pit window."],
          ["Pitlane Helper", "Speed limit and the distance to your pit box."],
          ["Custom dash", "Build your own DDU from tiles, with colour rules."],
          ["Telemetry Inspector", "Every value iRacing publishes, updating live."],
          ["Garage Cover", "Hides your setup screen from stream viewers."],
        ],
      },
    ],
    features: [
      {
        icon: "layers",
        title: "Profiles",
        text: "Keep a layout for each session type and each car. Slipstream switches between them on its own, or you can use a hotkey. A profile is one file you can share.",
      },
      {
        icon: "play",
        title: "Replay",
        text: "Open a saved iRacing telemetry file (.ibt) and play, pause or skip through it. The widgets behave as they do on track.",
      },
      {
        icon: "broadcast",
        title: "Streaming",
        text: "A separate window for OBS with its own layout. Viewers can see the full Broadcast layout while you drive with Minimal.",
      },
      {
        icon: "vr",
        title: "VR",
        text: "Each overlay is a normal window, so OpenKneeboard can show it inside your headset.",
      },
    ],
  },
  performance: {
    eyebrow: "Performance",
    title: "Light on your PC",
    lede1:
      "Many overlays are small web pages, and each one runs inside its own copy of a web browser. Every copy needs memory and processor time from the same PC that runs iRacing.",
    lede2:
      "Slipstream is a native Windows program with no browser inside. It draws every widget on your graphics card, in a single transparent layer for each monitor, so adding widgets adds very little work.",
    footnote:
      "These are the targets for version 1.0, and automated benchmarks measure them on every change. The first measurement of the overlay layer came in at about 0.29 ms per frame at 1440p.",
    stats: [
      ["Frame rate cost", "≤ 1%", "on average, with the Broadcast layout"],
      ["Graphics card time", "≤ 0.5 ms", "per frame for all widgets at 1440p"],
      ["Memory", "≤ 150 MB", "for the whole app"],
      ["Processor", "≤ 1%", "of your total CPU"],
      ["Delay", "≤ 1 frame", "from the sim to your screen at 60 Hz"],
      ["Download", "≤ 25 MB", "and updates fetch only what changed"],
    ],
  },
  safety: {
    eyebrow: "Your account",
    title: "Safe to use with iRacing",
    lede: "Slipstream reads the telemetry that iRacing shares through its official SDK, the same data every telemetry app uses. It never changes the sim, its memory or its files.",
    checksHtml: [
      "Goes online only to check for updates, which you can turn off, and to send crash reports, which stay off unless you turn them on.",
      "Never records or sends driver names or iRacing customer IDs.",
      "Keeps your settings and logs on your PC, in <code>%APPDATA%\\Slipstream</code>.",
    ],
  },
  install: {
    eyebrow: "Install",
    title: "Get Slipstream",
    lede: "Downloads come from GitHub Releases. The installer needs no admin rights and keeps Slipstream up to date.",
    recommended: "Recommended",
    installerTitle: "Installer",
    installerText: "Run it and Slipstream starts in the system tray. Updates install from inside the app.",
    installerButton: "Download installer",
    wingetTitle: "winget",
    wingetText: "Windows' own package manager. Open a terminal and run:",
    wingetCopy: "Copy the winget command",
    wingetNote: "Available once the first stable version is out.",
    portableTitle: "Portable zip",
    portableTextHtml:
      "Nothing to install and no automatic updates. Unzip it anywhere and run <code>Slipstream.exe</code>.",
    portableButton: "Download zip",
    buildTitle: "Build it yourself",
    buildTextHtml:
      'For developers, with <a href="https://rustup.rs/">Rust</a> installed. It also builds on macOS and Linux to play back recorded telemetry.',
    buildCopy: "Copy the build commands",
    mockNoteHtml: "Add <code>-- --mock</code> to the last line to try it with sample data, without iRacing.",
    steps: [
      ["Set iRacing to borderless", "In iRacing's graphics options, choose borderless windowed. Overlays can't show over exclusive fullscreen."],
      ["Start Slipstream", "It waits in the system tray and shows your widgets when you get in the car."],
      ["Set up your screen", "Open edit mode from the tray icon, pick a layout and move the widgets where you want them."],
    ],
    requirementsHtml:
      "<strong>Requirements:</strong> Windows 10 (22H2) or Windows 11, 64-bit. Early versions may not be signed yet, so Windows SmartScreen can show a warning. Choose <em>More info</em>, then <em>Run anyway</em>.",
  },
  faq: {
    eyebrow: "Questions",
    title: "FAQ",
    items: [
      {
        q: "Will it lower my frame rate?",
        aHtml:
          "Very little. Slipstream runs as a native Windows program and draws on your graphics card, with no web browser underneath. The goal for version 1.0 is less than 1% of your frame rate with the full Broadcast layout.",
      },
      {
        q: "Is it really free?",
        aHtml: "Yes. There is no subscription, paid tier or account. The code is open source under the MIT licence.",
      },
      {
        q: "Can it get my iRacing account in trouble?",
        aHtml:
          "It reads iRacing's official telemetry, like every other telemetry app, and never changes anything in the sim.",
      },
      {
        q: "How finished is it?",
        aHtml:
          "It's an early preview. All fifteen widgets, the layout editor, profiles, replay and the stream window work, but they still need testing in live races, and there is no stable version yet.",
      },
      {
        q: "Does it work on Mac or Linux?",
        aHtml:
          "iRacing runs on Windows, so the overlays do too. Developers can build Slipstream on macOS or Linux and play back recorded telemetry.",
      },
      {
        q: "Can I show it on my stream?",
        aHtml: `Yes. Turn on the stream canvas in Settings and add it to OBS as a Window Capture source. The <a href="${guide}">streaming and VR guide</a> has the steps.`,
      },
      {
        q: "Where do I report a bug?",
        aHtml: `Open an issue on <a href="${ISSUES_URL}">GitHub</a>. Suggestions are welcome there too.`,
      },
    ],
  },
  oss: {
    eyebrow: "Open source",
    title: "Made in the open",
    text: "Anyone can read the code, report a bug or suggest a change on GitHub. You don't need iRacing to help: every widget can run on recorded telemetry.",
    github: "View on GitHub",
    releases: "All releases",
  },
  footer: {
    source: "Source code",
    releases: "Releases",
    changelog: "Changelog",
    bug: "Report a bug",
    legalHtml:
      'Slipstream is an independent project for iRacing. It is not affiliated with or endorsed by iRacing.com Motorsport Simulations. The widget designs follow <a href="https://github.com/tariknz/irdashies">irDashies</a> (MIT). Slipstream is released under the MIT licence.',
  },
  guide: {
    back: "← Back to Slipstream",
    onThisPage: "On this page",
    eyebrow: "Guide",
    stuckHtml: `Stuck? <a href="${ISSUES_URL}">Open an issue on GitHub</a> and tell us what you see.`,
  },
};

export type Dict = typeof en;
