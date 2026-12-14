# losslessaudiocut

<img src="packaging/icons/losslessaudiocut.svg" alt="losslessaudiocut logo: a cut strip of film" width="96" align="right">

A lossless audio cutter in Rust: delete parts of a recording, join the rest
or split it into tracks, without ever re-encoding lossy audio.

Status: version 1.4. WAV, AIFF, FLAC, Ogg (Vorbis, Opus, Speex), MP3,
MP4/M4A/3GP/MOV (AAC, ALAC, Opus, AMR, PCM), raw AAC (ADTS), AC-3 and Matroska/WebM (Opus, with VP8, VP9, AV1, H.264 or HEVC video) cutting work from the command
Status: version 1.3. WAV, AIFF, FLAC, Ogg (Vorbis, Opus, Speex), MP3,
MP4/M4A/3GP/MOV (AAC, ALAC, Opus, AMR, PCM), raw AAC (ADTS), AC-3, E-AC-3 and Matroska/WebM (Opus, with VP8, VP9, AV1, H.264 or HEVC video) cutting work from the command
line and in the wxWidgets GUI (waveform, zoom, select, delete, split into
tracks, undo, export, playback of the result, scrubbing, playback speed, a
track list with per-track tags). Since 1.1 videos are cut too, keeping
their picture without re-encoding it, with a video preview and a strip of
keyframe pictures. Since 1.2 `pip install losslessaudiocut` brings the
command line tool and a Python API. Since 1.3 a video cut can also be
exported as sound alone, and the libraries on crates.io are LGPL. Since
1.4 joins in H.264 videos can be made exact to the frame (opt-in). See
[`docs/architecture.md`](docs/architecture.md) for the design.

## Install

On Linux, from the Snap Store (development builds on the edge channel
until the first release):

```sh
sudo snap install losslessaudiocut --edge
losslessaudiocut              # the GUI
losslessaudiocut.cli --help   # the command line tool (`lac` below)
```

The snap can open files in your home directory; for USB sticks and other
drives run `sudo snap connect losslessaudiocut:removable-media`. Packaging
and release steps: [`docs/snap.md`](docs/snap.md).

With Python, on Linux, macOS and Windows: the command line tool `lac` and
a Python API (`import losslessaudiocut`), no other installation needed
(see [`docs/python.md`](docs/python.md)):

```sh
pip install losslessaudiocut
lac --help
```

