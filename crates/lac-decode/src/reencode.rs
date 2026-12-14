//! Re-encoding the few pictures around a join of a smart cut
//! (`lac_core::plan_smart_video_cut`): decoded with libavcodec as for the
//! preview, encoded anew with libx264.
//!
//! This is the one place where the project encodes anything, and only
//! video: up to one group of pictures per cut point, when the user asks
//! for exact joins in videos. Sound is never re-encoded (AGENTS.md).
//!
//! The new pictures go into the same track as the copied ones, so their
//! decoder configuration must be compatible with the source's: same codec
//! (H.264), size, pixel format and colour description, NAL units with
//! length prefixes of the same size, and parameter sets whose ids the
//! source does not use (the `avcC` box then lists both, see
//! [`lac_container::avc`]). The encoder makes no B-frames, so its frames
//! are stored in display order, each shown as long as the source picture
//! it replaces.

use std::io::SeekFrom;

use ffmpeg_next as ff;
use lac_container::avc::{self, AvcConfig};
use lac_container::{Container, ReadSeek};
use lac_core::{EncodedFrame, EncodedSpan, MediaTime, ReencodeSpan, VideoCodec, VideoIndex};

use crate::DecodeError;
use crate::ffi;

/// The H.264 encoder FFmpeg must offer. Its `sps-id` option is what lets
/// new parameter sets live next to the source's.
pub(crate) const ENCODER_NAME: &str = "libx264";

/// Constant rate factor of the re-encoded pictures: visually lossless for
/// x264 (18 is the usual "transparent" value; lower keeps more detail at
/// more bits, which hardly matters for a second per join).
pub(crate) const CRF: &str = "15";

/// Re-encodes the pictures of [`ReencodeSpan`]s of one source.
pub struct Reencoder {
    index: VideoIndex,
    codec_config: Vec<u8>,
    /// Length prefix size of the source's NAL units.
    length_size: u8,
    /// Ids the source's parameter sets do not use, lowest first.
    free_ids: Vec<u32>,
    /// The parameter sets of the spans encoded so far, by id: a later span
    /// whose encoder writes different ones must use another id.
    used: Vec<(u32, Vec<Vec<u8>>)>,
}

impl Reencoder {
    /// A re-encoder for the video track of `source`. Fails unless it is
    /// H.264 with an `avcC` configuration and FFmpeg has libx264.
    pub fn new(source: &dyn Container) -> Result<Self, DecodeError> {
        let unsupported = |why: &str| DecodeError::Reencode(why.to_owned());
        let index = source
            .video()
            .ok_or_else(|| unsupported("the file has no video"))?
            .clone();
        if index.info().codec != VideoCodec::H264 {
            return Err(unsupported(&format!(
                "only H.264 video can be re-encoded at joins, not {}",
                index.info().codec.name()
            )));
        }
        let codec_config = source.video_codec_config().to_vec();
        let config = AvcConfig::parse(&codec_config)
            .map_err(|e| unsupported(&format!("unreadable H.264 configuration: {e}")))?;
        ff::init().map_err(|e| DecodeError::Encoder(e.into()))?;
        if ff::encoder::find_by_name(ENCODER_NAME).is_none() {
            return Err(DecodeError::Encoder(ffi::FfmpegError::NoEncoder(
                ENCODER_NAME,
            )));
        }
        let (sps_ids, pps_ids) = config.used_ids();
        // x264 gives its PPS the id of its SPS; both must be new. SPS ids go
        // up to 31 (ITU-T H.264 7.4.2.1.1).
        let free_ids = (0..32)
            .filter(|i| !sps_ids.contains(i) && !pps_ids.contains(i))
            .collect();
        Ok(Self {
            index,
            codec_config,
            length_size: config.length_size,
            free_ids,
            used: Vec::new(),
        })
    }

    /// Decodes the pictures of `span` from the source `r` and encodes them
    /// as a new group of pictures starting with an IDR frame.
    pub fn encode(
        &mut self,
        r: &mut dyn ReadSeek,
        span: &ReencodeSpan,
    ) -> Result<EncodedSpan, DecodeError> {
        // Try the ids in use first (the encoder usually writes the same
        // parameter sets for every span), then fresh ones.
        let mut candidates: Vec<u32> = self.used.iter().map(|(id, _)| *id).collect();
        candidates.extend(
            self.free_ids
                .iter()
                .copied()
                .filter(|id| !self.used.iter().any(|(u, _)| u == id)),
        );
        for id in candidates {
            let out = self.encode_with_id(r, span, id)?;
            match self.used.iter().find(|(u, _)| *u == id) {
                Some((_, sets)) if *sets != out.parameter_sets => continue,
                Some(_) => {}
                None => self.used.push((id, out.parameter_sets.clone())),
            }
            return Ok(out);
        }
        Err(DecodeError::Reencode(
            "no parameter set id left for the re-encoded pictures".into(),
        ))
    }

