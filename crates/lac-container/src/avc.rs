//! H.264 (AVC) bitstream details needed to splice re-encoded pictures into
//! a copied stream (smart cuts, see `lac_core::plan_smart_video_cut`).
//!
//! An MP4 track stores H.264 frames as NAL units with a length prefix
//! (ISO/IEC 14496-15 5.3.2) and its parameter sets in the sample entry's
//! `avcC` box (5.3.3.1). An encoder hands out Annex B byte streams (start
//! codes, ITU-T H.264 Annex B) with the parameter sets in band. Pictures
//! of both can live in one track as long as their parameter sets have
//! different ids: `avcC` holds up to 31 sequence and 255 picture parameter
//! sets, and every slice names the picture parameter set it uses (7.4.3).

use crate::{ContainerError, Result};

/// NAL unit type of a sequence parameter set (ITU-T H.264 Table 7-1).
pub const NAL_SPS: u8 = 7;
/// NAL unit type of a picture parameter set.
pub const NAL_PPS: u8 = 8;
/// NAL unit type of an access unit delimiter.
pub const NAL_AUD: u8 = 9;

/// The type of a NAL unit (the low five bits of its first byte).
pub fn nal_type(nal: &[u8]) -> u8 {
    nal.first().map_or(0, |b| b & 0x1f)
}

/// The contents of an `AVCDecoderConfigurationRecord` (the body of an
/// `avcC` box, ISO/IEC 14496-15 5.3.3.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvcConfig {
    /// `AVCProfileIndication`.
    pub profile: u8,
    /// `profile_compatibility` (the constraint flags).
    pub compatibility: u8,
    /// `AVCLevelIndication`.
    pub level: u8,
    /// Bytes of each NAL unit's length prefix in the samples (1, 2 or 4).
    pub length_size: u8,
    /// The sequence parameter set NAL units.
    pub sps: Vec<Vec<u8>>,
    /// The picture parameter set NAL units.
    pub pps: Vec<Vec<u8>>,
    /// Whatever follows the picture parameter sets (the chroma format and
    /// bit depth fields of the High profiles), kept as stored.
    pub rest: Vec<u8>,
}

impl AvcConfig {
    /// Parses the body of an `avcC` box.
    pub fn parse(data: &[u8]) -> Result<Self> {
        let bad = |reason: &str| ContainerError::Malformed {
            offset: 0,
            reason: format!("avcC: {reason}"),
        };
        if data.len() < 6 || data[0] != 1 {
            return Err(bad("not configuration version 1"));
        }
        let length_size = (data[4] & 3) + 1;
        if length_size == 3 {
            return Err(bad("3-byte NAL unit lengths"));
        }
        let mut pos = 5;
        let read_sets = |count: usize, pos: &mut usize| -> Result<Vec<Vec<u8>>> {
            let mut sets = Vec::with_capacity(count);
            for _ in 0..count {
                let len = data
                    .get(*pos..*pos + 2)
                    .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
                    .ok_or_else(|| bad("truncated parameter set"))?;
                let set = data
                    .get(*pos + 2..*pos + 2 + len)
                    .ok_or_else(|| bad("truncated parameter set"))?;
                sets.push(set.to_vec());
                *pos += 2 + len;
            }
            Ok(sets)
        };
        let n_sps = usize::from(data[pos] & 0x1f);
        pos += 1;
        let sps = read_sets(n_sps, &mut pos)?;
        let n_pps = usize::from(*data.get(pos).ok_or_else(|| bad("truncated"))?);
        pos += 1;
        let pps = read_sets(n_pps, &mut pos)?;
        Ok(AvcConfig {
            profile: data[1],
            compatibility: data[2],
            level: data[3],
            length_size,
            sps,
            pps,
            rest: data[pos..].to_vec(),
        })
    }

