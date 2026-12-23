//! Decides how many tiles go into a frame, from the time between frames.
//!
//! The browser does not say how long the GPU took, but it delays the next frame
//! when the GPU is late. Growing slowly and halving at the first delay keeps the
//! page fluid on a small laptop and still uses all of a large card.

/// A frame longer than this is felt as a stutter (ms).
const LATE_MS: f64 = 28.0;
/// Longer gaps come from a hidden tab, not from the GPU.
const PAUSED_MS: f64 = 500.0;
const MAX_TILES: f32 = 4096.0;

#[derive(Debug, Clone, Copy)]
pub struct Pace {
    tiles: f32,
    last_ms: Option<f64>,
}

impl Default for Pace {
    fn default() -> Self {
        Self { tiles: 1.0, last_ms: None }
    }
}

impl Pace {
    pub fn next(&mut self, now_ms: f64) -> u32 {
        if let Some(last) = self.last_ms.replace(now_ms) {
            let gap = now_ms - last;
            if gap < LATE_MS {
                self.tiles = (self.tiles * 1.15 + 0.1).min(MAX_TILES);
            } else if gap < PAUSED_MS {
                self.tiles = (self.tiles * 0.5).max(1.0);
            }
        }
        self.tiles as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs against a GPU that needs `ms` per tile and returns the usual load.
    fn settle(ms: f64) -> (u32, f64) {
        let (mut pace, mut now, mut worst) = (Pace::default(), 0.0, 0.0_f64);
        let mut tiles = 1;
        for i in 0..400 {
            tiles = pace.next(now);
            let frame = (tiles as f64 * ms).max(16.7);
            if i > 100 {
                worst = worst.max(frame);
            }
            now += frame;
        }
        (tiles, worst)
    }

    #[test]
    fn a_fast_card_gets_more_work_and_neither_stutters() {
        let (slow, slow_ms) = settle(6.0);
        let (fast, fast_ms) = settle(0.1);
        assert!(fast > slow * 10, "{fast} vs {slow}");
        assert!(slow_ms < 40.0 && fast_ms < 40.0, "{slow_ms} {fast_ms}");
    }

    #[test]
    fn coming_back_to_the_tab_does_not_slow_it_down() {
        let mut pace = Pace::default();
        (0..40).for_each(|i| {
            pace.next(i as f64 * 16.0);
        });
        let before = pace.tiles;
        pace.next(60_000.0);
        assert_eq!(pace.tiles, before);
    }
}