    /// [`Reencoder::encode`] with parameter sets of id `id`.
    fn encode_with_id(
        &self,
        r: &mut dyn ReadSeek,
        span: &ReencodeSpan,
        id: u32,
    ) -> Result<EncodedSpan, DecodeError> {
        let index = &self.index;
        let info = index.info();
        if span.decode.end > index.frames().len() || span.shown.is_empty() {
            return Err(DecodeError::Reencode(format!(
                "span {:?} outside the video",
                span.decode
            )));
        }
        // The source pictures to replace, in display order.
        let wanted: Vec<MediaTime> = index
            .display_order()
            .iter()
            .map(|&k| index.presentation_time(k))
            .filter(|t| span.shown.contains(t))
            .collect();
        let mut decoder =
            ffi::VideoDecoder::new(&info, &self.codec_config, false).map_err(|source| {
                DecodeError::VideoSetup {
                    codec: info.codec.name(),
                    source,
                }
            })?;
        let mut encoder: Option<ffi::H264Encoder> = None;
        let mut packets: Vec<(Vec<u8>, bool)> = Vec::new();
        let mut fed = 0usize;
        let mut feed = |frame: ff::frame::Video,
                        encoder: &mut Option<ffi::H264Encoder>,
                        packets: &mut Vec<(Vec<u8>, bool)>|
         -> Result<(), DecodeError> {
            let t = frame.timestamp().unwrap_or(MediaTime::MIN);
            if !span.shown.contains(&t) {
                return Ok(());
            }
            if wanted.get(fed) != Some(&t) {
                return Err(DecodeError::Reencode(format!(
                    "the decoder skipped the picture at {}",
                    wanted.get(fed).copied().unwrap_or(t)
                )));
            }
            fed += 1;
            let enc = match encoder {
                Some(e) => e,
                None => encoder.insert(
                    ffi::H264Encoder::new(&frame, info.timescale, typical_duration(index), id)
                        .map_err(DecodeError::Encoder)?,
                ),
            };
            enc.send(frame, t).map_err(DecodeError::Encoder)?;
            packets.extend(enc.receive());
            Ok(())
        };
        for i in span.decode.clone() {
            let f = &index.frames()[i];
            let mut data = vec![0; f.byte_len as usize];
            r.seek(SeekFrom::Start(f.byte_offset))
                .and_then(|_| r.read_exact(&mut data))
                .map_err(|e| DecodeError::Container(e.into()))?;
            // A frame that does not decode shows up as a skipped picture.
            let _ = decoder.decode(&data, index.decode_time(i), index.presentation_time(i));
            while let Some(frame) = decoder.next_raw() {
                feed(frame, &mut encoder, &mut packets)?;
            }
        }
        decoder.flush();
        while let Some(frame) = decoder.next_raw() {
            feed(frame, &mut encoder, &mut packets)?;
        }
        let Some(mut enc) = encoder else {
            return Err(DecodeError::NoPicture);
        };
        if fed != wanted.len() {
            return Err(DecodeError::Reencode(format!(
                "{fed} of {} pictures decoded",
                wanted.len()
            )));
        }
        enc.finish().map_err(DecodeError::Encoder)?;
        packets.extend(enc.receive());
        split_packets(&packets, self.length_size, id)
    }
}

/// The most common frame duration of the track (its nominal frame rate),
/// for the encoder's rate control.
fn typical_duration(index: &VideoIndex) -> u32 {
    let mut durations: Vec<u32> = index.frames().iter().map(|f| f.duration).collect();
    durations.sort_unstable();
    let mut best = (0, 1);
    let mut run = (0, 0usize);
    for d in durations {
        run = if run.0 == d { (d, run.1 + 1) } else { (d, 1) };
        if run.1 > best.1 || best.0 == 0 {
            best = run;
        }
    }
    best.0.max(1)
}

/// Turns the encoder's Annex B packets into MP4 samples (length-prefixed
/// NAL units) and collects their parameter sets, which must carry `id`.
fn split_packets(
    packets: &[(Vec<u8>, bool)],
    length_size: u8,
    id: u32,
) -> Result<EncodedSpan, DecodeError> {
    let mut out = EncodedSpan::default();
    for (data, key) in packets {
        let units = avc::annex_b_units(data);
        if units.is_empty() {
            return Err(DecodeError::Reencode(
                "the encoder wrote no Annex B stream".into(),
            ));
        }
        let mut kept = Vec::new();
        for u in units {
            match avc::nal_type(u) {
                avc::NAL_SPS | avc::NAL_PPS => {
                    let got = avc::sps_id(u).or_else(|| avc::pps_id(u));
                    if got != Some(id) {
                        return Err(DecodeError::Reencode(format!(
                            "the encoder wrote parameter set id {got:?} instead of {id}"
                        )));
                    }
                    if !out.parameter_sets.iter().any(|p| p == u) {
                        out.parameter_sets.push(u.to_vec());
                    }
                }
                avc::NAL_AUD => {}
                _ => kept.push(u),
            }
        }
        let data = avc::length_prefixed(&kept, length_size)
            .map_err(|e| DecodeError::Reencode(e.to_string()))?;
        out.frames.push(EncodedFrame { data, sync: *key });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_become_samples_and_parameter_sets() {
        let sps = [0x67, 0x64, 0x00, 0x0a, 0b0010_0000]; // id 3
        let pps = [0x68, 0b0010_0100]; // id 3, sps 3... (ue 3 = 00100)
        let mut first = vec![0, 0, 0, 1];
        first.extend(sps);
        first.extend([0, 0, 0, 1]);
        first.extend(pps);
        first.extend([0, 0, 1, 0x65, 0xaa]);
        let second = vec![0, 0, 0, 1, 0x09, 0xf0, 0, 0, 1, 0x41, 0xbb];
        let out = split_packets(&[(first, true), (second, false)], 4, 3).expect("split");
        assert_eq!(out.parameter_sets, [sps.to_vec(), pps.to_vec()]);
        assert_eq!(
            out.frames,
            [
                EncodedFrame {
                    data: vec![0, 0, 0, 2, 0x65, 0xaa],
                    sync: true
                },
                EncodedFrame {
                    data: vec![0, 0, 0, 2, 0x41, 0xbb],
                    sync: false
                },
            ]
        );
        assert!(split_packets(&[(vec![0, 0, 1, 0x67, 0x64, 0, 0x0a, 0x80], true)], 4, 3).is_err());
    }
}
