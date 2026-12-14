//! # lac-app
//!
//! The use cases of *losslessaudiocut*, shared by the command line (`lac-cli`)
//! and the GUI (`lac-gui`).
//!
//! Everything here is independent of any user interface toolkit, so it can
//! be unit-tested without a display. Front ends only translate user input
//! into calls of this crate and present the results.
//!
//! - [`time`]: parsing and formatting of user-facing times; the one place
//!   where seconds become sample frames.
//! - [`ranges`]: helpers on sample ranges.
//! - [`session`]: opening a source file, building its waveform summary
//!   and exporting a cut of it.
//! - [`waveform`]: the waveform display's view model (zoom, scroll,
//!   pixel columns).
//! - [`follow`]: whether the waveform pages along with the playhead.
//! - [`peak_job`]: building the waveform summary in a background thread.
//! - [`editor`]: selection, deletions and undo of one recording.
//! - [`export_job`]: writing a cut in a background thread.
//! - [`tag_edits`]: what the user changed in a track's tags.
//! - [`track_list`]: the track list's view model (tags per track).
//! - [`playback`]: playing the kept parts through the audio device.
//! - [`peak_cache`]: the on-disk cache of waveform summaries.
//! - [`analysis_job`]: suggesting deletable pauses and track starts
//!   (`lac-analysis`) in a background thread.
//! - [`layout`]: the main window's dockable panes and how a stored
//!   arrangement of them is restored.
//! - [`positions`]: the position bar (selection start, end, length and
//!   play clock) and typing times into it.
//! - [`ruler`]: ticks and labels of the time ruler under the waveform.
//! - [`minimap`]: the whole recording in one strip, with the visible
//!   part framed and draggable.
//! - [`log`]: the log pane, keeping the status bar's messages.
//! - [`detail`]: decoded samples for a zoomed-in waveform, loaded in the
//!   background with random access.
//! - [`file_types`]: the audio file types the program opens, for the open
//!   dialog and the packages' file associations.
//! - [`launch`]: the GUI program's command line.
//! - [`recent_files`]: the list behind File > Open recent.
//! - [`hover`]: the waveform's tooltips, naming the mark under the
//!   pointer.
//! - [`context_menu`]: the waveform's right-click menu.
//! - [`perspective`]: views of the waveform around the selection's edges.
//! - [`detector_settings`]: the pause and track detector's user settings.
//! - [`i18n`]: translations of the user interface.
//! - [`appearance`]: how strongly track tints and the selection colour.
//! - [`project`]: project files, saving a recording's edits for later.
//! - [`autosave`]: recovery copies of unsaved edits, for after a crash.
//! - [`theme`]: light or dark windows, and the track list's colours in each.
//! - [`metrics`]: sizes of the waveform window's marks, scaled to the
//!   screen.
//! - [`tag_clipboard`]: copying and pasting tags between tracks of the
//!   track list.
//! - [`shortcuts`]: menu shortcuts a text field needs while the user
//!   types in it.
//! - [`video`]: the video preview: which picture belongs to an audio
//!   position, frame stepping, and pictures decoded in the background.
//!
//! See `docs/architecture.md` in the repository for how this crate fits in.

pub mod analysis_job;
pub mod appearance;
pub mod autosave;
pub mod chapters;
pub mod context_menu;
pub mod control_surface;
pub mod detail;
pub mod detector_settings;
pub mod editor;
pub mod export_job;
pub mod file_types;
pub mod follow;
pub mod hover;
pub mod i18n;
pub mod launch;
pub mod layout;
pub mod log;
pub mod metrics;
pub mod minimap;
pub mod peak_cache;
pub mod peak_job;
pub mod perspective;
pub mod playback;
pub mod positions;
pub mod project;
pub mod ranges;
pub mod recent_files;
pub mod ruler;
pub mod session;
pub mod shortcuts;
pub mod tag_clipboard;
pub mod tag_edits;
pub mod theme;
pub mod thumbnails;
pub mod time;
pub mod track_list;
pub mod video;
pub mod waveform;

/// Returned by progress callbacks such as [`Source::analyze`] to go on or stop.
pub use lac_decode::Flow;
pub use session::{
    AppError, CutRequest, ExportOptions, Exported, KeptRange, Source, Streams, VideoJoins,
};
pub use tag_edits::TagEdits;
pub use time::{TimeError, TimeRange, TimeSpec, format_samples};