    /// The body of an `avcC` box with these contents.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        if self.sps.len() > 31 || self.pps.len() > 255 {
            return Err(ContainerError::TooLarge(
                "more than 31 sequence or 255 picture parameter sets".into(),
            ));
        }
        let mut out = vec![
            1,
            self.profile,
            self.compatibility,
            self.level,
            // 6 reserved bits set, lengthSizeMinusOne.
            0xfc | (self.length_size.saturating_sub(1) & 3),
            // 3 reserved bits set, numOfSequenceParameterSets.
            0xe0 | self.sps.len() as u8,
        ];
        let put_sets = |out: &mut Vec<u8>, sets: &[Vec<u8>]| -> Result<()> {
            for s in sets {
                let len = u16::try_from(s.len())
                    .map_err(|_| ContainerError::TooLarge("parameter set over 64 KiB".into()))?;
                out.extend_from_slice(&len.to_be_bytes());
                out.extend_from_slice(s);
            }
            Ok(())
        };
        put_sets(&mut out, &self.sps)?;
        out.push(self.pps.len() as u8);
        put_sets(&mut out, &self.pps)?;
        out.extend_from_slice(&self.rest);
        Ok(out)
    }

    /// The ids of the stored sequence and picture parameter sets.
    pub fn used_ids(&self) -> (Vec<u32>, Vec<u32>) {
        (
            self.sps.iter().filter_map(|s| sps_id(s)).collect(),
            self.pps.iter().filter_map(|p| pps_id(p)).collect(),
        )
    }

    /// Adds parameter sets that are not stored yet, keeping the existing
    /// ones (and their order) first. The profile and level announced are
    /// raised to cover the new sets; the constraint flags keep only what
    /// all of them promise.
    pub fn add(&mut self, sps: &[Vec<u8>], pps: &[Vec<u8>]) {
        for s in sps {
            if !self.sps.contains(s) {
                if let (Some(&profile), Some(&flags), Some(&level)) = (s.get(1), s.get(2), s.get(3))
                {
                    self.profile = self.profile.max(profile);
                    self.compatibility &= flags;
                    self.level = self.level.max(level);
                }
                self.sps.push(s.clone());
            }
        }
        for p in pps {
            if !self.pps.contains(p) {
                self.pps.push(p.clone());
            }
        }
    }
}

/// `seq_parameter_set_id` of a sequence parameter set NAL unit
/// (ITU-T H.264 7.3.2.1.1: after profile_idc, the constraint flags and
/// level_idc).
pub fn sps_id(nal: &[u8]) -> Option<u32> {
    if nal_type(nal) != NAL_SPS {
        return None;
    }
    let rbsp = unescape(nal.get(1..)?);
    let mut r = BitReader::new(rbsp.get(3..)?);
    r.ue()
}

/// `pic_parameter_set_id` of a picture parameter set NAL unit (7.3.2.2).
pub fn pps_id(nal: &[u8]) -> Option<u32> {
    if nal_type(nal) != NAL_PPS {
        return None;
    }
    let rbsp = unescape(nal.get(1..)?);
    BitReader::new(&rbsp).ue()
}

/// The NAL units of an Annex B byte stream, without start codes (and
/// without the trailing zero bytes before the next start code).
pub fn annex_b_units(data: &[u8]) -> Vec<&[u8]> {
    // Positions right after each start code (00 00 01; a fourth leading
    // zero belongs to the trailing zeros of the unit before).
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut units = Vec::with_capacity(starts.len());
    for (k, &s) in starts.iter().enumerate() {
        let mut end = starts.get(k + 1).map_or(data.len(), |&n| n - 3);
        while end > s && data[end - 1] == 0 {
            end -= 1;
        }
        if end > s {
            units.push(&data[s..end]);
        }
    }
    units
}

/// NAL units in MP4 sample form: each behind a big-endian length of
/// `length_size` bytes.
pub fn length_prefixed(units: &[&[u8]], length_size: u8) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for u in units {
        let len = u.len() as u64;
        let bytes = len.to_be_bytes();
        let n = usize::from(length_size);
        if n == 0 || n > 4 || (n < 8 && len >> (8 * n) != 0) {
            return Err(ContainerError::TooLarge(format!(
                "NAL unit of {len} bytes for {length_size}-byte lengths"
            )));
        }
        out.extend_from_slice(&bytes[8 - n..]);
        out.extend_from_slice(u);
    }
    Ok(out)
}

