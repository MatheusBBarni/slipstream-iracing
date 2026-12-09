//! Rewrites the session YAML inside an `.ibt` file so it no longer
//! identifies anyone, before the file is committed as a test fixture
//! (PRD "Testing strategy → Fixture corpus", NFR-24).
//!
//! Names, customer and team IDs and club names become stable pseudonyms
//! derived from the car index (`UserName: Driver 7`, `UserID: 1007`). Every
//! byte outside the YAML is kept. If the new YAML is shorter it is padded
//! (with the file's own NUL padding, or spaces) so no offset moves; if it is
//! longer, everything after it shifts and the header offsets are fixed.
//!
//! The rewrite works on bytes, line by line, so it is independent of the
//! YAML's encoding (iso-8859-1 or UTF-8) and never needs to decode a name.
//! Nothing here prints or logs an original value.

use std::collections::HashMap;

use slipstream_telemetry::ibt::{HEADER_LEN, IbtError, IbtHeader, MAX_BUFS};

#[derive(Debug, thiserror::Error)]
pub enum AnonymiseError {
    #[error(transparent)]
    Header(#[from] IbtError),
    #[error("the session YAML lies outside the file")]
    YamlOutOfRange,
    #[error("the rewritten file would exceed the .ibt size limits")]
    TooLarge,
}

/// What was rewritten. Counts only, never values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Driver entries seen (`UserName` lines).
    pub drivers: usize,
    /// Values rewritten.
    pub fields: usize,
    pub yaml_len_before: usize,
    pub yaml_len_after: usize,
    /// Bytes everything after the YAML moved by (0 when it was padded).
    pub shift: usize,
    /// Original private values (3+ characters) that still occur somewhere
    /// in the rewritten YAML, e.g. a team name reused as a radio channel
    /// name. Review the file by hand if this is not zero.
    pub leftovers: usize,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} driver entries, {} values rewritten; YAML {} -> {} bytes",
            self.drivers, self.fields, self.yaml_len_before, self.yaml_len_after
        )?;
        if self.shift > 0 {
            write!(f, ", data after it moved by {} bytes", self.shift)?;
        }
        if self.leftovers > 0 {
            write!(
                f,
                "; WARNING: {} original values still appear in the YAML, review it before committing",
                self.leftovers
            )?;
        }
        Ok(())
    }
}

/// Anonymises a whole `.ibt` file.
pub fn anonymise_ibt(file: &[u8]) -> Result<(Vec<u8>, Report), AnonymiseError> {
    let mut header = IbtHeader::parse(file)?;
    let Some(range) = header.session_info_range() else {
        return Ok((file.to_vec(), Report::default()));
    };
    let old = file
        .get(range.clone())
        .ok_or(AnonymiseError::YamlOutOfRange)?;
    let text_len = old.iter().position(|b| *b == 0).unwrap_or(old.len());
    let (text, report) = anonymise_yaml(&old[..text_len]);

    let mut region = text;
    if region.len() <= old.len() {
        // Pad in place: keep the file's NUL padding style, else spaces.
        let pad = if text_len < old.len() { 0 } else { b' ' };
        region.resize(old.len(), pad);
    } else {
        // Keep the original NUL tail after the longer text.
        region.extend_from_slice(&old[text_len..]);
    }
    let shift = region.len() - old.len();

    let mut out = Vec::with_capacity(file.len() + shift);
    out.extend_from_slice(&file[..range.start]);
    out.extend_from_slice(&region);
    out.extend_from_slice(&file[range.end..]);

    if shift > 0 {
        let delta = i32::try_from(shift).map_err(|_| AnonymiseError::TooLarge)?;
        let old_end = range.end;
        let moved = |offset: i32| usize::try_from(offset).is_ok_and(|o| o >= old_end);
        let bump = |offset: &mut i32| -> Result<(), AnonymiseError> {
            if moved(*offset) {
                *offset = offset.checked_add(delta).ok_or(AnonymiseError::TooLarge)?;
            }
            Ok(())
        };
        header.session_info_len = header
            .session_info_len
            .checked_add(delta)
            .ok_or(AnonymiseError::TooLarge)?;
        bump(&mut header.var_header_offset)?;
        for buf in header.var_bufs.iter_mut().take(MAX_BUFS) {
            bump(&mut buf.buf_offset)?;
        }
        out[..HEADER_LEN].copy_from_slice(&header.to_bytes());
    }

    Ok((out, Report { shift, ..report }))
}

