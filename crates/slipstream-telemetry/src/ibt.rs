//! The iRacing `.ibt` file layout, as far as Slipstream needs it.
//!
//! An `.ibt` file is the live memory-map layout written to disk:
//!
//! | Offset | Size | Contents |
//! | --- | --- | --- |
//! | 0 | 112 | `irsdk_header` (version, tick rate, session info and var header offsets, `varBuf[4]`) |
//! | 112 | 32 | `irsdk_diskSubHeader` (start date and time, lap and record counts) |
//! | `varHeaderOffset` | 144 × `numVars` | `irsdk_varHeader` table |
//! | `sessionInfoOffset` | `sessionInfoLen` | session YAML (iso-8859-1 unless the sim writes UTF-8) |
//! | `varBuf[0].bufOffset` | `bufLen` × records | one telemetry row per tick |
//!
//! pitwall's `IbtReader` reads the frames. This module parses the headers
//! itself because pitwall loses two things we need: the exact SDK type of
//! each variable (it reports bitfields as plain ints in `.ibt` files) and the
//! raw session YAML bytes (it rejects YAML that is not UTF-8, which is the
//! sim's default encoding). `ibt-anonymise` uses it to rewrite the YAML.

use std::ops::Range;

use slipstream_model::input::{VarKind, VarMeta};

use crate::decode::VarLayout;

/// Size of `irsdk_header`.
pub const HEADER_LEN: usize = 112;
/// Size of `irsdk_diskSubHeader`, which follows the header in `.ibt` files.
pub const DISK_SUB_HEADER_LEN: usize = 32;
/// Size of one `irsdk_varHeader`.
pub const VAR_HEADER_LEN: usize = 144;
/// `IRSDK_MAX_BUFS`.
pub const MAX_BUFS: usize = 4;
/// The only header version the SDK has ever shipped.
pub const SDK_VERSION: i32 = 2;

const VAR_NAME_LEN: usize = 32;
const VAR_DESC_LEN: usize = 64;
const VAR_UNIT_LEN: usize = 32;

/// A malformed `.ibt` header.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IbtError {
    #[error("the file is too short to be an .ibt file")]
    Truncated,
    #[error("unsupported .ibt header version {0}")]
    Version(i32),
    #[error("invalid .ibt header: {0}")]
    Invalid(&'static str),
}

/// One `irsdk_varBuf` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VarBuf {
    pub tick_count: i32,
    pub buf_offset: i32,
}

/// `irsdk_header`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IbtHeader {
    pub version: i32,
    pub status: i32,
    pub tick_rate: i32,
    pub session_info_update: i32,
    pub session_info_len: i32,
    pub session_info_offset: i32,
    pub num_vars: i32,
    pub var_header_offset: i32,
    pub num_buf: i32,
    pub buf_len: i32,
    pub var_bufs: [VarBuf; MAX_BUFS],
}

impl IbtHeader {
    /// Parses and sanity-checks the first [`HEADER_LEN`] bytes of a file.
    pub fn parse(bytes: &[u8]) -> Result<Self, IbtError> {
        let field = |ix: usize| read_i32(bytes, ix * 4).ok_or(IbtError::Truncated);
        let mut var_bufs = [VarBuf::default(); MAX_BUFS];
        for (ix, buf) in var_bufs.iter_mut().enumerate() {
            let at = 48 + ix * 16;
            buf.tick_count = read_i32(bytes, at).ok_or(IbtError::Truncated)?;
            buf.buf_offset = read_i32(bytes, at + 4).ok_or(IbtError::Truncated)?;
        }
        let header = Self {
            version: field(0)?,
            status: field(1)?,
            tick_rate: field(2)?,
            session_info_update: field(3)?,
            session_info_len: field(4)?,
            session_info_offset: field(5)?,
            num_vars: field(6)?,
            var_header_offset: field(7)?,
            num_buf: field(8)?,
            buf_len: field(9)?,
            var_bufs,
        };
        header.validate()?;
        Ok(header)
    }

    fn validate(&self) -> Result<(), IbtError> {
        if self.version != SDK_VERSION {
            return Err(IbtError::Version(self.version));
        }
        if self.num_vars < 0 || self.num_vars > 10_000 {
            return Err(IbtError::Invalid("variable count"));
        }
        if self.buf_len < 0 || self.buf_len > 100_000_000 {
            return Err(IbtError::Invalid("row length"));
        }
        if self.session_info_len < 0 || self.session_info_offset < 0 || self.var_header_offset < 0 {
            return Err(IbtError::Invalid("negative offset"));
        }
        Ok(())
    }

