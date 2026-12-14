//! Tests of smart cuts of videos ([`VideoJoins::Reencode`], issue #215):
//! joins are frame-exact because the pictures between a join and the next
//! keyframe are re-encoded, while the rest of the picture and all of the
//! sound are copied.
//!
//! Fixtures (from `lac-container/tests/fixtures/generate.sh`): 2 s of
//! 64x64 H.264 at 30 fps with a keyframe every 15 frames and AAC sound at
//! 48 kHz, once without B-frames (`video_h264_aac.mp4`) and once with two
//! B-frames and movie fragments (`video_h264_fragmented.mp4`).
//!
//! Oracles, all through ffmpeg (an independent demuxer and decoder):
//! 1. The export decodes without a single error message.
//! 2. It shows exactly the pictures asked for, frame-exact at the joins:
//!    as many as the source shows in the kept ranges.
//! 3. Copied pictures decode bit for bit like the source's; re-encoded
//!    ones are close to them (PSNR of at least 40 dB, where the encoder's
//!    quality setting gives about 50).
//! 4. The sound is the source's, bit for bit, except in the first AAC
//!    frame after each join (the golden rule's documented window).
//! 5. Picture and sound end together, within half an audio packet.

use std::ffi::OsStr;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::Command;

use lac_app::{CutRequest, ExportOptions, Source, Streams, VideoJoins};
use lac_core::{MediaTime, SamplePos, VideoIndex, VideoSegment};

/// Audio samples per video frame (48 kHz, 30 fps).
const FRAME: SamplePos = 1600;

/// Bytes of one 64x64 picture in 4:2:0.
const PICTURE: usize = 64 * 64 * 3 / 2;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../lac-container/tests/fixtures")
        .join(name)
}

/// A fresh directory for one export (tests run in parallel, so each call
/// gets its own).
fn temp_dir(name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("lac-app-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

/// Runs ffmpeg with `args`, returning stdout, or `None` without ffmpeg
/// (unless `LAC_REQUIRE_TOOLS` is set, as in CI). Fails on any message
/// on stderr (oracle 1).
fn ffmpeg(args: &[&OsStr]) -> Option<Vec<u8>> {
    let o = match Command::new("ffmpeg").args(args).output() {
        Ok(o) => o,
        Err(_) if std::env::var_os("LAC_REQUIRE_TOOLS").is_some() => {
            panic!("ffmpeg is required (LAC_REQUIRE_TOOLS is set)")
        }
        Err(_) => return None,
    };
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && err.trim().is_empty(), "ffmpeg: {err}");
    Some(o.stdout)
}

/// The pictures of `file` as raw 4:2:0 data, in display order.
fn pictures(file: &Path) -> Option<Vec<Vec<u8>>> {
    let raw = ffmpeg(&[
        "-v".as_ref(),
        "error".as_ref(),
        "-i".as_ref(),
        file.as_os_str(),
        "-map".as_ref(),
        "0:v:0".as_ref(),
        // Every decoded picture once, whatever the frame timing.
        "-fps_mode".as_ref(),
        "passthrough".as_ref(),
        "-f".as_ref(),
        "rawvideo".as_ref(),
        "-pix_fmt".as_ref(),
        "yuv420p".as_ref(),
        "-".as_ref(),
    ])?;
    assert_eq!(raw.len() % PICTURE, 0);
    Some(raw.chunks(PICTURE).map(<[u8]>::to_vec).collect())
}

/// The sound of `file` as interleaved `f32` samples.
fn sound(file: &Path) -> Option<Vec<f32>> {
    let raw = ffmpeg(&[
        "-v".as_ref(),
        "error".as_ref(),
        "-i".as_ref(),
        file.as_os_str(),
        "-map".as_ref(),
        "0:a:0".as_ref(),
        "-f".as_ref(),
        "f32le".as_ref(),
        "-".as_ref(),
    ])?;
    Some(
        raw.as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect(),
    )
}

/// Peak signal-to-noise ratio of two pictures, in dB.
fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let mse = a
        .iter()
        .zip(b)
        .map(|(&x, &y)| (f64::from(x) - f64::from(y)).powi(2))
        .sum::<f64>()
        / a.len() as f64;
    if mse == 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0 * 255.0 / mse).log10()
    }
}

/// The source pictures shown in `span`, as positions in display order
/// (ffmpeg's numbering of the source's pictures).
fn shown(index: &VideoIndex, span: &Range<MediaTime>) -> Vec<usize> {
    index
        .display_order()
        .iter()
        .enumerate()
        .filter(|&(_, &k)| span.contains(&index.presentation_time(k)))
        .map(|(rank, _)| rank)
        .collect()
}

