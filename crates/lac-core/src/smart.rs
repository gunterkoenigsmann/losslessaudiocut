//! Planning *smart cuts* of video: joins that are frame-exact because the
//! few frames between a cut point and the nearest keyframe are re-encoded.
//!
//! A lossless video cut ([`crate::plan_video_cut`]) can only start a part
//! at a keyframe; at a join inside a file nothing can hide the frames
//! before the wanted start, so up to one group of pictures (GOP, about a
//! second on phones) of the deleted part stays in the output (issue #215).
//! A smart cut instead splits each kept part into
//!
//! 1. a **head** from the wanted start to the next clean keyframe, decoded
//!    and re-encoded as a new, self-contained group of pictures,
//! 2. a **copied** run of whole GOPs, verbatim as in a lossless cut, and
//! 3. a **tail** from the last place where the copied frames can stop
//!    exactly (a clean keyframe, or any frame without B-frames) to the
//!    wanted end, re-encoded like the head.
//!
//! So at most one GOP per cut point is re-encoded, never the sound: with
//! the picture where it was asked for, the audio is cut as for an audio
//! file and stays bit-exact (see [`crate::plan_av_smart_cuts`]). Where
//! the container can hide frames (an MP4 edit list at the file's start
//! and end) the ends are copied and trimmed instead, as in a lossless cut.

use std::ops::Range;

use crate::{MediaTime, VideoCutPlan, VideoIndex, VideoPlanError, plan_video_cut};

/// Pictures of the source to decode and encode anew.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReencodeSpan {
    /// The time span to re-encode (source presentation times), from the
    /// start of a frame to the end of a frame: every picture shown in it
    /// is encoded, each for as long as the source shows it.
    pub shown: Range<MediaTime>,
    /// The source frames (decode indexes) to feed the decoder to get those
    /// pictures: from the last clean start before them to the last of
    /// them in decode order.
    pub decode: Range<usize>,
}

/// One piece of a part of a smart cut, in output order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoSegment {
    /// Frames copied verbatim. Its `actual` equals its `copied` span
    /// except at the file's start and end, where the container hides the
    /// rest (as in [`plan_video_cut`]).
    Copy(VideoCutPlan),
    /// Pictures that are re-encoded.
    Reencode(ReencodeSpan),
}

impl VideoSegment {
    /// The span of the source the viewer gets from this segment.
    pub fn actual(&self) -> Range<MediaTime> {
        match self {
            VideoSegment::Copy(p) => p.actual.clone(),
            VideoSegment::Reencode(s) => s.shown.clone(),
        }
    }
}

/// The plan of one kept part of a video stream in a smart cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartVideoPlan {
    /// The pieces, in output order; each one's actual span starts where
    /// the previous one's ends. Empty for an empty range.
    pub segments: Vec<VideoSegment>,
    /// The span of the source the viewer gets: the requested range where
    /// the container can trim, else widened to the frames containing its
    /// ends (at most one frame on each side).
    pub actual: Range<MediaTime>,
}

impl SmartVideoPlan {
    /// The re-encoded spans of this part.
    pub fn reencoded(&self) -> impl Iterator<Item = &ReencodeSpan> {
        self.segments.iter().filter_map(|s| match s {
            VideoSegment::Reencode(r) => Some(r),
            VideoSegment::Copy(_) => None,
        })
    }
}

/// One re-encoded picture of a [`ReencodeSpan`], ready to be stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFrame {
    /// The frame as the container stores it (for H.264 in MP4: NAL units
    /// with length prefixes, without parameter sets).
    pub data: Vec<u8>,
    /// Decoding may start at this frame (the first one always is).
    pub sync: bool,
}

/// The result of re-encoding one [`ReencodeSpan`].
///
/// The encoder must not reorder pictures (no B-frames): `frames` hold one
/// frame per source picture shown in the span, in display order, which is
/// also their decode order. Each is shown as long as the source shows its
/// picture.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EncodedSpan {
    /// The encoded pictures.
    pub frames: Vec<EncodedFrame>,
    /// Decoder configuration the frames need besides the source's (for
    /// H.264: their sequence and picture parameter set NAL units, with ids
    /// the source does not use).
    pub parameter_sets: Vec<Vec<u8>>,
}