    /// Serialises the header back into its 112-byte layout.
    pub fn to_bytes(&self) -> [u8; HEADER_LEN] {
        let mut out = [0u8; HEADER_LEN];
        let fields = [
            self.version,
            self.status,
            self.tick_rate,
            self.session_info_update,
            self.session_info_len,
            self.session_info_offset,
            self.num_vars,
            self.var_header_offset,
            self.num_buf,
            self.buf_len,
        ];
        for (ix, value) in fields.iter().enumerate() {
            write_i32(&mut out, ix * 4, *value);
        }
        for (ix, buf) in self.var_bufs.iter().enumerate() {
            let at = 48 + ix * 16;
            write_i32(&mut out, at, buf.tick_count);
            write_i32(&mut out, at + 4, buf.buf_offset);
        }
        out
    }

    /// Byte range of the session YAML, if the header declares one.
    pub fn session_info_range(&self) -> Option<Range<usize>> {
        let start = usize::try_from(self.session_info_offset).ok()?;
        let len = usize::try_from(self.session_info_len).ok()?;
        (start > 0 && len > 0).then(|| start..start.saturating_add(len))
    }

    /// Byte range of the variable header table.
    pub fn var_headers_range(&self) -> Option<Range<usize>> {
        let start = usize::try_from(self.var_header_offset).ok()?;
        let count = usize::try_from(self.num_vars).ok()?;
        let len = count.checked_mul(VAR_HEADER_LEN)?;
        Some(start..start.checked_add(len)?)
    }

    /// Length of one telemetry row.
    pub fn row_len(&self) -> usize {
        usize::try_from(self.buf_len).unwrap_or(0)
    }
}

/// `irsdk_diskSubHeader`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DiskSubHeader {
    /// `time_t` of the session start.
    pub start_date: i64,
    pub start_time: f64,
    pub end_time: f64,
    pub lap_count: i32,
    pub record_count: i32,
}

impl DiskSubHeader {
    /// Parses the 32 bytes at offset [`HEADER_LEN`].
    pub fn parse(bytes: &[u8]) -> Result<Self, IbtError> {
        let at = |n: usize| HEADER_LEN + n;
        Ok(Self {
            start_date: read_array::<8>(bytes, at(0))
                .map(i64::from_le_bytes)
                .ok_or(IbtError::Truncated)?,
            start_time: read_array::<8>(bytes, at(8))
                .map(f64::from_le_bytes)
                .ok_or(IbtError::Truncated)?,
            end_time: read_array::<8>(bytes, at(16))
                .map(f64::from_le_bytes)
                .ok_or(IbtError::Truncated)?,
            lap_count: read_i32(bytes, at(24)).ok_or(IbtError::Truncated)?,
            record_count: read_i32(bytes, at(28)).ok_or(IbtError::Truncated)?,
        })
    }

    pub fn to_bytes(&self) -> [u8; DISK_SUB_HEADER_LEN] {
        let mut out = [0u8; DISK_SUB_HEADER_LEN];
        out[0..8].copy_from_slice(&self.start_date.to_le_bytes());
        out[8..16].copy_from_slice(&self.start_time.to_le_bytes());
        out[16..24].copy_from_slice(&self.end_time.to_le_bytes());
        write_i32(&mut out, 24, self.lap_count);
        write_i32(&mut out, 28, self.record_count);
        out
    }
}

/// Maps `irsdk_VarType`.
pub fn kind_from_raw(raw: i32) -> Option<VarKind> {
    match raw {
        0 => Some(VarKind::Char),
        1 => Some(VarKind::Bool),
        2 => Some(VarKind::Int),
        3 => Some(VarKind::Bitfield),
        4 => Some(VarKind::Float),
        5 => Some(VarKind::Double),
        _ => None,
    }
}

/// Inverse of [`kind_from_raw`].
pub fn kind_to_raw(kind: VarKind) -> i32 {
    match kind {
        VarKind::Char => 0,
        VarKind::Bool => 1,
        VarKind::Int => 2,
        VarKind::Bitfield => 3,
        VarKind::Float => 4,
        VarKind::Double => 5,
    }
}

/// Parses an `irsdk_varHeader` table (the bytes of
/// [`IbtHeader::var_headers_range`]). Entries with an empty name, an unknown
/// type or a non-positive count are skipped, as the SDK does.
pub fn parse_var_headers(bytes: &[u8]) -> Vec<VarLayout> {
    bytes
        .as_chunks::<VAR_HEADER_LEN>()
        .0
        .iter()
        .filter_map(|raw| parse_var_header(raw))
        .collect()
}