/// Keys whose value is replaced, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    /// `Driver 7`
    Name,
    /// `D7`
    Short,
    /// `Team 7`
    Team,
    /// `1007` (negative IDs such as the pace car's `-1` are kept)
    PersonId,
    /// `2007`, or `0` kept as `0` (no team)
    TeamId,
    /// The player's own `DriverUserID`: `1000 + DriverCarIdx`.
    PlayerId,
    /// A fixed replacement.
    Fixed(&'static str),
}

const RULES: &[(&str, Rule)] = &[
    ("UserName", Rule::Name),
    ("AbbrevName", Rule::Short),
    ("Initials", Rule::Short),
    ("TeamName", Rule::Team),
    ("UserID", Rule::PersonId),
    ("CustID", Rule::PersonId),
    ("TeamID", Rule::TeamId),
    ("DriverUserID", Rule::PlayerId),
    ("ClubName", Rule::Fixed("Club")),
    ("ClubID", Rule::Fixed("0")),
    ("SessionID", Rule::Fixed("0")),
    ("SubSessionID", Rule::Fixed("0")),
    ("DriverSetupName", Rule::Fixed("setup.sto")),
    // The recording's own path, under the Windows profile folder (the
    // account name).
    ("TelemetryDiskFile", Rule::Fixed("telemetry.ibt")),
    ("LeagueID", Rule::Fixed("0")),
];

/// Values this long or longer are checked for leftovers.
const LEFTOVER_MIN_LEN: usize = 3;

/// Anonymises session YAML bytes (any encoding).
pub fn anonymise_yaml(yaml: &[u8]) -> (Vec<u8>, Report) {
    let mut out = Vec::with_capacity(yaml.len() + 256);
    let mut report = Report {
        yaml_len_before: yaml.len(),
        ..Report::default()
    };
    let mut car: Option<i64> = None;
    let mut player_car: Option<i64> = None;
    // Values seen outside a car entry get pseudonyms by first appearance.
    let mut strangers: HashMap<Vec<u8>, i64> = HashMap::new();
    let mut originals: Vec<Vec<u8>> = Vec::new();

    for line in yaml.split_inclusive(|b| *b == b'\n') {
        let Some(parsed) = Line::parse(line) else {
            out.extend_from_slice(line);
            continue;
        };
        match parsed.key {
            b"CarIdx" => car = parse_int(parsed.value),
            b"DriverCarIdx" => player_car = parse_int(parsed.value),
            _ => {}
        }
        let Some(rule) = RULES
            .iter()
            .find(|(key, _)| key.as_bytes() == parsed.key)
            .map(|(_, rule)| *rule)
        else {
            out.extend_from_slice(line);
            continue;
        };

        let value = trim_quotes(parsed.value);
        let n = match (rule, car) {
            (Rule::PlayerId, _) => player_car,
            (_, Some(car)) => Some(car),
            (_, None) => {
                let next = 900 + i64::try_from(strangers.len()).unwrap_or(0);
                Some(*strangers.entry(value.to_vec()).or_insert(next))
            }
        };
        let replacement = match rule {
            Rule::Name => n.map(|n| format!("Driver {n}")),
            Rule::Short => n.map(|n| format!("D{n}")),
            Rule::Team => n.map(|n| format!("Team {n}")),
            Rule::PersonId if parse_int(value).is_some_and(|v| v < 0) => None,
            Rule::PersonId | Rule::PlayerId => Some(format!("{}", 1000 + n.unwrap_or(0))),
            Rule::TeamId if parse_int(value) == Some(0) => None,
            Rule::TeamId => n.map(|n| format!("{}", 2000 + n)),
            Rule::Fixed(text) => Some(text.to_owned()),
        };
        let Some(replacement) = replacement else {
            out.extend_from_slice(line);
            continue;
        };

        if rule == Rule::Name {
            report.drivers += 1;
        }
        if value.len() >= LEFTOVER_MIN_LEN && value != replacement.as_bytes() {
            originals.push(value.to_vec());
        }
        report.fields += 1;
        out.extend_from_slice(parsed.prefix);
        out.extend_from_slice(replacement.as_bytes());
        out.extend_from_slice(parsed.ending);
    }

    originals.sort();
    originals.dedup();
    report.leftovers = originals
        .iter()
        .filter(|value| contains(&out, value))
        .count();
    report.yaml_len_after = out.len();
    (out, report)
}

/// One `key: value` line, split into borrowed parts.
struct Line<'a> {
    /// Everything up to and including `key: `.
    prefix: &'a [u8],
    key: &'a [u8],
    value: &'a [u8],
    /// `\n`, `\r\n` or nothing.
    ending: &'a [u8],
}