/// Plans the time span `range` of a video stream as a smart cut: copied
/// whole GOPs, with re-encoded pictures in front of the first and after the
/// last copied keyframe where the range does not start or end there.
///
/// `trim_start` and `trim_end` say whether the container can hide frames
/// in front of or after the range (an MP4 edit list, at the file's start
/// and end); those ends are copied from the keyframe before and trimmed,
/// so nothing is re-encoded there. Elsewhere the range is widened to frame
/// boundaries: the first and last frame it touches are shown whole.
pub fn plan_smart_video_cut(
    index: &VideoIndex,
    range: Range<MediaTime>,
    trim_start: bool,
    trim_end: bool,
) -> Result<SmartVideoPlan, VideoPlanError> {
    let all = index.display_range();
    if range.start > range.end || range.start < all.start || range.end > all.end {
        return Err(VideoPlanError::OutOfRange {
            start: range.start,
            end: range.end,
            first: all.start,
            last: all.end,
        });
    }
    if range.is_empty() {
        return Ok(SmartVideoPlan {
            segments: Vec::new(),
            actual: range,
        });
    }
    // The wanted span on frame boundaries where it cannot be trimmed. Both
    // lookups succeed: the range is non-empty and inside the stream.
    let start = if trim_start {
        range.start
    } else {
        index
            .frame_at(range.start)
            .map_or(all.start, |i| index.display_interval(i).start)
    };
    let end = if trim_end {
        range.end
    } else {
        index
            .frame_at(range.end - 1)
            .map_or(all.end, |i| index.display_interval(i).end)
    };

    // Whether copying exactly the pictures shown in `a..b` (from a clean
    // start at `a`) is possible: the copied frames then show nothing else.
    let exact = |a: MediaTime, b: MediaTime| {
        plan_video_cut(index, a..b, false, false).is_ok_and(|p| p.copied == (a..b))
    };

    // Where the copied run starts: at the wanted start when it can be
    // trimmed (copied from the keyframe before), else at the first clean
    // keyframe shown inside the span.
    let copy_start = if trim_start {
        Some(start)
    } else {
        index.clean_start_times().find(|&t| t >= start && t < end)
    };
    // Where it ends: at the wanted end when it can be trimmed or the
    // frames stop there exactly (any frame boundary without B-frames),
    // else at the last clean keyframe before it where they do.
    let copy_end = copy_start.and_then(|a| {
        if trim_end {
            return Some(end);
        }
        if a == start && trim_start {
            // Copied from the keyframe before `a` and trimmed there: the
            // run must end exactly at a frame boundary too.
            let p = plan_video_cut(index, a..end, true, false).ok()?;
            if p.copied.end == end {
                return Some(end);
            }
        } else if exact(a, end) {
            return Some(end);
        }
        let mut cleans: Vec<MediaTime> = index
            .clean_start_times()
            .filter(|&t| t > a && t < end)
            .collect();
        cleans.reverse();
        cleans.into_iter().find(|&b| {
            if trim_start && a == start {
                plan_video_cut(index, a..b, true, false).is_ok_and(|p| p.copied.end == b)
            } else {
                exact(a, b)
            }
        })
    });

    let mut segments = Vec::new();
    match (copy_start, copy_end) {
        (Some(a), Some(b)) if a < b => {
            if start < a {
                segments.push(VideoSegment::Reencode(reencode_span(index, start..a)));
            }
            if a < b {
                let mut p = plan_video_cut(index, a..b, trim_start, trim_end)?;
                if !trim_start {
                    p.actual.start = p.copied.start;
                }
                if !trim_end {
                    p.actual.end = p.copied.end;
                }
                segments.push(VideoSegment::Copy(p));
            }
            if b < end {
                segments.push(VideoSegment::Reencode(reencode_span(index, b..end)));
            }
        }
        _ => {
            // No whole GOP to copy (no clean keyframe inside, or none
            // where the copied frames could stop): everything is
            // re-encoded, at most two GOPs, also where it could be
            // trimmed (the frames before the keyframe are not worth
            // keeping for that).
            let s = index
                .frame_at(start)
                .map_or(all.start, |i| index.display_interval(i).start);
            let e = index
                .frame_at(end - 1)
                .map_or(all.end, |i| index.display_interval(i).end);
            segments.push(VideoSegment::Reencode(reencode_span(index, s..e)));
            return Ok(SmartVideoPlan {
                segments,
                actual: s..e,
            });
        }
    }
    Ok(SmartVideoPlan {
        segments,
        actual: start..end,
    })
}

