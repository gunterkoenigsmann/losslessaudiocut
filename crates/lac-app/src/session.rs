//! Opening a source file and exporting a cut of it.
//!
//! This is the "open" and "export" use case of the architecture: the CLI
//! calls it once per invocation, the GUI keeps a [`Source`] open while the
//! user edits and calls [`Source::export`] when they save.

use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

use lac_container::{Container, ContainerError};
use lac_core::{
    AudioStreamInfo, CutPlan, EditError, EditList, EncodedSpan, MediaTime, PacketIndex, PlanError,
    Rounding, SamplePos, SmartCutPlan, SourceId, Tags, rescale,
};

use crate::i18n::trf;
use crate::ranges;

/// Errors of the use cases in this module.
///
/// Each variant carries enough context (usually the path) for its message
/// to be shown to the user as it is.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// The file could not be opened for reading.
    #[error("cannot open {}", path.display())]
    Open {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        #[source]
        source: std::io::Error,
    },
    /// The file was opened but is not a supported or valid audio file.
    #[error("cannot read {}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// What the container parser reported.
        #[source]
        source: ContainerError,
    },
    /// The output file could not be created or written.
    #[error("cannot write {}", path.display())]
    Write {
        /// The output file.
        path: PathBuf,
        /// What went wrong.
        #[source]
        source: ContainerError,
    },
    /// Exporting onto the source file would destroy it while it is read.
    #[error("output must not be the input file")]
    OutputIsInput,
    /// A requested range does not fit the file.
    #[error(transparent)]
    Edit(#[from] EditError),
    /// The cut planner rejected a range.
    #[error(transparent)]
    Plan(#[from] PlanError),
}

/// What to cut out of a source, in sample frames of the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CutRequest {
    /// Delete these ranges and join the rest. Ranges refer to the original
    /// timeline and may overlap or come in any order.
    Delete(Vec<Range<SamplePos>>),
    /// Keep only these ranges, joined in the given order. Empty ranges are
    /// ignored.
    Keep(Vec<Range<SamplePos>>),
}

/// One stretch of the source that ended up in an exported file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptRange {
    /// The range that was asked for.
    pub requested: Range<SamplePos>,
    /// The range the file actually contains: equal to `requested`, or
    /// widened to packet boundaries where the format cannot cut exactly.
    pub actual: Range<SamplePos>,
    /// Sample frames played around `actual` that are not part of the source
    /// timeline (MP3 encoder delay or padding that a join cannot hide).
    pub padding: SamplePos,
}

impl KeptRange {
    /// True if the file contains exactly the requested samples.
    pub fn is_exact(&self) -> bool {
        self.requested == self.actual && self.padding == 0
    }

    /// Sample frames this range occupies in the output file.
    pub fn output_len(&self) -> SamplePos {
        self.actual.end - self.actual.start + self.padding
    }
}

/// An opened source file: its parsed container plus the reader that the
/// muxer copies packets from.
pub struct Source {
    path: PathBuf,
    container: Box<dyn Container>,
    reader: BufReader<File>,
}

