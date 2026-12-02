# lac-container

The demuxers and muxers of
[losslessaudiocut](https://github.com/gunterkoenigsmann/losslessaudiocut):
cut audio (and video) files **without re-encoding lossy audio**, by copying
the compressed packets verbatim.

Pure Rust, no FFmpeg and no other system library. Supported containers:

| Module | Formats |
|--------|---------|
| `wav`, `aiff` | WAV, AIFF, AIFF-C (PCM and float) |
| `flac` | native FLAC |
| `ogg` | Ogg Vorbis, Opus, Speex, also chained streams |
| `mp3` | MPEG-1/2/2.5 Layer III, with the LAME/Xing tag |
| `mp4` | MP4, M4A, 3GP, MOV with AAC, ALAC, Opus, AMR or PCM, also with video |
| `mkv` | Matroska, WebM with Opus, also with video |
| `adts`, `ac3` | raw AAC (ADTS), raw AC-3 |

`open` detects the format from the file's content and returns it behind
the `Container` trait: its packet index, what the format can do when
cutting (`CutCapabilities`), its tags, and `write_cut`, which writes the
kept ranges joined into a new file of the same format. Every format reads
and writes its own tags (ID3v2, Vorbis comments, MP4 `ilst`, RIFF `INFO`,
...).

Kept audio decodes to exactly the same samples as the source. The cut is
sample-exact where the container can trim (FLAC and PCM boundary frames
are rewritten, which is itself lossless; Ogg, MP4 and MP3 with a LAME tag
mark the samples to drop) and otherwise widened outwards to whole packets.
The data model (sample positions, packet index, cut plans) is in
[`lac-core`](https://crates.io/crates/lac-core). Decoding to PCM is not
part of this crate; the losslessaudiocut application uses FFmpeg's
decoders for that, fed with the packets from `Container::read_decode_packet`.

## Example

Keep the first and the last quarter second of a WAV file, joined:

```rust
use std::io::Cursor;

// A mono 16-bit WAV file with 8000 samples at 8 kHz, built in memory.
let samples: Vec<i16> = (0..8000).map(|i| (i % 200) as i16 * 100).collect();
let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
let mut wav = Vec::new();
wav.extend_from_slice(b"RIFF");
wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
wav.extend_from_slice(b"WAVEfmt ");
wav.extend_from_slice(&16u32.to_le_bytes());
wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
wav.extend_from_slice(&1u16.to_le_bytes()); // mono
wav.extend_from_slice(&8000u32.to_le_bytes()); // sample rate
wav.extend_from_slice(&16000u32.to_le_bytes()); // bytes per second
wav.extend_from_slice(&2u16.to_le_bytes()); // block align
wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
wav.extend_from_slice(b"data");
wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
wav.extend_from_slice(&data);

let mut source = Cursor::new(wav);
let file = lac_container::open(&mut source)?;
assert_eq!(file.format_name(), "WAV");
assert_eq!(file.index().total_samples(), 8000);

// Plan the kept ranges (in sample frames) and write them joined.
let plans = file.plan(&[0..2000, 6000..8000])?;
let mut output = Cursor::new(Vec::new());
file.write_cut(&mut source, &plans, None, &mut output)?;

// The result holds exactly the kept samples.
let mut output = Cursor::new(output.into_inner());
let cut = lac_container::open(&mut output)?;
assert_eq!(cut.index().total_samples(), 4000);
let bytes = output.into_inner();
let kept: Vec<u8> = [&data[..4000], &data[12000..]].concat();
assert!(bytes.windows(kept.len()).any(|w| w == kept.as_slice()));
# Ok::<(), Box<dyn std::error::Error>>(())
```

## License

LGPL-3.0-or-later (the GNU Lesser General Public License, version 3 or
later; see `LICENSE.LESSER` and the GPL text it builds on in `LICENSE`).
Programs under any license may use this crate; changes to the crate itself
stay under the LGPL. The losslessaudiocut application is GPL-3.0-or-later.
