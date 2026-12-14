//! # lac-core
//!
//! The format-independent data model of *losslessaudiocut*.
//!
//! This crate has no I/O and no knowledge of any container or codec. It
//! defines
//!
//! - the integer time base ([`SamplePos`]),
//! - the description of a source file as a sequence of packets
//!   ([`PacketInfo`], [`PacketIndex`]),
//! - the non-destructive edit model ([`EditList`], [`Track`], [`Segment`],
//!   [`Tags`]),
//! - and cut planning, which maps a wanted sample range onto whole packets
//!   ([`CutCapabilities`], [`CutPlan`], [`plan_cut`]),
//! - video streams and keyframe-aware cut planning ([`VideoIndex`],
//!   [`VideoCutPlan`], [`plan_video_cut`]), with times in each stream's own
//!   timescale ([`MediaTime`], [`rescale`]), and keeping audio and video
//!   in sync when cutting both ([`plan_av_cuts`]), optionally with
//!   frame-exact joins that re-encode a few pictures ([`plan_av_smart_cuts`]).
//!
//! See [`docs/architecture.md`](https://github.com/gunterkoenigsmann/losslessaudiocut/blob/main/docs/architecture.md)
//! in the repository for the overall design.

mod av;
mod edit;
mod packet;
mod plan;
mod smart;
mod tags;
mod video;

pub use av::{SmartCutPlan, plan_av_cuts, plan_av_smart_cuts};
pub use edit::{EditError, EditList, Segment, SourceId, Track};
pub use packet::{AudioStreamInfo, IndexError, PacketFlags, PacketIndex, PacketInfo};
pub use plan::{CutCapabilities, CutPlan, PlanError, plan_cut, plan_cuts};
pub use smart::{
    EncodedFrame, EncodedSpan, ReencodeSpan, SmartVideoPlan, VideoSegment, plan_smart_video_cut,
    plan_smart_video_cuts,
};
pub use tags::{TagField, TagValueError, Tags, parse_track_number};
pub use video::{
    MediaTime, Rounding, VideoCodec, VideoCutPlan, VideoFrame, VideoIndex, VideoIndexError,
    VideoPlanError, VideoStreamInfo, plan_video_cut, plan_video_cuts, rescale,
};

/// A position or a duration, counted in sample frames at the stream's own
/// sample rate.
///
/// One *sample frame* holds one sample of every channel, so a 4-channel file
/// advances by one `SamplePos` per four samples. All positions inside the
/// program use this integer type; floating-point seconds only exist in user
/// interfaces, so that rounding can never move a cut.
pub type SamplePos = u64;

/// Compiles and runs the examples in `README.md` (the crate's page on
/// crates.io) as doctests, so that they cannot go stale.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