impl<'a> Line<'a> {
    fn parse(line: &'a [u8]) -> Option<Self> {
        let body_len = line
            .iter()
            .rposition(|b| *b != b'\n' && *b != b'\r')
            .map_or(0, |ix| ix + 1);
        let (body, ending) = line.split_at(body_len);
        let indent = body.iter().take_while(|b| **b == b' ').count();
        let mut key_start = indent;
        if body[indent..].starts_with(b"- ") {
            key_start += 2;
        }
        let colon = key_start + body[key_start..].iter().position(|b| *b == b':')?;
        let key = &body[key_start..colon];
        if key.is_empty() || !key.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_') {
            return None;
        }
        // `key:` must be followed by a space or the end of the line.
        let after = &body[colon + 1..];
        if !(after.is_empty() || after.starts_with(b" ")) {
            return None;
        }
        let value_start = colon + 1 + after.iter().take_while(|b| **b == b' ').count();
        let prefix_end = if after.is_empty() {
            colon + 1
        } else {
            colon + 2
        };
        Some(Self {
            prefix: &body[..prefix_end],
            key,
            value: body[value_start..].trim_ascii_end(),
            ending,
        })
    }
}

fn trim_quotes(value: &[u8]) -> &[u8] {
    match value {
        [b'"', inner @ .., b'"'] => inner,
        _ => value,
    }
}

