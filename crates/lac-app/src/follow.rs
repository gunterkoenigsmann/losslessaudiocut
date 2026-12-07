//! Whether the zoomed waveform follows the playhead during playback.
//!
//! While playing, the waveform pages along when the playhead walks out of
//! the visible part, so the playhead stays in view. But a user who scrolls
//! or zooms away from the playhead during playback wants to look at
//! something else: paging back would pull the waveform away under them.
//! So following pauses as soon as the user moves the view and the playhead
//! is no longer visible, and resumes once the playhead is visible again,
//! whether because it walked into the view or because the user moved the
//! view back to it.
//!
//! The front end does not need to report every way the view can be moved
//! (wheel, scroll bar, minimap, zoom commands, perspectives, resizing):
//! [`PlayheadFollower`] notices a move by comparing the visible part with
//! the one it saw on its previous tick.

use std::ops::Range;

use lac_core::SamplePos;

/// Decides, once per timer tick during playback, whether to scroll the
/// waveform to the playhead. See the [module documentation](self).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayheadFollower {
    /// Whether the view pages along with the playhead.
    following: bool,
    /// The visible part after the previous tick, `None` before the first
    /// tick of a playback.
    last_visible: Option<Range<SamplePos>>,
}

impl Default for PlayheadFollower {
    fn default() -> Self {
        Self {
            following: true,
            last_visible: None,
        }
    }
}

impl PlayheadFollower {
    /// Starts afresh: the next tick follows the playhead wherever it is.
    /// Call this whenever playback is not running (stopped, or the pointer
    /// leads while scrubbing), so that a new playback starts following.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Whether the view currently pages along with the playhead.
    pub fn is_following(&self) -> bool {
        self.following
    }

    /// One timer tick during playback, with the waveform's `visible` part
    /// and the `playhead`'s source position. Returns where the view should
    /// start to bring the playhead back into view (the playhead at its
    /// left edge, paging along), or `None` to leave the view alone. After
    /// scrolling, report the resulting visible part with
    /// [`PlayheadFollower::scrolled`], or the next tick takes the scroll
    /// for the user's.
    pub fn tick(&mut self, visible: Range<SamplePos>, playhead: SamplePos) -> Option<SamplePos> {
        let moved_by_user = self
            .last_visible
            .as_ref()
            .is_some_and(|last| *last != visible);
        let in_view = visible.contains(&playhead);
        if in_view {
            // Back in view, however it got there: follow again.
            self.following = true;
        } else if moved_by_user {
            // The user looks elsewhere; don't pull the view back.
            self.following = false;
        }
        self.last_visible = Some(visible);
        (!in_view && self.following).then_some(playhead)
    }

    /// The view was scrolled as [`PlayheadFollower::tick`] asked; `visible`
    /// is its new visible part.
    pub fn scrolled(&mut self, visible: Range<SamplePos>) {
        self.last_visible = Some(visible);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::waveform::WaveformView;

    /// A view of 1000 pixels at 10 samples per pixel (10 000 samples in
    /// view) on a timeline of 1 000 000 samples, starting at `start`.
    fn view(start: SamplePos) -> WaveformView {
        let mut v = WaveformView::new(1_000_000, 1000);
        v.zoom_at(0.0, v.samples_per_pixel() / 10.0);
        v.scroll_to(start);
        v
    }

    /// One tick as the GUI does it: scrolls `v` where the follower says.
    fn tick(f: &mut PlayheadFollower, v: &mut WaveformView, playhead: SamplePos) -> bool {
        match f.tick(v.visible(), playhead) {
            Some(pos) => {
                v.scroll_to(pos);
                f.scrolled(v.visible());
                true
            }
            None => false,
        }
    }

    #[test]
    fn the_view_pages_along_with_the_playhead() {
        let mut f = PlayheadFollower::default();
        let mut v = view(0);
        assert_eq!(v.visible(), 0..10_000);
        assert!(!tick(&mut f, &mut v, 5_000));
        assert!(!tick(&mut f, &mut v, 9_999));
        // Out at the right edge: the playhead goes to the left edge.
        assert!(tick(&mut f, &mut v, 10_100));
        assert_eq!(v.visible(), 10_100..20_100);
        // Our own scroll is not taken for the user's.
        assert!(!tick(&mut f, &mut v, 15_000));
        assert!(tick(&mut f, &mut v, 20_200));
        assert_eq!(v.visible().start, 20_200);
        assert!(f.is_following());
    }

    #[test]
    fn a_new_playback_jumps_to_the_playhead() {
        let mut f = PlayheadFollower::default();
        let mut v = view(500_000);
        assert!(tick(&mut f, &mut v, 1_000));
        assert_eq!(v.visible().start, 1_000);
    }

    #[test]
    fn scrolling_away_stops_following_until_the_playhead_is_back_in_view() {
        let mut f = PlayheadFollower::default();
        let mut v = view(0);
        assert!(!tick(&mut f, &mut v, 1_000));
        // The user scrolls ahead, away from the playhead.
        v.scroll_to(50_000);
        for playhead in [2_000, 10_500, 30_000, 49_999] {
            assert!(!tick(&mut f, &mut v, playhead), "at {playhead}");
            assert_eq!(v.visible().start, 50_000);
            assert!(!f.is_following());
        }
        // The playhead walks into the view: following again ...
        assert!(!tick(&mut f, &mut v, 50_100));
        assert!(f.is_following());
        // ... and paging along when it leaves at the right edge.
        assert!(tick(&mut f, &mut v, 60_100));
        assert_eq!(v.visible().start, 60_100);
    }

    #[test]
    fn scrolling_back_to_the_playhead_resumes_following() {
        let mut f = PlayheadFollower::default();
        let mut v = view(20_000);
        assert!(!tick(&mut f, &mut v, 21_000));
        // Scrolled back, behind the playhead, which then never reaches
        // the view.
        v.scroll_to(0);
        assert!(!tick(&mut f, &mut v, 22_000));
        assert!(!tick(&mut f, &mut v, 30_000));
        assert_eq!(v.visible().start, 0);
        assert!(!f.is_following());
        // The user scrolls to the playhead: following again.
        v.scroll_to(35_000);
        assert!(!tick(&mut f, &mut v, 40_000));
        assert!(f.is_following());
        assert!(tick(&mut f, &mut v, 45_000));
        assert_eq!(v.visible().start, 45_000);
    }

    #[test]
    fn zooming_away_stops_following_and_zooming_around_it_does_not() {
        let mut f = PlayheadFollower::default();
        let mut v = view(0);
        assert!(!tick(&mut f, &mut v, 5_000));
        // Zooming in at the playhead keeps it in view: still following.
        v.zoom_at(500.0, 2.0);
        assert!(v.visible().contains(&5_000));
        assert!(!tick(&mut f, &mut v, 5_000));
        assert!(f.is_following());
        // Zooming in at the left edge loses it: no more following.
        let start = v.visible().start;
        v.zoom_at(0.0, 4.0);
        assert!(!tick(&mut f, &mut v, 5_100));
        assert_eq!(v.visible().start, start);
        assert!(!f.is_following());
    }

    #[test]
    fn a_reset_follows_again() {
        let mut f = PlayheadFollower::default();
        let mut v = view(0);
        assert!(!tick(&mut f, &mut v, 1_000));
        v.scroll_to(50_000);
        assert!(!tick(&mut f, &mut v, 2_000));
        // Playback stopped and started again.
        f.reset();
        assert!(tick(&mut f, &mut v, 2_000));
        assert_eq!(v.visible().start, 2_000);
    }
}
