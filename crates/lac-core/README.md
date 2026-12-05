# lac-core

The format-independent data model of
[losslessaudiocut](https://github.com/gunterkoenigsmann/losslessaudiocut),
a lossless audio (and video) cutter: delete parts of a recording, join the
rest or split it into tracks, without ever re-encoding lossy audio.

This crate has no I/O and no dependencies besides `thiserror`. It holds

- the integer time base (`SamplePos`: sample frames, never floating-point
  seconds, so that rounding can never move a cut),
- the description of a source file as a sequence of packets
  (`PacketInfo`, `PacketIndex`),
- the non-destructive edit model (`EditList`, `Track`, `Segment`, `Tags`),
- cut planning: mapping a wanted sample range onto whole packets, with the
  pre-roll a codec needs and the samples to trim where the container can
  (`CutCapabilities`, `CutPlan`, `plan_cut`, `plan_cuts`),
- keyframe-aware video cut planning and keeping audio and video in sync
  (`VideoIndex`, `plan_video_cut`, `plan_av_cuts`).

The demuxers and muxers that read real files into a `PacketIndex` and write
cut files from `CutPlan`s are in the companion crate
[`lac-container`](https://crates.io/crates/lac-container).

## Example

Plan which packets of an MP3-like stream (1152-sample packets, one packet
of pre-roll, no trimming) must be copied to keep samples 3000 to 5000:

```rust
use lac_core::{AudioStreamInfo, CutCapabilities, PacketFlags, PacketIndex, PacketInfo, plan_cut};

let info = AudioStreamInfo { sample_rate: 44_100, channels: 2 };
let packets = (0..10u32)
    .map(|i| PacketInfo {
        byte_offset: u64::from(i) * 418,
        byte_len: 418,
        first_sample: u64::from(i) * 1152,
        n_samples: 1152,
        hidden_before: 0,
        hidden_after: 0,
        flags: PacketFlags { independent: false },
    })
    .collect();
let index = PacketIndex::new(info, packets)?;
let caps = CutCapabilities {
    preroll_packets: 1,
    can_trim_start: false,
    can_trim_end: false,
    lossless_reencode: false,
    trims_at_file_ends_only: false,
};

let plan = plan_cut(&index, caps, 3000..5000)?;
// Packet 2 (samples 2304..3456) holds the start; packet 1 is its pre-roll
// and packet 4 (4608..5760) holds the end.
assert_eq!(plan.packets, 1..5);
// Without trimming, the pre-roll packet is audible too: the listener gets
// whole packets, widened outwards so that no wanted sample is lost.
assert_eq!(plan.actual, 1152..5760);

// A container that can trim (Ogg granule positions, an MP4 edit list)
// makes the same cut sample-exact.
let exact = CutCapabilities { can_trim_start: true, can_trim_end: true, ..caps };
let plan = plan_cut(&index, exact, 3000..5000)?;
assert_eq!(plan.actual, 3000..5000);
assert_eq!(plan.trim_start, 3000 - 1152); // pre-roll output + head of packet 2
assert_eq!(plan.trim_end, 5760 - 5000);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## License

LGPL-3.0-or-later (the GNU Lesser General Public License, version 3 or
later; see `LICENSE.LESSER` and the GPL text it builds on in `LICENSE`).
Programs under any license may use this crate; changes to the crate itself
stay under the LGPL. The losslessaudiocut application is GPL-3.0-or-later.