fn parse_var_header(raw: &[u8]) -> Option<VarLayout> {
    let kind = kind_from_raw(read_i32(raw, 0)?)?;
    let offset = usize::try_from(read_i32(raw, 4)?).ok()?;
    let count = usize::try_from(read_i32(raw, 8)?).ok().filter(|c| *c > 0)?;
    let name = c_string(raw.get(16..16 + VAR_NAME_LEN)?);
    if name.is_empty() {
        return None;
    }
    let desc = c_string(raw.get(48..48 + VAR_DESC_LEN)?);
    let unit = c_string(raw.get(112..112 + VAR_UNIT_LEN)?);
    let meta = VarMeta::new(name, unit, kind)
        .with_description(desc)
        .with_count(count);
    Some(VarLayout::new(meta, offset))
}

/// Encodes one `irsdk_varHeader` (names are truncated to fit and
/// NUL-terminated).
pub fn encode_var_header(layout: &VarLayout) -> [u8; VAR_HEADER_LEN] {
    let mut out = [0u8; VAR_HEADER_LEN];
    write_i32(&mut out, 0, kind_to_raw(layout.meta.kind));
    write_i32(
        &mut out,
        4,
        i32::try_from(layout.offset).unwrap_or(i32::MAX),
    );
    write_i32(
        &mut out,
        8,
        i32::try_from(layout.meta.count).unwrap_or(i32::MAX),
    );
    put_c_string(&mut out[16..16 + VAR_NAME_LEN], &layout.meta.name);
    put_c_string(&mut out[48..48 + VAR_DESC_LEN], &layout.meta.description);
    put_c_string(&mut out[112..112 + VAR_UNIT_LEN], &layout.meta.unit);
    out
}

fn c_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    crate::decode::decode_sim_text(&bytes[..end])
}

fn put_c_string(dst: &mut [u8], value: &str) {
    let max = dst.len().saturating_sub(1);
    let bytes = value.as_bytes();
    let len = bytes.len().min(max);
    dst[..len].copy_from_slice(&bytes[..len]);
}

fn read_array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn read_i32(bytes: &[u8], at: usize) -> Option<i32> {
    read_array::<4>(bytes, at).map(i32::from_le_bytes)
}

fn write_i32(bytes: &mut [u8], at: usize, value: i32) {
    if let Some(dst) = bytes.get_mut(at..at + 4) {
        dst.copy_from_slice(&value.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trips() {
        let mut header = IbtHeader {
            version: SDK_VERSION,
            tick_rate: 60,
            session_info_update: 3,
            session_info_len: 100,
            session_info_offset: 1000,
            num_vars: 2,
            var_header_offset: 144,
            num_buf: 1,
            buf_len: 12,
            ..IbtHeader::default()
        };
        header.var_bufs[0].buf_offset = 1100;
        let bytes = header.to_bytes();
        assert_eq!(IbtHeader::parse(&bytes), Ok(header));
        assert_eq!(header.session_info_range(), Some(1000..1100));
        assert_eq!(header.var_headers_range(), Some(144..432));
    }

    #[test]
    fn rejects_short_and_wrong_version() {
        assert_eq!(IbtHeader::parse(&[0u8; 10]), Err(IbtError::Truncated));
        let header = IbtHeader {
            version: 9,
            ..IbtHeader::default()
        };
        assert_eq!(
            IbtHeader::parse(&header.to_bytes()),
            Err(IbtError::Version(9))
        );
    }

    #[test]
    fn var_header_round_trips() {
        let layout = VarLayout::new(
            VarMeta::new("CarIdxLapDistPct", "%", VarKind::Float)
                .with_description("Percentage distance around lap by car index")
                .with_count(64),
            96,
        );
        let encoded = encode_var_header(&layout);
        assert_eq!(parse_var_headers(&encoded), vec![layout]);
    }

    #[test]
    fn skips_invalid_var_headers() {
        let mut bad_type = encode_var_header(&VarLayout::new(
            VarMeta::new("Speed", "m/s", VarKind::Float),
            0,
        ));
        bad_type[0..4].copy_from_slice(&42i32.to_le_bytes());
        let empty_name = [0u8; VAR_HEADER_LEN];
        let mut table = bad_type.to_vec();
        table.extend_from_slice(&empty_name);
        assert!(parse_var_headers(&table).is_empty());
    }
}