For Windows (zip or installer), macOS (DMG) and Linux (AppImage), download
the package for your system from the
[releases page](https://github.com/gunterkoenigsmann/losslessaudiocut/releases);
see [`docs/release.md`](docs/release.md) for what each contains.

As a Rust library: the format-independent data model and cut planning
(`lac-core`) and the demuxers and muxers (`lac-container`) are on
crates.io. They are pure Rust; decoding to PCM is not part of them. See
[`docs/crates-io.md`](docs/crates-io.md).

```toml
[dependencies]
lac-container = "1.4"
```

## GUI

```sh
cargo run --bin losslessaudiocut -- recording.mp3
```

The file argument is optional (`--help` and `--version` work too); on macOS
files opened from the Finder arrive as an "open documents" event, which the
program handles the same way. If edits are not exported yet, it asks before
switching to the new file.

Mouse wheel zooms at the pointer, Shift + wheel (or a horizontal wheel,
such as a sideways two-finger swipe on a touchpad) scrolls, in the
direction the system's natural or classic scrolling setting gives. A
touchpad pinch zooms at the pointer too (macOS and Windows; not yet on
Linux, issue #201). Wheel, swipe and pinch over the minimap act on the
waveform the same way, zooming towards the spot under the pointer.
View menu: zoom in (Ctrl++), out (Ctrl+-), to fit (Ctrl+0).

Drag with the left mouse button to select, Shift+click to move the nearer
edge of the selection. Edit menu: delete the selection (Del), restore deleted
parts inside it (Ctrl+R), undo (Ctrl+Z), redo (Ctrl+Y), select all (Ctrl+A)
or nothing (Esc). Deleted parts stay visible, shaded red, so they can be
restored; the export leaves them out. File > Export (Ctrl+E) writes the kept
parts to a new file of the same format without re-encoding; the status bar
then says how much the cuts moved to packet boundaries. File > Export
selection (Ctrl+Alt+E, or "Export selection as…" in the waveform's
right-click menu) writes only what is kept of the selection to a file of
your choice. A `*` in the title marks edits that are not exported yet (an
export of the selection does not count), and closing or opening another
file asks before they are lost.

File > Save project (Ctrl+S) keeps the edits, track splits, tags and the
shown part of the waveform in a small text file (`.lacproj`) next to the
recording or anywhere else; opening that file with File > Open (or from the
command line) brings the recording back with them. A recording inside the
project file's folder is stored by a relative path, so the folder can be
moved as a whole.

Edits that are neither exported nor saved are also kept in a recovery copy
in the user's data folder (on Linux `~/.local/share/losslessaudiocut/recovery`),
written a moment after each change. After a crash or a power cut the program
offers to restore them, at start or when the recording is opened again.
Saving, exporting or discarding the edits removes the copy.

Edit > Settings (Ctrl+,) has a page per topic: *Detection* sets the
shortest pause to suggest, how long a pause must be to start a new track,
the shortest track, whether a change of sound or of key without a pause
starts a new track, and whether the streams of a chained Ogg file are
offered as tracks (off for recorded web radio that changes its title
every few seconds); the suggestions in the waveform follow at once,
without analysing the file again. *Waveform* sets how
strongly tracks and the selection are coloured. Changes show at once;
Cancel takes them back. *Interface* chooses the language (English, German
or the system's) and light or dark windows (or like the system, the
default); both apply from the next start.

Ctrl+K starts a new track at the cursor (or the selection start), Ctrl+J
joins the track under the cursor with the one before it, and F2 names it.
Track boundaries show as dashed lines with the track number and name, and
each track is tinted, with the same tint behind its row of the track
list; drag a boundary with the mouse to move it (the pointer turns into a left-right arrow
over it; the whole drag is one undo step). With
tracks, File > Export asks for a folder and writes one file per track,
`<name>-01 <track name>.<ext>`, `<name>-02.<ext>`, …; a track that is
deleted entirely gets no file. Each file gets the source's tags with its
track number (counting the files written), the number of tracks, and the
track's name as title.

Deleting and splitting combine: to turn a recording of two lectures into
two files without the long break in the middle of each, split where the
second lecture starts (Ctrl+K), then select each break and delete it. Each
track's file then joins the parts of its track that are kept, still
without re-encoding (a lossy codec's join is described in
[docs/architecture.md](docs/architecture.md#join-points-inside-a-file)).
In a video the part after a join starts at the keyframe at or before
the end of the deletion (so up to one keyframe interval of the break
stays), and the sound is cut at the audio packet boundary nearest to the
picture, so picture and sound stay within
half a packet of each other however many joins a file has (*File >
Exact video joins* avoids the leftover, see below). The command
line does the same with one `lac cut` per file and `--delete` (or
several `--keep`) ranges.

The track list under the waveform (View > Track list, Ctrl+L) shows every
track with the tags its file will get: title, artist, album, album artist,
track number and count, date, genre and comment. Click a cell and type to
change it (the title is the track's name); changed values are shown in
bold blue, and typing the original value back undoes the change. Edit > Use
for all tracks (Ctrl+Shift+A) gives every track the value of the selected
cell, e.g. the album. Edit > Copy tags (Ctrl+C) copies the selected cells,
one field or several, of one track or several; Edit > Paste tags (Ctrl+V)
puts them into the same fields of the selected tracks, so a track can take
over another one's artist and album in two keystrokes. One copied track
goes into every selected track, several into consecutive rows. The copy
is tab-separated text, so it pastes into a spreadsheet, and text copied
from one pastes into the list from the selected cell on. While typing in a
cell, Ctrl+C and Ctrl+V copy and paste text as usual. Selecting a row
moves the cursor to that track. Tag changes (pastes included) are undone with Ctrl+Z like any other edit. Right-clicking a row
opens the track's menu: zoom to it, play its first or last 3 seconds, move
the cursor or a selection edge to its start or end, join it with the
previous track, delete or restore it. With several rows selected (drag over
them, or Shift-click), it offers to merge their tracks into one; so does
the waveform's menu for a selection that reaches into several tracks.

Edit > Move track up and Move track down (Ctrl+Shift+Up/Down), or the
same entries in a row's menu, change the order of the tracks: the track
under the cursor swaps places with its neighbour in the list. It gets that
number (and file name prefix), and a whole-file export plays the tracks in
the list's order; in the waveform it stays where it is in the recording.
Joining tracks out of order is as lossless as joining after a deletion.

*View > Perspective* (Ctrl+1 to Ctrl+6) zooms to the whole file, from the
start to just after the selection start, around the selection start, the
selection with some context, around the selection end, or from just before
the selection end to the end; the context is 5 seconds, capped at the ends
of the file. Without a selection the cursor stands in for both edges. With
these keys a selection's edges can be checked and dragged one after the
other.

A time ruler along the bottom of the waveform shows the time scale at any
zoom, down to fractions of a millisecond (View > Time ruler switches it
off).

The minimap above the waveform shows the whole recording with deleted parts
shaded, track boundaries and the playhead; a frame marks the part the
waveform window shows. Drag the frame, or click beside it, to go there.
Drag beside the frame to zoom the waveform to the range you drag over.

The bar *Selection and clock* shows where the selection starts and ends,
its length, and a large play clock (source time, like the waveform). Type a
time into a field and press Enter to set the selection: a start keeps the
end, an end or a length keeps the start; without a selection, a start moves
the cursor. Times are seconds, `m:ss`, `h:mm:ss` (all with optional
decimals) or `@frames`.

*File > Open recent* lists the last nine files opened; the list is kept
between runs, and a file that no longer exists is taken off it when chosen.

View > Log opens a pane that keeps every message of the status bar with
its time, so a warning that flashed by can be read again.

The toolbar, the minimap, the selection bar, the track list and the log are
dockable panes: drag them by their gripper or title to another edge of the
window, float them, resize or close them; the View menu shows and hides each
one. Their arrangement and the window size are remembered between runs.

While the waveform loads, the file is also searched for pauses (silence or
only noise) and track starts. Suggested pauses show as a strip along the
bottom (teal for silence, amber for noise), suggested track starts as a tick
at the top. *Edit > Split at suggested track starts* (Ctrl+Shift+K) and
*Edit > Delete suggested pauses* (Ctrl+Shift+D) apply them, each as one
undo step.

Space plays and stops. Playback plays what the export will contain: the kept
parts, with the deleted ones skipped, starting at the selection or at the
cursor (a click without dragging puts it; Home moves it to the start).
Clicking while playing jumps there; stopping returns to the cursor.
*Play > Play track beginning* (Ctrl+Shift+B) and *Play track end*
(Ctrl+Shift+E), also on the toolbar, play the first or last 3 seconds of
the track at the cursor, to check where a track starts and ends.

Dragging with the right mouse button (or holding it still for a moment)
scrubs: playback follows the pointer in short pieces of unaltered audio, so
a word or a note can be found by ear. Released, playback goes on from there
if it was running before; otherwise it stops and the cursor stays where the
scrub ended.

Videos (MP4, MOV and 3GP from phones and cameras: H.264, HEVC, AV1, VP9,
ProRes, MPEG-4; with AAC, Opus or AMR sound) are edited by their sound. Opening one shows the *Video*
pane with the picture at the cursor, following playback; `,` and `.`
(*Play > Previous / Next video frame*) move the cursor by one picture.
A strip under the waveform shows the picture at each keyframe.
Exports keep the video without re-encoding it: the file's start and end
are exact to the frame, and where a part was deleted the video continues
at the next keyframe, with the sound following it to within half an
audio frame. *File > Export audio only* writes the sound of the same cut
alone (an MP4 or MOV becomes an `.m4a`, a Matroska an `.mka`), also
without re-encoding and with joins as exact as for an audio file; export
twice for a video and an audio-only version. On the command line,
`lac cut video.mp4 -o short.mp4 --delete 0:10..0:20 --audio-output
short.m4a` writes both in one go, `--audio-only` just the sound.

*File > Exact video joins* (`lac cut --exact-joins`) makes joins in a
video exact to the frame instead: the pictures between a join and the
next keyframe (at most one keyframe interval, usually about a second) are
decoded and encoded anew, and only they; the rest of the picture and all
of the sound are still copied, so the sound stays bit for bit the
source's. This works for H.264 video in MP4, MOV and 3GP (most phones)
and needs FFmpeg with libx264; other videos are cut at keyframes as
before, and the export says why.

A right click (or the menu key) opens a menu for the place clicked. In the
selection it offers to make the selection a new track, to fit the track
under the pointer to it or move one end of that track to one of its edges,
to play its first or last 3 seconds, to fine-tune it to nearby detected
pauses and track starts, and to delete or restore it. Near the playhead it
splits there or moves a selection edge there; anywhere it splits at the
pointer or plays from it. Entries that would change nothing are greyed out.

Dragging a selection with the left button scrubs its moving edge too, so a
cut point can be placed by ear (a plain click stays silent). *Play > Scrub
while selecting* switches that off; it and *Keep pitch* are remembered
between runs.

Ctrl+Up and Ctrl+Down play faster or slower (0.5× to 3×), Ctrl+Shift+N returns to
normal speed; the list next to the Play button in the toolbar picks a speed
directly. By default the pitch stays the same, so speech stays
intelligible when skimming through long recordings; with *Play > Keep pitch*
switched off, the pitch follows the speed like a tape. The speed only
affects listening, never the exported files.

*Play > Control surface (Mackie Control)* lets a DAW controller in its
Mackie Control mode (Behringer X-Touch, iCON Platform, PreSonus FaderPort
and most others) drive the editor over MIDI, the same on every device:

| Control | Does |
|---|---|
| Play / Stop | starts / stops playback |
| Rewind / Fast forward | moves the cursor 5 s back / ahead |
| Jog wheel | moves the cursor 4 pixels of the waveform per step |
| Cursor left / right | to the previous / next track start |
| Cursor up / down | zooms in / out |
| Marker | splits the track at the cursor |
| Undo | undoes the last edit |

It is off by default, because a MIDI keyboard's notes would reach the
transport too. Devices are found when switched on and when plugged in
later.

## Command line

```sh
cargo run --bin lac -- info recording.wav
cargo run --bin lac -- cut recording.wav -o out.wav --delete 1:00..1:30 --delete 5:00..
cargo run --bin lac -- cut recording.wav -o out.wav --keep 0:10..3:45
cargo run --bin lac -- cut show.mp3 -o part2.mp3 --keep 30:00.. --tag title="Part 2" --tag track=2
```

Times are seconds (`90.5`), `m:ss`, `h:mm:ss` or `@N` for sample frame N.
`info` shows the tags; `--tag FIELD=VALUE` changes one in the output (title,
artist, album, album_artist, track, tracktotal, date, genre, comment; an
empty value removes it), the others are copied from the input.

Tab completion: `lac completions SHELL` prints a script for bash, zsh, fish,
PowerShell or elvish, e.g.

```sh
lac completions bash > ~/.local/share/bash-completion/completions/lac
lac completions zsh > ~/.zfunc/_lac      # a directory in $fpath
lac completions fish > ~/.config/fish/completions/lac.fish
```

Manpages: `lac manpages DIR` writes `lac.1`, `lac-cut.1` and one page per
command into `DIR` (for packagers; `man -l DIR/lac.1` shows one without
installing).

The packages ship both: the snap's `losslessaudiocut.cli` completes in bash
out of the box, and each release has the manpages and completions as a
tarball (see [docs/release.md](docs/release.md)).

## Development

Building needs the FFmpeg development files (FFmpeg 5.1 or newer: libavcodec,
libavformat, libavutil) and libclang, e.g. `apt install libavcodec-dev
libavformat-dev libavutil-dev clang pkg-config` or `brew install ffmpeg
pkg-config`. Only FFmpeg's decoders are used.

The GUI uses [wxdragon](https://crates.io/crates/wxdragon), which downloads
and builds wxWidgets itself (the first build takes several minutes). It needs
CMake and a C++ compiler everywhere, and on Linux the GTK 3 development files.
Playback uses [cpal](https://crates.io/crates/cpal), which on Linux needs the
ALSA development files (`apt install cmake ninja-build libgtk-3-dev
libasound2-dev`).

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

Some tests cross-check results with `ffmpeg`, `flac`, `oggdec`
(vorbis-tools), `opusdec` (opus-tools) and `mpg123` if they are installed; set `LAC_REQUIRE_TOOLS=1` to make missing tools an error.
Test fixtures are regenerated with `crates/lac-container/tests/fixtures/generate.sh`. See
[`AGENTS.md`](AGENTS.md) for conventions.

Texts shown to the user are marked with `tr`, `trf`, `tr_menu` or `n_`
from `lac_app::i18n`; the translations are gettext files in
`crates/lac-app/po/`, built into the program. A weekly workflow
(`.github/workflows/translations.yml`) writes the template
`messages.pot` from the code (`cargo run -p lac-app --example update_pot`),
merges it into each `.po` file with `msgmerge` and opens a pull request,
so changed texts never cause conflicts in the `.po` files. Untranslated
texts show in English.

Release packages (Windows zip and installer, macOS DMG, Linux AppImage) are
built by CI when a version tag is pushed; see
[`docs/release.md`](docs/release.md).

## License

GPL-3.0-or-later. The library crates `lac-core` and `lac-container`
(published on crates.io, see [`docs/crates-io.md`](docs/crates-io.md)) are
LGPL-3.0-or-later, so that programs under other licenses can use them.