/// Exports `keep` of `name` as a smart cut and checks the oracles.
/// Returns how many pictures were re-encoded.
fn check(name: &str, keep: &[Range<SamplePos>]) -> usize {
    let dir = temp_dir(&format!("smart-{name}"));
    let input = fixture(name);
    let output = dir.join("out.mp4");
    let mut source = Source::open(&input).expect("open");
    let exported = source
        .export_with(
            &CutRequest::Keep(keep.to_vec()),
            None,
            &output,
            ExportOptions {
                streams: Streams::All,
                joins: VideoJoins::Reencode,
            },
        )
        .expect("export");
    assert!(
        exported.notes.iter().any(|n| n.contains("re-encoded")),
        "{name}: {:?}",
        exported.notes
    );

    // The same plans as the export made, to know which pictures to expect.
    let mut file = std::io::BufReader::new(std::fs::File::open(&input).expect("input"));
    let container = lac_container::open(&mut file).expect("container");
    let plans = container
        .plan_smart(keep)
        .expect("plan")
        .expect("H.264 in MP4 can be re-encoded");
    let index = container.video().expect("video").clone();
    let mut expected: Vec<(usize, bool)> = Vec::new(); // (source picture, copied)
    for p in &plans {
        for s in &p.video.segments {
            let copied = matches!(s, VideoSegment::Copy(_));
            expected.extend(shown(&index, &s.actual()).into_iter().map(|k| (k, copied)));
        }
    }
    let reencoded = expected.iter().filter(|(_, c)| !c).count();

    // Oracles 1 to 3.
    let (Some(src), Some(out)) = (pictures(&input), pictures(&output)) else {
        return reencoded;
    };
    assert_eq!(out.len(), expected.len(), "{name}: pictures of {keep:?}");
    for (i, ((k, copied), got)) in expected.iter().zip(&out).enumerate() {
        if *copied {
            assert!(
                *got == src[*k],
                "{name}: copied picture {i} differs from source picture {k}"
            );
        } else {
            let q = psnr(got, &src[*k]);
            assert!(q >= 40.0, "{name}: re-encoded picture {i}: {q:.1} dB");
        }
    }

    // Oracle 4: the sound, part by part, outside the window after joins.
    let (Some(src), Some(out)) = (sound(&input), sound(&output)) else {
        return reencoded;
    };
    let ch = source.info().channels as usize;
    let mut at = 0usize;
    for (i, p) in plans.iter().enumerate() {
        let r = p.audio.actual.start as usize..p.audio.actual.end as usize;
        let skip = if i == 0 { 0 } else { 1024.min(r.len()) };
        let want = &src[(r.start + skip) * ch..r.end * ch];
        let got = &out[(at + skip) * ch..(at + r.len()) * ch];
        assert!(want == got, "{name}: sound of part {i} ({r:?})");
        at += r.len();
    }
    // Older ffmpeg also plays the hidden end of the last packet.
    assert!(out.len() >= at * ch, "{name}: sound length");

    // Oracle 5: picture and sound end together.
    let o = lac_container::mp4::Mp4File::open(&mut std::fs::File::open(&output).expect("out"))
        .expect("reopen");
    let v = o.video().expect("video");
    let shown = v.shown();
    let ov = (v.delay() + shown.end - shown.start) as f64 / f64::from(v.index().info().timescale);
    let audio_s = at as f64 / 48_000.0;
    assert!(
        (audio_s - ov).abs() <= 512.0 / 48_000.0 + 1e-3,
        "{name}: audio {audio_s} s, video {ov} s"
    );
    let _ = std::fs::remove_dir_all(&dir);
    reencoded
}

/// Deleting from inside a GOP: the part after the join starts with the
/// picture asked for, not at the keyframe before it.
#[test]
fn joins_are_frame_exact() {
    // Keyframes at 0, 15, 30 and 45. The second part starts at 36: frames
    // 36 to 44 are re-encoded, 45 on copied.
    for name in ["video_h264_aac.mp4", "video_h264_fragmented.mp4"] {
        let n = check(name, &[0..20 * FRAME, 36 * FRAME..60 * FRAME]);
        assert!(n >= 9, "{name}: {n} pictures re-encoded");
        assert!(n <= 9 + 15, "{name}: {n} pictures re-encoded");
    }
}

/// Several joins, one part inside a single GOP.
#[test]
fn several_joins_and_short_parts() {
    for name in ["video_h264_aac.mp4", "video_h264_fragmented.mp4"] {
        check(
            name,
            &[
                3 * FRAME..10 * FRAME,
                17 * FRAME..22 * FRAME,
                33 * FRAME..58 * FRAME,
            ],
        );
    }
}

/// A join on a keyframe needs no re-encoding at all.
#[test]
fn joins_on_keyframes_copy_everything() {
    let n = check(
        "video_h264_aac.mp4",
        &[0..15 * FRAME, 30 * FRAME..60 * FRAME],
    );
    assert_eq!(n, 0);
}

/// Video that cannot be re-encoded yet is cut at keyframes as before, and
/// the export says why.
#[test]
fn other_codecs_fall_back_to_keyframe_joins() {
    let dir = temp_dir("smart-fallback");
    let output = dir.join("out.mov");
    let mut source = Source::open(fixture("video_hevc_opengop.mov")).expect("open");
    let exported = source
        .export_with(
            &CutRequest::Keep(vec![0..20 * FRAME, 36 * FRAME..60 * FRAME]),
            None,
            &output,
            ExportOptions {
                streams: Streams::All,
                joins: VideoJoins::Reencode,
            },
        )
        .expect("export");
    assert_eq!(exported.notes.len(), 1, "{:?}", exported.notes);
    assert!(exported.notes[0].contains("HEVC"), "{:?}", exported.notes);
    // The second part starts at the keyframe 30, as a lossless cut does.
    assert!(exported.kept[1].actual.start <= 31 * FRAME);
    let _ = std::fs::remove_dir_all(&dir);
}