fn parse_int(value: &[u8]) -> Option<i64> {
    std::str::from_utf8(trim_quotes(value))
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use slipstream_model::session::SessionInfo;
    use slipstream_telemetry::replay;
    use slipstream_telemetry::source::{SourceEvent, TelemetrySource};
    use slipstream_telemetry::test_support::{
        SAMPLE_PRIVATE_STRINGS, TempFile, sample_ibt, sample_session_yaml,
    };

    fn assert_no_private_strings(bytes: &[u8]) {
        for private in SAMPLE_PRIVATE_STRINGS {
            assert!(
                !contains(bytes, private.as_bytes()),
                "a private sample value survived"
            );
        }
    }

    #[test]
    fn yaml_names_and_ids_become_pseudonyms() {
        let (out, report) = anonymise_yaml(sample_session_yaml().as_bytes());
        assert_no_private_strings(&out);
        assert_eq!(report.drivers, 3);
        assert_eq!(report.leftovers, 0);

        let text = String::from_utf8(out).expect("ascii in, ascii out");
        let info = SessionInfo::from_yaml(&text).expect("still valid YAML");
        let alice = info.driver(0).expect("car 0");
        assert_eq!(alice.user_name, "Driver 0");
        assert_eq!(alice.abbrev_name, "D0");
        assert_eq!(alice.user_id, 1000);
        assert_eq!(alice.team_name, "Team 0");
        let bob = info.driver(1).expect("car 1");
        assert_eq!(bob.user_name, "Driver 1");
        assert_eq!(bob.user_id, 1001);
        assert!(
            text.contains("   TeamID: 2001\n"),
            "team ids follow the car"
        );
        assert!(text.contains("   TeamID: 0\n"), "no-team stays 0");
        assert!(text.contains("   UserID: -1\n"), "pace car id is kept");
        assert!(text.contains(" DriverUserID: 1000\n"));
        // Everything that is not personal is untouched.
        assert_eq!(info.weekend_info.track_id, 999);
        assert_eq!(info.driver_info.driver_car_idx, 0);
        assert_eq!(bob.lic_string, "C 2.50");
        assert_eq!(info.session_info.sessions[0].results_positions.len(), 2);
    }

    #[test]
    fn is_stable_and_idempotent() {
        let (once, _) = anonymise_yaml(sample_session_yaml().as_bytes());
        let (again, _) = anonymise_yaml(sample_session_yaml().as_bytes());
        assert_eq!(once, again);
        let (twice, _) = anonymise_yaml(&once);
        assert_eq!(once, twice);
    }

    #[test]
    fn keeps_crlf_and_latin1_bytes_outside_names() {
        let yaml = b"DriverInfo:\r\n Drivers:\r\n - CarIdx: 4\r\n   UserName: Jos\xe9 P\xe9rez\r\n   CarScreenName: Caf\xe9 Racer\r\n";
        let (out, report) = anonymise_yaml(yaml);
        assert_eq!(report.fields, 1);
        assert_eq!(
            out,
            b"DriverInfo:\r\n Drivers:\r\n - CarIdx: 4\r\n   UserName: Driver 4\r\n   CarScreenName: Caf\xe9 Racer\r\n"
        );
    }

    #[test]
    fn reports_leftovers_without_values() {
        let yaml = b" Drivers:\n - CarIdx: 1\n   TeamName: Night Owls\nRadioInfo:\n - FrequencyName: Night Owls\n";
        let (_, report) = anonymise_yaml(yaml);
        assert_eq!(report.leftovers, 1);
        assert!(!report.to_string().contains("Night"));
    }

    #[test]
    fn telemetry_path_and_league_are_replaced() {
        let yaml = b"WeekendInfo:\n LeagueID: 4321\n TelemetryOptions:\n  TelemetryDiskFile: \"C:\\Users\\Jane Doe\\Documents\\iRacing\\telemetry\\a.ibt\"\n";
        let (out, report) = anonymise_yaml(yaml);
        let text = String::from_utf8_lossy(&out);
        assert!(!text.contains("Jane"), "{text}");
        assert!(!text.contains("4321"), "{text}");
        assert!(text.contains("TelemetryDiskFile: telemetry.ibt"), "{text}");
        assert_eq!(report.leftovers, 0);
    }

    fn rows_after_yaml(file: &[u8]) -> Vec<u8> {
        let header = IbtHeader::parse(file).expect("header");
        let end = header.session_info_range().expect("yaml").end;
        file[end..].to_vec()
    }

    async fn replayed_ticks_and_names(file: &[u8]) -> (Vec<i32>, Vec<String>) {
        let temp = TempFile::with_bytes("anon", file).expect("temp file");
        let mut source = replay::open(temp.path()).expect("replays");
        let mut ticks = Vec::new();
        let mut names = Vec::new();
        loop {
            match source.next_event().await.expect("readable") {
                Some(SourceEvent::Session(update)) => {
                    names = update
                        .info
                        .driver_info
                        .drivers
                        .iter()
                        .map(|d| d.user_name.clone())
                        .collect();
                }
                Some(SourceEvent::Frame(frame)) => ticks.push(frame.player.session_tick),
                Some(SourceEvent::EndOfReplay) | None => break,
                Some(_) => {}
            }
        }
        (ticks, names)
    }

    #[tokio::test(start_paused = true)]
    async fn shorter_yaml_is_padded_in_place() {
        let input = sample_ibt(5).build();
        let (output, report) = anonymise_ibt(&input).expect("anonymises");
        assert_eq!(report.shift, 0);
        assert_eq!(output.len(), input.len());
        assert_no_private_strings(&output);

        let start = sample_ibt(0).session_info_offset();
        assert_eq!(output[..start], input[..start], "headers are untouched");
        assert_eq!(rows_after_yaml(&output), rows_after_yaml(&input));

        let (ticks, names) = replayed_ticks_and_names(&output).await;
        assert_eq!(ticks, vec![0, 1, 2, 3, 4]);
        assert_eq!(names, vec!["Driver 0", "Driver 1", "Driver 2"]);
    }

    #[tokio::test(start_paused = true)]
    async fn longer_yaml_shifts_rows_and_fixes_offsets() {
        // Tiny names grow into longer pseudonyms.
        let yaml = "---\nDriverInfo:\n DriverCarIdx: 11\n DriverUserID: 9\n Drivers:\n - CarIdx: 11\n   UserName: Al\n   UserID: 9\n - CarIdx: 12\n   UserName: Bo\n   UserID: 8\n...\n";
        let mut builder = sample_ibt(0).session_yaml(yaml);
        for k in 0..4 {
            builder.frame(|row| slipstream_telemetry::test_support::fill_sample_row(row, k));
        }
        let input = builder.build();
        let (output, report) = anonymise_ibt(&input).expect("anonymises");
        assert!(report.shift > 0);
        assert_eq!(output.len(), input.len() + report.shift);

        let before = IbtHeader::parse(&input).expect("header");
        let after = IbtHeader::parse(&output).expect("header");
        let shift = i32::try_from(report.shift).expect("small");
        assert_eq!(after.session_info_len, before.session_info_len + shift);
        assert_eq!(after.session_info_offset, before.session_info_offset);
        assert_eq!(after.var_header_offset, before.var_header_offset);
        assert_eq!(
            after.var_bufs[0].buf_offset,
            before.var_bufs[0].buf_offset + shift
        );
        assert_eq!(rows_after_yaml(&output), rows_after_yaml(&input));

        let (ticks, names) = replayed_ticks_and_names(&output).await;
        assert_eq!(ticks, vec![0, 1, 2, 3]);
        assert_eq!(names, vec!["Driver 11", "Driver 12"]);
        let text = String::from_utf8_lossy(&output);
        assert!(text.contains(" DriverUserID: 1011\n"));
    }

    #[test]
    fn rejects_files_that_are_not_ibt() {
        assert!(anonymise_ibt(b"definitely not telemetry").is_err());
    }
}