/// The frames to decode for the pictures shown in `shown` (frame
/// boundaries inside the stream, non-empty).
fn reencode_span(index: &VideoIndex, shown: Range<MediaTime>) -> ReencodeSpan {
    let wanted = index
        .display_order()
        .iter()
        .copied()
        .filter(|&i| shown.contains(&index.presentation_time(i)));
    let (lo, hi) = wanted.fold((usize::MAX, 0), |(lo, hi), i| (lo.min(i), hi.max(i)));
    let lo = lo.min(hi);
    let from = (0..=lo)
        .rev()
        .find(|&i| index.is_clean_start(i))
        .unwrap_or(0);
    ReencodeSpan {
        shown,
        decode: from..hi + 1,
    }
}

/// Plans the ranges that are joined into one output file as smart cuts,
/// in order. With `trim_file_ends` (the container has an edit list), the
/// start of the first and the end of the last range are copied and
/// trimmed; every other end is re-encoded up to the nearest keyframe.
pub fn plan_smart_video_cuts(
    index: &VideoIndex,
    ranges: &[Range<MediaTime>],
    trim_file_ends: bool,
) -> Result<Vec<SmartVideoPlan>, VideoPlanError> {
    let last = ranges.len().saturating_sub(1);
    ranges
        .iter()
        .enumerate()
        .map(|(i, r)| {
            plan_smart_video_cut(
                index,
                r.clone(),
                trim_file_ends && i == 0,
                trim_file_ends && i == last,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{VideoCodec, VideoFrame, VideoStreamInfo};
    use proptest::prelude::*;

    /// 512 ticks per frame (30 fps at 15360 Hz), like the fixtures.
    const D: MediaTime = 512;

    fn info() -> VideoStreamInfo {
        VideoStreamInfo {
            codec: VideoCodec::H264,
            width: 64,
            height: 64,
            timescale: 15_360,
            rotation: 0,
        }
    }

    /// `n` frames without B-frames, an IDR frame every `gop`.
    fn ipp(n: usize, gop: usize) -> VideoIndex {
        let frames = (0..n)
            .map(|i| VideoFrame {
                byte_offset: i as u64 * 10,
                byte_len: 10,
                duration: D as u32,
                composition_offset: 0,
                sync: i % gop == 0,
            })
            .collect();
        VideoIndex::new(info(), frames).expect("valid")
    }

    /// `gops` closed GOPs of `I P B B P B B ...` (decode order), `len`
    /// frames each (1 + a multiple of 3): each P is shown after the two
    /// B-frames decoded after it.
    fn ibbp(gops: usize, len: usize) -> VideoIndex {
        let mut frames = Vec::new();
        for _ in 0..gops {
            // Display positions within the GOP, in decode order: I0 P3 B1
            // B2 P6 B4 B5 ... (B-frames get negative composition offsets).
            let mut order = vec![0usize];
            let mut p = 3;
            while p < len {
                order.extend([p, p - 2, p - 1]);
                p += 3;
            }
            for (k, &shown) in order.iter().enumerate() {
                frames.push(VideoFrame {
                    byte_offset: frames.len() as u64 * 10,
                    byte_len: 10,
                    duration: D as u32,
                    composition_offset: ((shown as i64 - k as i64) * D) as i32,
                    sync: k == 0,
                });
            }
        }
        VideoIndex::new(info(), frames).expect("valid")
    }

    /// The segments are contiguous, cover `actual`, copy only exact runs
    /// (apart from trimmed file ends) from clean starts, and re-encode at
    /// most a GOP at each end.
    fn check(
        index: &VideoIndex,
        plan: &SmartVideoPlan,
        range: &Range<MediaTime>,
        trims: (bool, bool),
        gop: MediaTime,
    ) {
        if range.is_empty() {
            assert!(plan.segments.is_empty());
            return;
        }
        let mut at = plan.actual.start;
        for s in &plan.segments {
            let a = s.actual();
            assert_eq!(a.start, at, "{plan:?}");
            assert!(a.start < a.end, "{plan:?}");
            at = a.end;
            match s {
                VideoSegment::Copy(p) => {
                    assert!(index.is_clean_start(p.frames.start) || p.frames.start == 0);
                    if !(trims.0 && a.start == plan.actual.start) {
                        assert_eq!(p.copied.start, a.start, "{plan:?}");
                    }
                    if !(trims.1 && a.end == plan.actual.end) {
                        assert_eq!(p.copied.end, a.end, "{plan:?}");
                    }
                }
                VideoSegment::Reencode(r) => {
                    // A head or tail: at most a GOP; a whole part without
                    // a place to stop copying: at most two.
                    let max = if plan.segments.len() == 1 {
                        2 * gop
                    } else {
                        gop
                    };
                    assert!(r.shown.end - r.shown.start <= max, "{plan:?}");
                    assert!(index.is_clean_start(r.decode.start));
                    // Every picture shown in the span is decoded.
                    for &i in index.display_order() {
                        if r.shown.contains(&index.presentation_time(i)) {
                            assert!(r.decode.contains(&i), "{plan:?}: frame {i}");
                        }
                    }
                }
            }
        }
        assert_eq!(at, plan.actual.end);
        // The actual span holds the range and is at most a frame wider on
        // each side.
        assert!(plan.actual.start <= range.start && range.end <= plan.actual.end);
        assert!(range.start - plan.actual.start < D);
        assert!(plan.actual.end - range.end < D);
    }

    #[test]
    fn joins_reencode_up_to_the_next_keyframe() {
        let v = ipp(60, 15);
        // Frames 20..40 (a keyframe at 30): frames 20..30 re-encoded, 30..40
        // copied (no B-frames, so the copy can stop anywhere).
        let p = plan_smart_video_cut(&v, 20 * D..40 * D, false, false).expect("plan");
        assert_eq!(p.actual, 20 * D..40 * D);
        assert_eq!(
            p.segments,
            [
                VideoSegment::Reencode(ReencodeSpan {
                    shown: 20 * D..30 * D,
                    decode: 15..30,
                }),
                VideoSegment::Copy(VideoCutPlan {
                    frames: 30..40,
                    copied: 30 * D..40 * D,
                    actual: 30 * D..40 * D,
                }),
            ]
        );
    }

    #[test]
    fn a_start_on_a_keyframe_needs_no_reencoding() {
        let v = ipp(60, 15);
        let p = plan_smart_video_cut(&v, 15 * D..50 * D, false, false).expect("plan");
        assert_eq!(p.segments.len(), 1);
        assert!(p.reencoded().next().is_none());
    }

    #[test]
    fn a_part_inside_one_gop_is_reencoded_whole() {
        let v = ipp(60, 15);
        let p = plan_smart_video_cut(&v, 17 * D + 3..20 * D, false, false).expect("plan");
        assert_eq!(p.actual, 17 * D..20 * D);
        assert_eq!(
            p.segments,
            [VideoSegment::Reencode(ReencodeSpan {
                shown: 17 * D..20 * D,
                decode: 15..20,
            })]
        );
    }

    #[test]
    fn file_ends_are_trimmed_not_reencoded() {
        let v = ipp(60, 15);
        let p = plan_smart_video_cut(&v, 20 * D + 7..40 * D + 5, true, true).expect("plan");
        assert_eq!(p.actual, 20 * D + 7..40 * D + 5);
        assert_eq!(p.segments.len(), 1);
        assert!(matches!(&p.segments[0], VideoSegment::Copy(c) if c.frames == (15..41)));
    }

    #[test]
    fn b_frames_end_the_copy_at_a_keyframe() {
        // GOPs of 16 frames: the copy stops at the keyframe 48, the B-frames
        // after it need the P-frame shown later.
        let v = ibbp(4, 16);
        let p = plan_smart_video_cut(&v, 20 * D..50 * D, false, false).expect("plan");
        check(&v, &p, &(20 * D..50 * D), (false, false), 16 * D);
        let actual: Vec<_> = p.segments.iter().map(VideoSegment::actual).collect();
        assert_eq!(actual, [20 * D..32 * D, 32 * D..48 * D, 48 * D..50 * D]);
        assert!(matches!(&p.segments[1], VideoSegment::Copy(_)));
        // Without a place to stop the copy, the part is re-encoded whole.
        let p = plan_smart_video_cut(&v, 20 * D..40 * D, false, false).expect("plan");
        check(&v, &p, &(20 * D..40 * D), (false, false), 16 * D);
        assert_eq!(p.segments.len(), 1);
        assert!(matches!(&p.segments[0], VideoSegment::Reencode(_)));
    }

    proptest! {
        #[test]
        fn smart_plans_are_exact_and_contiguous(
            b_frames in any::<bool>(),
            gops in 1usize..6,
            a in 0i64..10_000,
            b in 0i64..10_000,
            trims in any::<(bool, bool)>(),
        ) {
            let (v, gop) = if b_frames {
                (ibbp(gops, 13), 13)
            } else {
                (ipp(gops * 12, 12), 12)
            };
            let all = v.display_range();
            let len = all.end - all.start;
            let (a, b) = (
                all.start + a.min(b) * len / 10_000,
                all.start + a.max(b) * len / 10_000,
            );
            let plan = plan_smart_video_cut(&v, a..b, trims.0, trims.1).expect("plan");
            check(&v, &plan, &(a..b), trims, gop * D);
        }
    }
}
