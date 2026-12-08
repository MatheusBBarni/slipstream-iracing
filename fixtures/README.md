# Telemetry fixtures

Recorded iRacing sessions (`.ibt`) are the backbone of Slipstream's tests: every algorithm and widget is checked against real telemetry replayed on any OS, so CI never needs iRacing (PRD "Testing strategy").

No fixture is committed yet. Until then, tests use synthetic files written by `slipstream_telemetry::test_support::IbtBuilder`. `record_mock_race` writes the built-in mock race in the sim's layout, and `crates/slipstream-telemetry/tests/mock_ibt_replay.rs` replays it end to end (file, decoder, engine). The nightly soak loops it with `--mock-ibt`. These files test the plumbing, not the sim: real recordings are still needed to check the algorithms against what iRacing actually publishes.

## Wanted

The corpus should cover:

- a sprint race (MX-5)
- a multi-class endurance stint (GT3 + LMP2)
- an oval with cautions
- qualifying
- practice with tows and resets
- a wet session
- a 60-car field

## Layout

Each fixture lives in its own folder with a short README:

```
fixtures/
  mx5-sprint-race/
    mx5-sprint-race.anon.ibt
    README.md
```

Only files named `*.anon.ibt` under `fixtures/` can be committed. `.gitignore` ignores every other `.ibt`, so a raw recording cannot be added by accident.

## Donating a fixture

1. **Record.** In iRacing, press `Alt+L` to start and stop telemetry logging. Files go to `Documents\iRacing\telemetry\`. Keep recordings short: a few laps around the event you want to capture is enough, and smaller files keep the repository light.
2. **Anonymise.** Run the file through `ibt-anonymise`. Never commit a file that skipped this step.

   ```bash
   cargo run -p ibt-anonymise -- "path/to/raw.ibt" fixtures/mx5-sprint-race/mx5-sprint-race.anon.ibt
   ```

   The tool rewrites the session YAML inside the file:

   | Field | Becomes |
   | --- | --- |
   | `UserName` | `Driver <car index>` |
   | `AbbrevName`, `Initials` | `D<car index>` |
   | `TeamName` | `Team <car index>` |
   | `UserID`, `CustID` | `1000 + car index` (the pace car's `-1` is kept) |
   | `TeamID` | `2000 + car index` (`0`, no team, is kept) |
   | `DriverUserID` | `1000 + DriverCarIdx` |
   | `ClubName`, `ClubID` | `Club`, `0` |
   | `SessionID`, `SubSessionID` | `0` (they lead to the public results page) |
   | `DriverSetupName` | `setup.sto` |
   | `TelemetryDiskFile` | `telemetry.ibt` (the path holds your Windows user name) |
   | `LeagueID` | `0` |

   Every other byte is kept, including all telemetry. Pseudonyms come from the car index, so they are stable within a file and match the `CarIdx*` arrays. The tool prints counts only, never a name or an ID.

   If it reports that original values still appear in the YAML (exit code 3), a name was reused somewhere it does not rewrite, such as a radio channel name. Open the YAML (the W15 Telemetry Inspector shows it) and check it by hand before going further.
3. **Check.** Replay the anonymised file in Slipstream's replay mode to confirm it still plays, and skim the session YAML for anything personal the tool cannot know about.
4. **Describe.** Add a `README.md` next to the file, covering:
   - car(s), track and configuration, session type
   - length (laps, minutes) and field size
   - what happens and when, by lap or session time: pit stops, cautions, tows or resets, weather changes, incidents
   - what the fixture is meant to test
5. **Open a pull request** with the folder. The file will be distributed with the repository, under its licence (MIT OR Apache-2.0).

## Privacy

Session YAML contains other drivers' names and iRacing customer IDs. Driver names and IDs are only shown locally and never sent anywhere (PRD "Privacy", NFR-24). That rule covers this repository too: anonymise first, always.