impl Source {
    /// Opens a file of any supported format, detected from its content.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AppError> {
        let path = path.as_ref().to_path_buf();
        let file = File::open(&path).map_err(|source| AppError::Open {
            path: path.clone(),
            source,
        })?;
        let mut reader = BufReader::new(file);
        let container = lac_container::open(&mut reader).map_err(|source| AppError::Read {
            path: path.clone(),
            source,
        })?;
        Ok(Source {
            path,
            container,
            reader,
        })
    }

    /// The path the source was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Short format name, e.g. `FLAC` or `Ogg (Speex)`.
    pub fn format_name(&self) -> &'static str {
        self.container.format_name()
    }

    /// Format details such as bit depth or bit rate, for display.
    pub fn details(&self) -> String {
        self.container.details()
    }

    /// The frames of the source's video track, if it has one.
    pub fn video(&self) -> Option<&lac_core::VideoIndex> {
        self.container.video()
    }

    /// How audio positions map to the video's times, if the source has
    /// a video track.
    pub fn video_clock(&self) -> Option<crate::video::VideoClock> {
        let v = self.container.video()?;
        Some(crate::video::VideoClock::new(
            self.container.index().info().sample_rate,
            v.info().timescale,
            self.container.video_offset(),
        ))
    }

    /// A decoder for the pictures of the video track, if there is one;
    /// it reads through [`Source::video_picture`].
    pub fn video_decoder(&self) -> Option<lac_decode::VideoDecoder> {
        lac_decode::VideoDecoder::new(self.container.as_ref())
    }

    /// The picture `decoder` shows at video time `time`, see
    /// [`lac_decode::VideoDecoder::picture_at`].
    pub fn video_picture(
        &mut self,
        decoder: &mut lac_decode::VideoDecoder,
        time: lac_core::MediaTime,
    ) -> Result<lac_decode::Picture, lac_decode::DecodeError> {
        decoder.picture_at(&mut self.reader, time)
    }

    /// The decoded frame `decoder` shows at video time `time`, in the
    /// decoder's pixel format, see [`lac_decode::VideoDecoder::frame_at`].
    pub fn video_frame(
        &mut self,
        decoder: &mut lac_decode::VideoDecoder,
        time: lac_core::MediaTime,
    ) -> Result<lac_decode::Frame, lac_decode::DecodeError> {
        decoder.frame_at(&mut self.reader, time)
    }

    /// Problems found while parsing that did not prevent opening the file.
    pub fn warnings(&self) -> &[String] {
        self.container.warnings()
    }

    /// Notes that apply to every cut of this file, for the export report:
    /// where players may decode a cut differently although every packet
    /// is copied verbatim (generated codec noise, see
    /// [`lac_container::Container::cut_notes`]). Reads the packets it
    /// needs; a read error only means there is nothing to say.
    pub fn cut_notes(&mut self) -> Vec<String> {
        self.container
            .cut_notes(&mut self.reader)
            .unwrap_or_default()
    }

    /// The packet index, the single source of truth for positions.
    pub fn index(&self) -> &PacketIndex {
        self.container.index()
    }

    /// Sample rate, channel count etc. of the audio stream.
    pub fn info(&self) -> AudioStreamInfo {
        self.index().info()
    }

    /// Length of the stream in sample frames.
    pub fn total_samples(&self) -> SamplePos {
        self.index().total_samples()
    }

    /// Decodes the whole source once and builds its waveform summary.
    ///
    /// `progress` is called after every decoded chunk with the summary so
    /// far (the GUI shows it while it grows); returning
    /// [`lac_decode::Flow::Stop`] cancels, e.g. when the file is closed.
    pub fn build_peaks(
        &mut self,
        mut progress: impl FnMut(&lac_peaks::PeakSummary) -> lac_decode::Flow,
    ) -> Result<(lac_peaks::PeakSummary, lac_decode::DecodeReport), lac_decode::DecodeError> {
        let mut builder = lac_peaks::PeakBuilder::new(self.container.index());
        let report = lac_decode::decode_all(self.container.as_ref(), &mut self.reader, |chunk| {
            builder.push(chunk);
            progress(builder.summary())
        })?;
        Ok((builder.finish(), report))
    }

    /// Decodes the whole source once and computes its analysis features
    /// (level, spectral flatness, band spectrum per ~20 ms), from which
    /// [`lac_analysis::detect`] suggests deletable pauses and track starts.
    ///
    /// `progress` is called after every decoded chunk with the number of
    /// sample frames analysed so far; returning [`lac_decode::Flow::Stop`]
    /// cancels.
    pub fn analyze(
        &mut self,
        mut progress: impl FnMut(SamplePos) -> lac_decode::Flow,
    ) -> Result<(lac_analysis::Features, lac_decode::DecodeReport), lac_decode::DecodeError> {
        let info = self.info();
        let channels = usize::from(info.channels);
        let mut extractor = lac_analysis::FeatureExtractor::new(info.sample_rate, channels);
        let mut done: SamplePos = 0;
        let report = lac_decode::decode_all(self.container.as_ref(), &mut self.reader, |chunk| {
            extractor.push(chunk);
            done += (chunk.len() / channels.max(1)) as SamplePos;
            progress(done)
        })?;
        Ok((extractor.finish(), report))
    }

    /// Decodes the sample frames in `range` (clamped to the timeline) as
    /// interleaved `f32`, without decoding from the start of the file; see
    /// [`lac_decode::decode_range`].
    pub fn decode_range(
        &mut self,
        range: Range<SamplePos>,
    ) -> Result<Vec<f32>, lac_decode::DecodeError> {
        lac_decode::decode_range(self.container.as_ref(), &mut self.reader, range)
    }

    /// The ranges of the source that `request` keeps, in output order,
    /// without empty ones.
    pub fn kept_ranges(&self, request: &CutRequest) -> Result<Vec<Range<SamplePos>>, AppError> {
        let total = self.total_samples();
        let kept = match request {
            CutRequest::Delete(delete) => {
                let mut delete = delete.clone();
                ranges::normalize(&mut delete);
                let mut edit = EditList::whole(SourceId(0), total, Tags::default());
                // Deletes refer to the original timeline, so apply them from
                // the last to the first: earlier positions stay valid that way.
                for r in delete.iter().rev() {
                    edit.tracks[0].delete(r.clone())?;
                }
                edit.tracks
                    .swap_remove(0)
                    .segments
                    .into_iter()
                    .map(|s| s.range)
                    .collect()
            }
            CutRequest::Keep(keep) => {
                for r in keep {
                    if r.start > r.end || r.end > total {
                        return Err(EditError::OutOfRange {
                            start: r.start,
                            end: r.end,
                            len: total,
                        }
                        .into());
                    }
                }
                keep.clone()
            }
        };
        Ok(kept.into_iter().filter(|r| r.start < r.end).collect())
    }

    /// The source's tags, as far as [`Tags`] can hold them.
    pub fn tags(&self) -> &Tags {
        self.container.tags()
    }

    /// The parts the file marks as tracks, with their tags; empty for most
    /// files (see [`lac_container::Container::chapters`]).
    pub fn chapters(&self) -> &[lac_container::Chapter] {
        self.container.chapters()
    }

    /// Writes the part of the source selected by `request` to `output`,
    /// without re-encoding, and reports what each kept range became. The
    /// file gets `tags` if given, else it keeps the source's tags.
    pub fn export(
        &mut self,
        request: &CutRequest,
        tags: Option<&Tags>,
        output: impl AsRef<Path>,
    ) -> Result<Vec<KeptRange>, AppError> {
        self.export_streams(request, tags, output, Streams::All)
    }

    /// Like [`Source::export`], but writes only the tracks `streams`
    /// names. [`Streams::AudioOnly`] writes only the sound of a video: the
    /// same container without its video track (e.g. an MP4 with only the
    /// AAC track, for a `.m4a`), still without re-encoding. Its joins are
    /// planned for the audio alone, so they need not move to keyframes
    /// (see [`lac_container::Container::plan_audio`]); for a file without
    /// video it writes the same as [`Streams::All`].
    pub fn export_streams(
        &mut self,
        request: &CutRequest,
        tags: Option<&Tags>,
        output: impl AsRef<Path>,
        streams: Streams,
    ) -> Result<Vec<KeptRange>, AppError> {
        let options = ExportOptions {
            streams,
            joins: VideoJoins::Keyframes,
        };
        Ok(self.export_with(request, tags, output, options)?.kept)
    }

    /// Like [`Source::export_streams`], with the choice of how joins in a
    /// video are made ([`VideoJoins`]). With [`VideoJoins::Reencode`] the
    /// pictures between each join and the nearest keyframe are re-encoded
    /// (a smart cut, see [`lac_core::plan_av_smart_cuts`]) where the format
    /// allows; elsewhere the joins move to keyframes, and the export's
    /// notes say why. The sound is never re-encoded.
    pub fn export_with(
        &mut self,
        request: &CutRequest,
        tags: Option<&Tags>,
        output: impl AsRef<Path>,
        options: ExportOptions,
    ) -> Result<Exported, AppError> {
        let output = output.as_ref();
        if same_file(&self.path, output) {
            return Err(AppError::OutputIsInput);
        }
        let kept = self.kept_ranges(request)?;
        let mut notes = Vec::new();
        // A smart cut, if asked for and possible: its plans and the
        // re-encoded pictures. Without joins (one kept range) there is
        // nothing to re-encode: the edit list trims the file's ends.
        let smart = match options {
            ExportOptions {
                streams: Streams::All,
                joins: VideoJoins::Reencode,
            } if kept.len() > 1 && self.container.video().is_some() => {
                match self.smart_cut(&kept) {
                    Ok(s) => s,
                    Err(reason) => {
                        notes.push(trf(
                            "the joins were moved to keyframes instead of re-encoding the pictures there: {reason}",
                            &[("reason", &reason)],
                        ));
                        None
                    }
                }
            }
            _ => None,
        };
        let plans: Vec<CutPlan> = match (&smart, options.streams) {
            (Some((plans, _)), _) => plans.iter().map(|p| p.audio.clone()).collect(),
            (None, Streams::All) => self.container.plan(&kept)?,
            (None, Streams::AudioOnly) => self.container.plan_audio(&kept)?,
        };

        let write_err = |source: ContainerError| AppError::Write {
            path: output.to_path_buf(),
            source,
        };
        let file = File::create(output).map_err(|e| write_err(e.into()))?;
        let mut w = BufWriter::new(file);
        match &smart {
            Some((smart_plans, encoded)) => {
                let ticks: MediaTime = smart_plans
                    .iter()
                    .flat_map(|p| p.video.reencoded())
                    .map(|s| s.shown.end - s.shown.start)
                    .sum();
                if let Some(v) = self.container.video() {
                    let ms = rescale(ticks, v.info().timescale, 1000, Rounding::Nearest);
                    notes.push(trf(
                        "{ms} ms of picture around the joins were re-encoded",
                        &[("ms", &ms)],
                    ));
                }
                self.container
                    .write_smart_cut(&mut self.reader, smart_plans, encoded, tags, &mut w)
                    .map_err(write_err)?;
            }
            None => self
                .container
                .write_cut(&mut self.reader, &plans, tags, &mut w)
                .map_err(write_err)?,
        }
        w.flush().map_err(|e| write_err(e.into()))?;

        // A video file's plan may merge parts (see `Container::plan`);
        // each plan then stands for all requested ranges it overlaps. (Its
        // audio may end up to half a packet short of a request at a join,
        // so overlap, not containment.)
        let kept = plans
            .into_iter()
            .filter_map(|p| {
                let inside = kept
                    .iter()
                    .filter(|r| r.start < p.actual.end && p.actual.start < r.end);
                let requested = inside
                    .clone()
                    .map(|r| r.start)
                    .min()
                    .zip(inside.map(|r| r.end).max())
                    .map(|(a, b)| a..b)?;
                Some(KeptRange {
                    requested,
                    padding: p.padding_before + p.padding_after,
                    actual: p.actual,
                })
            })
            .collect();
        Ok(Exported { kept, notes })
    }

    /// Plans a smart cut of `kept` and re-encodes its pictures; `Ok(None)`
    /// for a format that cannot store re-encoded pictures; an error
    /// message (for the export's notes) when re-encoding is impossible.
    #[allow(clippy::type_complexity)]
    fn smart_cut(
        &mut self,
        kept: &[Range<SamplePos>],
    ) -> Result<Option<(Vec<SmartCutPlan>, Vec<EncodedSpan>)>, String> {
        let Some(plans) = self.container.plan_smart(kept).map_err(|e| e.to_string())? else {
            let codec = self
                .container
                .video()
                .map(|v| v.info().codec.name())
                .unwrap_or_default();
            return Err(trf(
                "only H.264 video in MP4, QuickTime or 3GPP can be re-encoded at joins, not {codec} in {format}",
                &[("codec", &codec), ("format", &self.container.format_name())],
            ));
        };
        let mut encoder =
            lac_decode::Reencoder::new(self.container.as_ref()).map_err(|e| e.to_string())?;
        let mut encoded = Vec::new();
        for span in plans.iter().flat_map(|p| p.video.reencoded()) {
            encoded.push(
                encoder
                    .encode(&mut self.reader, span)
                    .map_err(|e| e.to_string())?,
            );
        }
        Ok(Some((plans, encoded)))
    }
}

/// How an export joins the kept parts of a video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VideoJoins {
    /// Losslessly: the part after a join starts at a keyframe, so up to
    /// one keyframe interval of the deleted part stays in the file (picture
    /// and sound, in sync).
    #[default]
    Keyframes,
    /// Frame-exact: the pictures between a join and the nearest keyframe
    /// are decoded and encoded anew (a *smart cut*); the rest of the
    /// picture and all of the sound are copied. Only for H.264 video in
    /// MP4 so far; other files fall back to [`VideoJoins::Keyframes`].
    Reencode,
}

/// What [`Source::export_with`] writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExportOptions {
    /// Which tracks.
    pub streams: Streams,
    /// How joins in a video are made.
    pub joins: VideoJoins,
}

/// The result of [`Source::export_with`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    /// What each kept range became.
    pub kept: Vec<KeptRange>,
    /// Notes for the user about this export (re-encoded pictures, or why
    /// they could not be re-encoded).
    pub notes: Vec<String>,
}

/// Which tracks of the source an export writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Streams {
    /// Everything that is cut: the audio and, if there is one, the video.
    #[default]
    All,
    /// The audio alone, also of a video (see [`Source::export_streams`]).
    AudioOnly,
}

/// True if both paths name the same existing file.
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}
