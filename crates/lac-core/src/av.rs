//! Planning cuts of files with audio and video, keeping them in sync.
//!
//! The editor's timeline is the audio track's: kept ranges are audio
//! sample positions. A video track can only be cut frame-exactly at the
//! file's start and end, and only where the container has an edit list
//! (MP4); at a join inside the file, and at the start of a file without
//! edit list (Matroska), a part starts at a keyframe (see
//! [`crate::plan_video_cuts`]).
//! The audio must then follow the video, or picture and sound drift apart
//! by up to a GOP per join.
//!
//! [`plan_av_cuts`] therefore plans the video first and derives the audio
//! ranges from it. Audio packets (1024 samples for AAC, 21.3 ms at 48 kHz)
//! do not line up with video frames, so at a join the audio cut lands on
//! the nearest packet boundary. Each audio cut is chosen relative to where
//! the output *already* is, not where it should ideally be, so the errors
//! never add up: both the offset of sound against picture inside every
//! part and the difference of the audio and video lengths at every join
//! stay within half an audio packet (property-tested below). People
//! notice offsets from about 45 ms on.

use std::ops::Range;

use crate::{
    CutCapabilities, CutPlan, MediaTime, PacketIndex, PlanError, Rounding, SamplePos,
    SmartVideoPlan, VideoCutPlan, VideoIndex, plan_cut, plan_cuts, plan_smart_video_cuts,
    plan_video_cuts, rescale,
};

/// Plans the joined output of `ranges` (audio sample positions, sorted and
/// not overlapping) for a file with an audio track `audio` (cut with
/// `caps`) and a video track `video`.
///
/// `video_offset` is the video media time shown at audio sample 0 (the
/// source's edit lists): video time = sample · timescale / rate +
/// `video_offset`.
///
/// `trim_file_ends` says whether the output container can hide copied
/// frames at the file's start and end (an MP4 edit list). Without, the
/// first part starts at its keyframe and the last ends after the last
/// copied frame, and the sound follows the picture there too, so both
/// tracks start and end together.
///
/// Returns one plan per kept part, each with its [`CutPlan::video`].
/// Parts whose video would overlap after moving a join to a keyframe (a
/// deleted gap shorter than the distance to the keyframe before it) are
/// merged, so there may be fewer plans than ranges. The parts' `actual`
/// ranges are what the listener gets; they follow the video's keyframes at
/// joins.
pub fn plan_av_cuts(
    audio: &PacketIndex,
    caps: CutCapabilities,
    video: &VideoIndex,
    video_offset: MediaTime,
    ranges: &[Range<SamplePos>],
    trim_file_ends: bool,
) -> Result<Vec<CutPlan>, PlanError> {
    let planned = plan_av_with(
        audio,
        caps,
        video,
        video_offset,
        ranges,
        |r| plan_video_cuts(video, r, trim_file_ends),
        |v: &VideoCutPlan| (!v.frames.is_empty()).then(|| v.actual.clone()),
        trim_file_ends,
    )?;
    Ok(planned
        .into_iter()
        .map(|(mut p, v)| {
            p.video = v;
            p
        })
        .collect())
}

/// One kept part of a smart cut of a file with audio and video
/// ([`plan_av_smart_cuts`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartCutPlan {
    /// The audio of the part, cut as in [`plan_av_cuts`] (its `video` is
    /// `None`).
    pub audio: CutPlan,
    /// The video of the part: copied GOPs plus re-encoded pictures where
    /// the part starts or ends between keyframes.
    pub video: SmartVideoPlan,
}

/// Like [`plan_av_cuts`], but plans the video as a smart cut
/// ([`crate::plan_smart_video_cut`]): instead of moving each join to a keyframe,
/// the pictures between a join and the nearest keyframe are re-encoded, so
/// the picture is cut where asked (to the frame) and the sound follows it
/// as closely as its packets allow, still copied verbatim.
///
/// Parts whose frames would overlap (a deleted gap shorter than a frame)
/// are merged, so there may be fewer plans than ranges.
pub fn plan_av_smart_cuts(
    audio: &PacketIndex,
    caps: CutCapabilities,
    video: &VideoIndex,
    video_offset: MediaTime,
    ranges: &[Range<SamplePos>],
    trim_file_ends: bool,
) -> Result<Vec<SmartCutPlan>, PlanError> {
    let planned = plan_av_with(
        audio,
        caps,
        video,
        video_offset,
        ranges,
        |r| plan_smart_video_cuts(video, r, trim_file_ends),
        |v: &SmartVideoPlan| (!v.segments.is_empty()).then(|| v.actual.clone()),
        trim_file_ends,
    )?;
    Ok(planned
        .into_iter()
        .map(|(audio, v)| SmartCutPlan {
            audio,
            video: v.unwrap_or(SmartVideoPlan {
                segments: Vec::new(),
                actual: 0..0,
            }),
        })
        .collect())
}