/// A copy of the `stsd` box `stsd` (header included) whose first sample
/// entry's `avcC` box holds `config` instead.
pub fn replace_avcc(stsd: &[u8], config: &AvcConfig) -> Result<Vec<u8>> {
    let bad = |reason: &str| ContainerError::Malformed {
        offset: 0,
        reason: format!("stsd: {reason}"),
    };
    // stsd: size, 'stsd', version and flags, entry_count (ISO/IEC
    // 14496-12 8.5.2); then the first entry: size, format, 6 reserved
    // bytes, data_reference_index, and the 70 bytes of the rest of a
    // VisualSampleEntry (12.1.3) before its child boxes.
    const ENTRY_START: usize = 16;
    const CHILDREN: usize = ENTRY_START + 8 + 8 + 70;
    let entry_len = stsd
        .get(ENTRY_START..ENTRY_START + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .ok_or_else(|| bad("no sample entry"))?;
    let entry_end = ENTRY_START + entry_len;
    if entry_end > stsd.len() || entry_len < CHILDREN - ENTRY_START {
        return Err(bad("sample entry outside the box"));
    }
    let mut pos = CHILDREN;
    let new_body = config.to_bytes()?;
    while pos + 8 <= entry_end {
        let len =
            u32::from_be_bytes([stsd[pos], stsd[pos + 1], stsd[pos + 2], stsd[pos + 3]]) as usize;
        if len < 8 || pos + len > entry_end {
            return Err(bad("child box outside the sample entry"));
        }
        if &stsd[pos + 4..pos + 8] == b"avcC" {
            let delta = new_body.len() as i64 - (len as i64 - 8);
            let mut out = Vec::with_capacity(stsd.len() + new_body.len());
            out.extend_from_slice(&stsd[..pos]);
            let new_len = u32::try_from(new_body.len() + 8)
                .map_err(|_| ContainerError::TooLarge("avcC".into()))?;
            out.extend_from_slice(&new_len.to_be_bytes());
            out.extend_from_slice(b"avcC");
            out.extend_from_slice(&new_body);
            out.extend_from_slice(&stsd[pos + len..]);
            // Grow the sizes of the stsd box and of the entry.
            for at in [0, ENTRY_START] {
                let old = u32::from_be_bytes([out[at], out[at + 1], out[at + 2], out[at + 3]]);
                let new = u32::try_from(i64::from(old) + delta)
                    .map_err(|_| ContainerError::TooLarge("stsd".into()))?;
                out[at..at + 4].copy_from_slice(&new.to_be_bytes());
            }
            return Ok(out);
        }
        pos += len;
    }
    Err(bad("no avcC box in the sample entry"))
}

/// The RBSP of a NAL unit payload: emulation prevention bytes (the 03 in
/// 00 00 03) removed (7.4.1).
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut zeros = 0;
    for &b in data {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

/// Reads bits, most significant first.
struct BitReader<'a> {
    data: &'a [u8],
    bit: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit: 0 }
    }

    fn bit(&mut self) -> Option<u32> {
        let byte = self.data.get(self.bit / 8)?;
        let b = (byte >> (7 - self.bit % 8)) & 1;
        self.bit += 1;
        Some(u32::from(b))
    }

    /// An unsigned Exp-Golomb code, ue(v) (9.1).
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let mut v: u64 = 1;
        for _ in 0..zeros {
            v = (v << 1) | u64::from(self.bit()?);
        }
        u32::try_from(v - 1).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A High-profile SPS with id 0 (as x264 writes it, shortened: only
    /// the fields up to the id matter here) and its PPS.
    const SPS0: &[u8] = &[0x67, 0x64, 0x00, 0x0a, 0xac, 0xd9];
    const PPS0: &[u8] = &[0x68, 0xeb, 0xe3, 0xcb];

    fn config() -> AvcConfig {
        AvcConfig {
            profile: 0x64,
            compatibility: 0,
            level: 0x0a,
            length_size: 4,
            sps: vec![SPS0.to_vec()],
            pps: vec![PPS0.to_vec()],
            rest: vec![0xfd, 0xf8, 0xf8, 0x00],
        }
    }

    #[test]
    fn configs_round_trip() {
        let c = config();
        let bytes = c.to_bytes().expect("bytes");
        assert_eq!(bytes[..6], [1, 0x64, 0, 0x0a, 0xff, 0xe1]);
        assert_eq!(AvcConfig::parse(&bytes).expect("parse"), c);
    }

    #[test]
    fn ids_are_read() {
        assert_eq!(sps_id(SPS0), Some(0));
        assert_eq!(pps_id(PPS0), Some(0));
        // ue(v) 3 is 00100: sps id 3 after the three fixed bytes.
        assert_eq!(sps_id(&[0x67, 0x64, 0x00, 0x0a, 0b0010_0000]), Some(3));
        // pps id 1 (010), then sps id 1 (010).
        assert_eq!(pps_id(&[0x68, 0b0100_1000]), Some(1));
        assert_eq!(sps_id(PPS0), None);
        assert_eq!(sps_id(&[0x67]), None);
        assert_eq!(config().used_ids(), (vec![0], vec![0]));
    }

    #[test]
    fn emulation_prevention_is_removed() {
        assert_eq!(unescape(&[0, 0, 3, 1, 0, 0, 3]), [0, 0, 1, 0, 0]);
    }

    #[test]
    fn annex_b_is_split() {
        let stream = [
            0, 0, 0, 1, 0x67, 1, 2, 0, 0, 1, 0x68, 3, 0, 0, 0, 1, 0x65, 4, 0,
        ];
        let units = annex_b_units(&stream);
        assert_eq!(units, [&[0x67, 1, 2][..], &[0x68, 3], &[0x65, 4]]);
        let sample = length_prefixed(&units[2..], 4).expect("fits");
        assert_eq!(sample, [0, 0, 0, 2, 0x65, 4]);
        assert!(length_prefixed(&[&[0; 300]], 1).is_err());
    }

    #[test]
    fn added_sets_extend_the_config() {
        let mut c = config();
        let sps1 = vec![0x67, 0x4d, 0x40, 0x1f, 0b0100_0000];
        c.add(&[sps1.clone(), SPS0.to_vec()], &[PPS0.to_vec()]);
        assert_eq!(c.sps, [SPS0.to_vec(), sps1]);
        assert_eq!(c.pps.len(), 1);
        assert_eq!((c.profile, c.level), (0x64, 0x1f));
    }

    #[test]
    fn avcc_is_replaced_inside_stsd() {
        let body = config().to_bytes().expect("bytes");
        let mut entry = Vec::new();
        entry.extend_from_slice(&[0; 4]);
        entry.extend_from_slice(b"avc1");
        entry.extend_from_slice(&[0; 78]);
        entry.extend_from_slice(&((body.len() + 8) as u32).to_be_bytes());
        entry.extend_from_slice(b"avcC");
        entry.extend_from_slice(&body);
        entry.extend_from_slice(&[0, 0, 0, 16]);
        entry.extend_from_slice(b"pasp");
        entry.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1]);
        let n = entry.len() as u32;
        entry[..4].copy_from_slice(&n.to_be_bytes());
        let mut stsd = Vec::new();
        stsd.extend_from_slice(&((16 + entry.len()) as u32).to_be_bytes());
        stsd.extend_from_slice(b"stsd");
        stsd.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        stsd.extend_from_slice(&entry);

        let mut c = config();
        c.add(
            &[vec![0x67, 0x64, 0x00, 0x0a, 0b0100_0000]],
            &[vec![0x68, 0b0100_1000]],
        );
        let out = replace_avcc(&stsd, &c).expect("replaced");
        let grown = c.to_bytes().expect("bytes").len() - body.len();
        assert_eq!(out.len(), stsd.len() + grown);
        assert_eq!(
            u32::from_be_bytes([out[0], out[1], out[2], out[3]]) as usize,
            out.len()
        );
        assert_eq!(
            u32::from_be_bytes([out[16], out[17], out[18], out[19]]) as usize,
            out.len() - 16
        );
        // The pasp box after it is intact.
        assert_eq!(&out[out.len() - 12..out.len() - 8], b"pasp");
        let at = 16 + 8 + 78 + 8;
        let parsed = AvcConfig::parse(&out[at..at + c.to_bytes().expect("b").len()]).expect("p");
        assert_eq!(parsed, c);
    }
}