/// The planning shared by [`plan_av_cuts`] and [`plan_av_smart_cuts`]:
/// `plan_video` plans the video parts of the given ranges (video ticks),
/// `shown` gives the span a planned part shows, `None` for a part without
/// frames. Returns the audio plans (without video) and, unless the file
/// is planned as audio only, the video part of each.
#[allow(clippy::too_many_arguments)]
fn plan_av_with<V>(
    audio: &PacketIndex,
    caps: CutCapabilities,
    video: &VideoIndex,
    video_offset: MediaTime,
    ranges: &[Range<SamplePos>],
    plan_video: impl Fn(&[Range<MediaTime>]) -> Result<Vec<V>, crate::VideoPlanError>,
    shown_by: impl Fn(&V) -> Option<Range<MediaTime>>,
    trim_file_ends: bool,
) -> Result<Vec<(CutPlan, Option<V>)>, PlanError> {
    let rate = audio.info().sample_rate;
    let scale = video.info().timescale;
    let total = audio.total_samples();
    for r in ranges {
        if r.start > r.end || r.end > total {
            return Err(PlanError::OutOfRange {
                start: r.start,
                end: r.end,
                len: total,
            });
        }
    }
    let mut ranges: Vec<Range<SamplePos>> =
        ranges.iter().filter(|r| !r.is_empty()).cloned().collect();
    if ranges.is_empty() || rate == 0 {
        return Ok(plan_cuts(audio, caps, &ranges)?
            .into_iter()
            .map(|p| (p, None))
            .collect());
    }
    let shown = video.display_range();
    let to_video = |s: SamplePos, r: Rounding| {
        let t = rescale(
            MediaTime::try_from(s).unwrap_or(MediaTime::MAX),
            rate,
            scale,
            r,
        )
        .saturating_add(video_offset);
        t.clamp(shown.start, shown.end)
    };
    let to_audio = |t: MediaTime| {
        let s = rescale(
            t.saturating_sub(video_offset),
            scale,
            rate,
            Rounding::Nearest,
        );
        SamplePos::try_from(s.max(0)).unwrap_or(0).min(total)
    };

    // Plan the video; merge parts that a join would make overlap, until
    // none do.
    let vplans = loop {
        let vranges: Vec<Range<MediaTime>> = ranges
            .iter()
            .map(|r| to_video(r.start, Rounding::Down)..to_video(r.end, Rounding::Up))
            .collect();
        let vplans = plan_video(&vranges)?;
        let overlap =
            (1..vplans.len()).find(
                |&i| match (shown_by(&vplans[i]), shown_by(&vplans[i - 1])) {
                    (Some(a), Some(b)) => a.start < b.end,
                    _ => false,
                },
            );
        match overlap {
            Some(i) => {
                ranges[i - 1].end = ranges[i].end;
                ranges.remove(i);
            }
            None => break vplans,
        }
    };
    if !trim_file_ends {
        // The sound starts with the first copied picture and ends with
        // the last; never later or earlier than asked where the picture
        // does not reach that far (sound before the first picture).
        let last = ranges.len() - 1;
        if let Some(v) = vplans.first().and_then(&shown_by) {
            ranges[0].start = ranges[0].start.min(to_audio(v.start));
        }
        if let Some(v) = vplans.last().and_then(&shown_by) {
            ranges[last].end = ranges[last].end.max(to_audio(v.end));
        }
    }

    // Inner audio cuts: exact where the format can cut there exactly,
    // else on the nearest packet boundary.
    let exact_inside = caps.lossless_reencode
        || (caps.can_trim_start && caps.can_trim_end && !caps.trims_at_file_ends_only);
    let snap = |s: SamplePos| -> SamplePos {
        if exact_inside {
            return s;
        }
        match audio.packet_containing(s) {
            Some(p) => {
                let pr = audio.packets()[p].sample_range();
                if s - pr.start <= pr.end - s {
                    pr.start
                } else {
                    pr.end
                }
            }
            None => total,
        }
    };

    // Output positions so far, in audio samples: of the audio (exact) and
    // of the video (its accumulated length, converted once, so rounding
    // does not add up either).
    let last = ranges.len() - 1;
    let mut audio_ranges = Vec::with_capacity(ranges.len());
    let mut audio_out: SamplePos = 0;
    // Output time of the video (ticks, from the output's start), which
    // begins with the first part that has pictures.
    let mut video_ticks: MediaTime = 0;
    let mut video_started = false;
    for (i, (r, v)) in ranges.iter().zip(&vplans).enumerate() {
        // The span this part's picture shows, `None` without frames.
        let v = shown_by(v);
        // Where the sound of the first part with pictures starts: as asked
        // in the file's first part, else on a packet boundary like every
        // inner cut. The picture's lead is measured from there, not from
        // the asked-for start, which the packet boundary may be up to half
        // a packet away from (issue #194).
        let mut first_video_start = None;
        if let (false, Some(v)) = (video_started, &v) {
            video_started = true;
            let start = if i == 0 { r.start } else { snap(r.start) };
            first_video_start = Some(start);
            // The video begins with the audio output so far plus, when
            // the kept range starts before the source's first picture,
            // the time until that picture (the muxer's empty edit).
            // Without edit list the picture may also begin earlier than
            // the sound: when the keyframe lies before the source's
            // first sample, the muxer delays the sound instead.
            let at = rescale(
                MediaTime::try_from(start).unwrap_or(MediaTime::MAX),
                rate,
                scale,
                Rounding::Down,
            )
            .saturating_add(video_offset);
            let so_far = rescale(
                MediaTime::try_from(audio_out).unwrap_or(MediaTime::MAX),
                rate,
                scale,
                Rounding::Nearest,
            );
            let lead = v.start - at;
            video_ticks = so_far.saturating_add(if trim_file_ends { lead.max(0) } else { lead });
        }
        // Output positions of the video in audio samples, signed: the
        // video may begin before the sound (see above).
        let out = |t: MediaTime| rescale(t, scale, rate, Rounding::Nearest);
        let video_out_before = out(video_ticks);
        let video_len = v.as_ref().map_or(0, |v| v.end - v.start);
        video_ticks = video_ticks.saturating_add(video_len);
        let video_out_after = out(video_ticks);
        let total_t = MediaTime::try_from(total).unwrap_or(MediaTime::MAX);
        let audio_out_t = MediaTime::try_from(audio_out).unwrap_or(MediaTime::MAX);
        let clamp = |s: MediaTime| SamplePos::try_from(s.clamp(0, total_t)).unwrap_or(0);
        let start = if let Some(start) = first_video_start {
            start
        } else if let (false, Some(v)) = (i == 0, &v) {
            // Sound in sync with the picture where this part's picture
            // starts: source position of the picture plus how far the
            // audio output is ahead of the video output.
            let pic = MediaTime::try_from(to_audio(v.start)).unwrap_or(0);
            snap(clamp(pic + audio_out_t - video_out_before))
        } else {
            r.start
        };
        let end = if i == last || v.is_none() {
            r.end
        } else {
            // Both outputs end this part at (nearly) the same position.
            let start_t = MediaTime::try_from(start).unwrap_or(MediaTime::MAX);
            snap(clamp(start_t + video_out_after - audio_out_t))
        };
        // A part whose picture is shorter than half a packet may keep no
        // sound at all; the next part makes up for it.
        let end = end.max(start);
        // Count what the listener will actually get: a range that is not
        // on packet boundaries is widened where the format cannot trim
        // there (a part without pictures keeps its asked-for range, and
        // with `trims_at_file_ends_only` only the file's ends are
        // trimmed). Counting `end - start` instead let the sync error of
        // every later part grow by up to a packet (issue #194). Same
        // capabilities per part as `plan_cuts` below.
        let mut c = caps;
        if caps.trims_at_file_ends_only {
            c.can_trim_start &= i == 0;
            c.can_trim_end &= i == last;
        }
        let planned = plan_cut(audio, c, start..end)?;
        audio_out += planned.actual.end - planned.actual.start;
        audio_ranges.push(start..end);
    }

    let plans = plan_cuts(audio, caps, &audio_ranges)?;
    Ok(plans
        .into_iter()
        .zip(vplans)
        .map(|(p, v)| (p, Some(v)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AudioStreamInfo, PacketFlags, PacketInfo, VideoCodec, VideoFrame, VideoStreamInfo,
    };
    use proptest::prelude::*;

    /// AAC-like audio: `n` packets of 1024 samples at 48 kHz.
    fn aac(n: usize) -> PacketIndex {
        let packets = (0..n)
            .map(|i| PacketInfo {
                byte_offset: i as u64 * 10,
                byte_len: 10,
                first_sample: i as u64 * 1024,
                n_samples: 1024,
                hidden_before: 0,
                hidden_after: 0,
                flags: PacketFlags::default(),
            })
            .collect();
        PacketIndex::new(
            AudioStreamInfo {
                sample_rate: 48_000,
                channels: 2,
            },
            packets,
        )
        .expect("contiguous")
    }

    const AAC_CAPS: CutCapabilities = CutCapabilities {
        preroll_packets: 0,
        can_trim_start: true,
        can_trim_end: true,
        lossless_reencode: false,
        trims_at_file_ends_only: true,
    };

    /// Video of `n` frames of `d` ticks (timescale 90 kHz), a keyframe
    /// every `gop` frames, no B-frames.
    fn video(n: usize, d: u32, gop: usize) -> VideoIndex {
        let frames = (0..n)
            .map(|i| VideoFrame {
                byte_offset: i as u64 * 100,
                byte_len: 100,
                duration: d,
                composition_offset: 0,
                sync: i % gop == 0,
            })
            .collect();
        VideoIndex::new(
            VideoStreamInfo {
                codec: VideoCodec::H264,
                width: 64,
                height: 64,
                timescale: 90_000,
                rotation: 0,
            },
            frames,
        )
        .expect("valid")
    }

    #[test]
    fn file_ends_are_exact_and_joins_follow_keyframes() {
        // 10 s of audio, 10 s of 30 fps video with a keyframe every second.
        let a = aac(470);
        let v = video(300, 3000, 30);
        // Keep 1.5..3.5 s and 6.5..8.25 s.
        let plans = plan_av_cuts(
            &a,
            AAC_CAPS,
            &v,
            0,
            &[72_000..168_000, 312_000..396_000],
            true,
        )
        .expect("plan");
        assert_eq!(plans.len(), 2);
        let v0 = plans[0].video.as_ref().expect("video");
        let v1 = plans[1].video.as_ref().expect("video");
        // File ends: exact for both tracks.
        assert_eq!(plans[0].actual.start, 72_000);
        assert_eq!(v0.actual.start, 135_000);
        assert_eq!(plans[1].actual.end, 396_000);
        assert_eq!(v1.actual.end, 742_500);
        // The part after the join starts at the keyframe at 6 s.
        assert_eq!(v1.actual.start, 540_000);
        // The audio follows to within half a packet.
        assert!(plans[1].actual.start.abs_diff(288_000) <= 512);
    }

    #[test]
    fn without_edit_list_the_file_starts_at_a_keyframe() {
        let a = aac(470);
        let v = video(300, 3000, 30);
        // Keep 1.5..3.5 s and 6.5..8.25 s, as above.
        let plans = plan_av_cuts(
            &a,
            AAC_CAPS,
            &v,
            0,
            &[72_000..168_000, 312_000..396_000],
            false,
        )
        .expect("plan");
        let v0 = plans[0].video.as_ref().expect("video");
        let v1 = plans[1].video.as_ref().expect("video");
        // Picture and sound start at the keyframe at 1 s.
        assert_eq!(v0.actual.start, 90_000);
        assert_eq!(plans[0].actual.start, 48_000);
        // The end extends to the end of the frame shown at 8.25 s, the
        // sound with it.
        assert_eq!(v1.actual.end, 744_000);
        assert_eq!(plans[1].actual.end, 396_800);
        assert_eq!(v1.actual.start, 540_000);
    }

    #[test]
    fn a_short_gap_before_a_far_keyframe_merges_the_parts() {
        let a = aac(470);
        let v = video(300, 3000, 30);
        // Deleting 6.2..6.4 s: the part after it would start at the
        // keyframe at 6 s, before the part in front of it ends.
        let plans =
            plan_av_cuts(&a, AAC_CAPS, &v, 0, &[0..297_600, 307_200..480_000], true).expect("plan");
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].actual, 0..480_000);
    }

    #[test]
    fn errors_are_reported() {
        let a = aac(10);
        let v = video(30, 3000, 30);
        assert!(plan_av_cuts(&a, AAC_CAPS, &v, 0, &[0..20_000, 30_000..40_000], true).is_err());
        assert!(
            plan_av_cuts(&a, AAC_CAPS, &v, 0, &[], true)
                .expect("empty")
                .is_empty()
        );
    }

    proptest! {
        /// Picture and sound stay within half an audio packet of each
        /// other in every part, and the outputs within half a packet at
        /// every join, however many joins there are.
        #[test]
        fn sync_errors_do_not_add_up(
            cuts in proptest::collection::vec(0u64..470 * 1024, 2..12),
            gop in 1usize..40,
            frame in prop_oneof![Just(3000u32), Just(3003), Just(1500), Just(3600)],
            // Negative: the video starts up to 1.5 packets after the audio.
            offset in -3000i64..9000,
            trim_file_ends in any::<bool>(),
        ) {
            let a = aac(470);
            // Video covering the whole audio (after the offset): where
            // there is no picture, there is nothing to keep in sync.
            let ticks = (470 * 1024 * 90_000 / 48_000 + offset.max(0)) as u64;
            let n = ticks.div_ceil(u64::from(frame)) as usize;
            let v = video(n, frame, gop);
            let mut cuts = cuts;
            cuts.sort_unstable();
            cuts.dedup();
            let ranges: Vec<Range<SamplePos>> =
                cuts.as_chunks::<2>().0.iter().map(|&[a, b]| a..b).collect();
            let plans = plan_av_cuts(&a, AAC_CAPS, &v, offset, &ranges, trim_file_ends)
                .expect("plan");
            let to_samples = |t: MediaTime| t as f64 * 48_000.0 / 90_000.0;
            let mut audio_out = 0.0;
            let mut video_out = 0.0;
            let mut started = false;
            let half = 512.0 + 1.0;
            for (i, p) in plans.iter().enumerate() {
                let vp = p.video.as_ref().expect("video");
                if !started && !vp.frames.is_empty() {
                    // The video starts with the audio so far, or later when
                    // its first picture comes after the part's start.
                    started = true;
                    let picture = to_samples(vp.actual.start - offset);
                    let lead = picture - p.actual.start as f64;
                    video_out = audio_out + if trim_file_ends { lead.max(0.0) } else { lead };
                    if !trim_file_ends && i == 0 {
                        // Without edit list the sound starts with the
                        // first picture, or before it if it was asked to.
                        prop_assert!(p.actual.start as f64 <= picture.max(0.0) + 1.0,
                            "sound starts at {} after the picture at {}", p.actual.start, picture);
                    }
                } else if started && i > 0 {
                    // Sync where the part starts: source audio position
                    // minus source picture position equals the output
                    // offset of audio over video.
                    let off = p.actual.start as f64 - to_samples(vp.actual.start - offset)
                        - (audio_out - video_out);
                    prop_assert!(off.abs() <= half, "part {} offset {}", i, off);
                }
                audio_out += (p.actual.end - p.actual.start) as f64;
                video_out += to_samples(vp.actual.end - vp.actual.start);
                if started && i + 1 < plans.len() {
                    prop_assert!((audio_out - video_out).abs() <= half,
                        "join {}: audio {} video {}", i, audio_out, video_out);
                }
                // Parts never overlap and stay in order.
                if i > 0 {
                    prop_assert!(plans[i - 1].actual.end <= p.actual.start);
                    let prev = plans[i - 1].video.as_ref().expect("video");
                    prop_assert!(vp.frames.is_empty() || prev.actual.end <= vp.actual.start);
                }
            }
        }
    }
}
