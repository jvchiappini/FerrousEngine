//! The scroll controller: wheel, touchpad and momentum, in one place.
//!
//! Every call is `O(1)` and allocation-free. The controller owns a single
//! container's offset and velocity; the router keeps one per hovered scroll
//! container and mirrors the offset into the keyed store so layout, paint and
//! hit testing see the same number.
//!
//! Deltas follow the platform convention: a positive `y` scrolls the content
//! up (the wheel moves away from the user), so the offset decreases.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)] // reason: row, column and pixel values are bounded UI quantities
use glam::Vec2;

/// Angular frequency of the edge spring, per second: a pull peaks after
/// `1 / SPRING_RATE` and is home again in about a third of a second.
const SPRING_RATE: f32 = 13.0;
/// Damping ratio. Just under critical: it lands softly, without ringing.
const SPRING_DAMPING: f32 = 0.86;
/// The furthest the content stretches past its end, in logical pixels.
const MAX_PULL: f32 = 34.0;
/// Pixels per second of pull given by each pixel scrolled past the end.
const PULL_GAIN: f32 = 11.0;
/// How close to the end the content must be for the spring to take over.
const PULL_REACH: f32 = 20.0;
/// Longest step the spring integrates at once, seconds.
const SPRING_STEP: f32 = 1.0 / 120.0;

/// How a wheel delta is expressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollKind {
    /// Discrete wheel lines (one notch is typically `1.0`).
    Line,
    /// Pixel deltas from a precision touchpad or a high-resolution wheel.
    Pixel,
}

/// One scroll container's offset and momentum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollController {
    offset: Vec2,
    target: Vec2,
    velocity: Vec2,
    max: Vec2,
    line_height: f32,
    friction: f32,
    smooth: bool,
    elastic: bool,
    /// How far the content is stretched past an end, and how fast it moves.
    pull: Vec2,
    pull_velocity: Vec2,
    /// Travel past the end still to be handed to the spring.
    pending: Vec2,
}

impl Default for ScrollController {
    fn default() -> Self {
        Self {
            offset: Vec2::ZERO,
            target: Vec2::ZERO,
            velocity: Vec2::ZERO,
            max: Vec2::ZERO,
            line_height: 32.0,
            friction: 6.0,
            smooth: false,
            elastic: false,
            pull: Vec2::ZERO,
            pull_velocity: Vec2::ZERO,
            pending: Vec2::ZERO,
        }
    }
}

impl ScrollController {
    /// A controller at the top of its content.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the line height a wheel notch travels.
    pub fn set_line_height(&mut self, line_height: f32) {
        self.line_height = line_height.max(1.0);
    }

    /// Sets the momentum decay rate per second.
    pub fn set_friction(&mut self, friction: f32) {
        self.friction = friction.max(0.0);
    }

    /// Enables or disables smooth wheel scrolling.
    ///
    /// With smooth scrolling a wheel sets a target and [`Self::advance`] eases
    /// the real offset toward it, so a notch never jumps in one frame.
    /// Disabling it snaps the target to the current offset and restores the
    /// immediate-wheel behaviour. The default is `false`.
    pub fn set_smooth(&mut self, smooth: bool) {
        self.smooth = smooth;
        self.target = self.offset;
    }

    /// Whether smooth wheel scrolling is enabled.
    #[must_use]
    pub fn smooth(&self) -> bool {
        self.smooth
    }

    /// Makes the ends elastic: scrolling past one stretches the content a
    /// little and a damped spring brings it back. Needs smooth scrolling.
    pub fn set_elastic(&mut self, elastic: bool) {
        self.elastic = elastic;
        if !elastic {
            self.settle();
        }
    }

    /// Whether the ends are elastic.
    #[must_use]
    pub fn elastic(&self) -> bool {
        self.elastic
    }

    /// How far the content is stretched past an end right now.
    #[must_use]
    pub fn pull(&self) -> Vec2 {
        self.pull
    }

    /// The offset without the stretch: always inside the bounds.
    #[must_use]
    pub fn rest(&self) -> Vec2 {
        self.offset
    }

    /// Drops the stretch at once. Store [`Self::offset`] again afterwards.
    pub fn settle(&mut self) {
        self.pull = Vec2::ZERO;
        self.pull_velocity = Vec2::ZERO;
        self.pending = Vec2::ZERO;
    }

    /// The offset the smooth easing is heading toward.
    ///
    /// It always equals [`Self::offset`] when smooth scrolling is disabled.
    #[must_use]
    pub fn target(&self) -> Vec2 {
        self.target
    }

    /// The offset to draw with, stretch included.
    #[must_use]
    pub fn offset(&self) -> Vec2 {
        self.offset + self.pull
    }

    /// The current velocity in logical pixels per second.
    #[must_use]
    pub fn velocity(&self) -> Vec2 {
        self.velocity
    }

    /// The maximum offset (`content - viewport`, never negative).
    #[must_use]
    pub fn max(&self) -> Vec2 {
        self.max
    }

    /// Whether momentum or smooth easing is still moving the content.
    #[must_use]
    pub fn is_moving(&self) -> bool {
        self.velocity.length_squared() > 0.0
            || self.springing()
            || (self.smooth && (self.target - self.offset).length_squared() > 0.0625)
    }

    fn springing(&self) -> bool {
        self.pull != Vec2::ZERO || self.pull_velocity != Vec2::ZERO || self.pending != Vec2::ZERO
    }

    /// Sets the offset, clamped to the bounds; returns whether it changed.
    ///
    /// The smooth target follows the offset so a programmatic jump is not
    /// immediately undone by an in-flight wheel ease.
    pub fn set_offset(&mut self, offset: Vec2) -> bool {
        let clamped = clamp(offset, self.max);
        self.target = clamped;
        if clamped == self.offset {
            return false;
        }
        self.offset = clamped;
        true
    }

    /// Sets the scrollable range from the viewport and content sizes.
    ///
    /// A negative or non-finite difference clamps to zero, and the offset and
    /// smooth target are pulled back inside the new range.
    pub fn set_bounds(&mut self, viewport: Vec2, content: Vec2) {
        self.max = Vec2::new(
            (content.x - viewport.x).max(0.0),
            (content.y - viewport.y).max(0.0),
        );
        self.offset = clamp(self.offset, self.max);
        self.target = clamp(self.target, self.max);
    }

    /// Applies a wheel or touchpad delta.
    ///
    /// A line delta travels `line_height` pixels per line. With `Shift` held a
    /// vertical wheel becomes horizontal (the desktop convention). With smooth
    /// scrolling enabled the delta moves the target and [`Self::advance`] eases
    /// the offset; otherwise the offset moves immediately. A pixel delta also
    /// seeds the momentum velocity. Returns whether the applied delta changed
    /// the target or offset.
    pub fn wheel(&mut self, delta: Vec2, kind: ScrollKind, shift: bool) -> bool {
        let (dx, dy) = if shift && delta.x.abs() < f32::EPSILON {
            (delta.y, 0.0)
        } else {
            (delta.x, delta.y)
        };
        let scaled = match kind {
            ScrollKind::Line => Vec2::new(dx, dy) * self.line_height,
            ScrollKind::Pixel => Vec2::new(dx, dy),
        };
        if scaled == Vec2::ZERO {
            return false;
        }
        if self.smooth {
            let wanted = self.target - scaled;
            let next = clamp(wanted, self.max);
            let mut moved = next != self.target;
            self.target = next;
            if self.elastic {
                let limit = Vec2::splat(MAX_PULL * 4.0);
                let excess = wanted - next;
                // Turning back forgets what was still pushing the other way.
                self.pending =
                    (keep_direction(self.pending, -scaled) + excess).clamp(-limit, limit);
                moved |= excess != Vec2::ZERO;
            }
            if kind == ScrollKind::Pixel {
                self.velocity = -scaled * 60.0;
            }
            return moved;
        }
        let moved = self.set_offset(self.offset - scaled);
        if kind == ScrollKind::Pixel {
            self.velocity = -scaled * 60.0;
        }
        moved
    }

    /// Advances momentum or smooth easing by `dt_s` seconds.
    ///
    /// In the default mode, exponential decay keeps momentum independent of the
    /// frame rate (`velocity *= exp(-friction * dt)`); below one logical pixel
    /// per second the motion stops, and hitting a bound zeroes that axis'
    /// velocity.
    ///
    /// With smooth scrolling enabled the offset eases toward the target with
    /// `alpha = 1 - exp(-12 * dt)` and snaps once it is within 0.25 logical
    /// pixels; any seeded velocity is decayed so [`Self::is_moving`] settles.
    /// Returns whether the offset moved.
    pub fn advance(&mut self, dt_s: f32) -> bool {
        if dt_s <= 0.0 {
            return false;
        }
        if self.smooth {
            let eased = self.advance_smooth(dt_s);
            return self.advance_spring(dt_s) || eased;
        }
        if !self.is_moving() {
            return false;
        }
        let decay = (-self.friction * dt_s).exp();
        self.velocity *= decay;
        if self.velocity.length_squared() < 1.0 {
            self.velocity = Vec2::ZERO;
            return false;
        }
        let before = self.offset;
        let next = clamp(self.offset + self.velocity * dt_s, self.max);
        if (next.x <= 0.0 && self.velocity.x < 0.0)
            || (next.x >= self.max.x && self.velocity.x > 0.0)
        {
            self.velocity.x = 0.0;
        }
        if (next.y <= 0.0 && self.velocity.y < 0.0)
            || (next.y >= self.max.y && self.velocity.y > 0.0)
        {
            self.velocity.y = 0.0;
        }
        self.offset = next;
        self.target = next;
        self.offset != before
    }

    fn advance_smooth(&mut self, dt_s: f32) -> bool {
        let decay = (-self.friction * dt_s).exp();
        self.velocity *= decay;
        if self.velocity.length_squared() < 1.0 {
            self.velocity = Vec2::ZERO;
        }
        let before = self.offset;
        let diff = self.target - self.offset;
        if diff.length_squared() <= 0.0625 {
            if self.offset == self.target {
                self.velocity = Vec2::ZERO;
                return false;
            }
            self.offset = self.target;
            self.velocity = Vec2::ZERO;
            return true;
        }
        let alpha = 1.0 - (-12.0 * dt_s).exp();
        let mut next = self.offset + diff * alpha;
        if (self.target - next).length_squared() <= 0.0625 {
            next = self.target;
            self.velocity = Vec2::ZERO;
        }
        self.offset = next;
        self.offset != before
    }

    /// Moves the stretch: a push past the end becomes speed, never a jump, and
    /// the spring takes it home.
    fn advance_spring(&mut self, dt_s: f32) -> bool {
        if !self.springing() {
            return false;
        }
        let gap = (self.target - self.offset).abs();
        self.pull_velocity.x += push(&mut self.pending.x, self.pull.x, gap.x);
        self.pull_velocity.y += push(&mut self.pending.y, self.pull.y, gap.y);
        let mut left = dt_s.min(0.1);
        while left > 0.0 {
            let step = left.min(SPRING_STEP);
            let force = self.pull * SPRING_RATE * SPRING_RATE
                + self.pull_velocity * 2.0 * SPRING_DAMPING * SPRING_RATE;
            self.pull_velocity -= force * step;
            self.pull += self.pull_velocity * step;
            left -= step;
        }
        self.pull = self
            .pull
            .clamp(Vec2::splat(-MAX_PULL), Vec2::splat(MAX_PULL));
        if self.pending == Vec2::ZERO
            && self.pull.length_squared() < 0.04
            && self.pull_velocity.length_squared() < 16.0
        {
            self.settle();
        }
        true
    }

    /// Scrolls so the vertical range `y0..y1` is visible.
    pub fn ensure_visible(&mut self, y0: f32, y1: f32, viewport_height: f32) -> bool {
        if y0 < self.offset.y {
            return self.set_offset(Vec2::new(self.offset.x, y0));
        }
        if y1 > self.offset.y + viewport_height {
            let target = (y1 - viewport_height).min(self.max.y);
            return self.set_offset(Vec2::new(self.offset.x, target));
        }
        false
    }

    /// Scrolls so `row` of a uniform list is visible.
    pub fn scroll_to_index(
        &mut self,
        index: usize,
        item_height: f32,
        viewport_height: f32,
    ) -> bool {
        let y0 = index as f32 * item_height;
        self.ensure_visible(y0, y0 + item_height, viewport_height)
    }

    /// Jumps to a vertical offset.
    pub fn scroll_to(&mut self, y: f32) -> bool {
        self.set_offset(Vec2::new(self.offset.x, y))
    }

    /// Stops momentum and smooth easing immediately.
    pub fn stop(&mut self) {
        self.velocity = Vec2::ZERO;
        self.target = self.offset;
    }
}

/// Speed a pending push gives the spring once the content is at its end. The
/// more it is stretched already, the harder it gets.
fn push(pending: &mut f32, pull: f32, gap: f32) -> f32 {
    if *pending == 0.0 || gap > PULL_REACH {
        return 0.0;
    }
    let give = if pull * *pending > 0.0 {
        1.0 - (pull.abs() / MAX_PULL).min(1.0)
    } else {
        1.0
    };
    // One wheel notch asks for about a quarter of the stretch; a hard fling
    // reaches the limit but does not go through it.
    let strongest = MAX_PULL * SPRING_RATE * 2.2;
    let speed = (*pending * PULL_GAIN).clamp(-strongest, strongest) * give;
    *pending = 0.0;
    speed
}

/// `value` where it points the same way as `direction`, zero elsewhere.
fn keep_direction(value: Vec2, direction: Vec2) -> Vec2 {
    let keep = |v: f32, d: f32| if v * d < 0.0 { 0.0 } else { v };
    Vec2::new(keep(value.x, direction.x), keep(value.y, direction.y))
}

fn clamp(value: Vec2, max: Vec2) -> Vec2 {
    Vec2::new(
        value.x.clamp(0.0, max.x.max(0.0)),
        value.y.clamp(0.0, max.y.max(0.0)),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp)] // reason: exact token arithmetic in tests
    use super::{ScrollController, ScrollKind};
    use glam::Vec2;

    fn controller() -> ScrollController {
        let mut controller = ScrollController::new();
        controller.set_bounds(Vec2::new(100.0, 100.0), Vec2::new(100.0, 1100.0));
        controller
    }

    #[test]
    fn wheel_lines_and_clamping() {
        let mut controller = controller();
        // A negative delta is a wheel step toward the end of the content.
        assert!(controller.wheel(Vec2::new(0.0, -1.0), ScrollKind::Line, false));
        assert_eq!(controller.offset().y, 32.0);
        assert!(controller.wheel(Vec2::new(0.0, -100.0), ScrollKind::Line, false));
        assert_eq!(controller.offset().y, 1000.0);
        assert!(!controller.wheel(Vec2::new(0.0, -1.0), ScrollKind::Line, false));
        assert!(controller.wheel(Vec2::new(0.0, 100.0), ScrollKind::Line, false));
        assert_eq!(controller.offset().y, 0.0);
        assert!(!controller.wheel(Vec2::new(0.0, 1.0), ScrollKind::Line, false));
    }

    #[test]
    fn shift_turns_a_vertical_wheel_horizontal() {
        let mut controller = ScrollController::new();
        controller.set_bounds(Vec2::new(100.0, 100.0), Vec2::new(1100.0, 100.0));
        assert!(controller.wheel(Vec2::new(0.0, -1.0), ScrollKind::Line, true));
        assert_eq!(controller.offset(), Vec2::new(32.0, 0.0));
    }

    #[test]
    fn pixel_deltas_seed_momentum_that_decays() {
        let mut controller = controller();
        controller.wheel(Vec2::new(0.0, -30.0), ScrollKind::Pixel, false);
        assert!(controller.is_moving());
        let first = controller.offset().y;
        assert!(controller.advance(1.0 / 60.0));
        assert!(controller.offset().y > first);
        for _ in 0..600 {
            if !controller.advance(1.0 / 60.0) {
                break;
            }
        }
        assert!(!controller.is_moving());
        assert_eq!(controller.velocity(), Vec2::ZERO);
    }

    #[test]
    fn momentum_stops_at_the_bottom() {
        let mut controller = controller();
        controller.set_offset(Vec2::new(0.0, 990.0));
        controller.wheel(Vec2::new(0.0, -50.0), ScrollKind::Pixel, false);
        for _ in 0..60 {
            controller.advance(1.0 / 60.0);
        }
        assert_eq!(controller.offset().y, 1000.0);
        assert!(!controller.is_moving());
    }

    #[test]
    fn smooth_wheel_eases_to_the_target_over_several_frames() {
        let mut controller = controller();
        controller.set_smooth(true);
        assert!(controller.wheel(Vec2::new(0.0, -1.0), ScrollKind::Line, false));
        assert_eq!(controller.offset().y, 0.0, "a notch does not jump");
        assert_eq!(controller.target().y, 32.0);
        assert!(controller.is_moving());
        let mut steps = 0;
        while controller.advance(1.0 / 60.0) {
            steps += 1;
            assert!(controller.offset().y <= 32.0, "still approaching");
        }
        assert!(steps > 1, "converged in {steps} steps");
        assert_eq!(controller.offset().y, 32.0);
        assert!(!controller.is_moving());
    }

    fn elastic(content: f32) -> ScrollController {
        let mut c = ScrollController::new();
        c.set_bounds(Vec2::new(100.0, 100.0), Vec2::new(100.0, content));
        c.set_smooth(true);
        c.set_elastic(true);
        c
    }

    /// Offsets of every frame until it rests.
    fn play(c: &mut ScrollController) -> Vec<f32> {
        let mut path = vec![c.offset().y];
        while c.is_moving() {
            c.advance(1.0 / 60.0);
            path.push(c.offset().y);
            assert!(path.len() < 120, "never settles");
        }
        path
    }

    #[test]
    fn an_elastic_end_stretches_without_a_jump_and_comes_home() {
        for content in [100.0, 1100.0] {
            let mut c = elastic(content);
            let end = content - 100.0;
            c.set_offset(Vec2::new(0.0, end));
            assert!(c.wheel(Vec2::new(0.0, -1.0), ScrollKind::Line, false));
            let path = play(&mut c);
            let peak = path.iter().copied().fold(0.0, f32::max) - end;
            assert!((5.0..14.0).contains(&peak), "one notch stretched {peak}");
            for pair in path.windows(2) {
                assert!((pair[1] - pair[0]).abs() < 7.0, "jumped {pair:?}");
            }
            let undershoot = end - path.iter().copied().fold(f32::MAX, f32::min);
            assert!(undershoot < 1.0, "rings by {undershoot}");
            assert_eq!(c.offset().y, end);
            assert!(path.len() < 45, "{} frames", path.len());
        }
    }

    #[test]
    fn a_hard_fling_never_passes_the_stretch_limit() {
        let mut c = elastic(1100.0);
        let mut peak = 0.0_f32;
        for _ in 0..200 {
            c.wheel(Vec2::new(0.0, -5.0), ScrollKind::Line, false);
            c.advance(1.0 / 60.0);
            peak = peak.max(c.offset().y);
            assert!(c.rest().y <= 1000.0);
        }
        assert!(peak > 1010.0 && peak <= 1000.0 + super::MAX_PULL, "{peak}");
        play(&mut c);
        assert_eq!(c.offset().y, 1000.0);
    }

    #[test]
    fn stopping_lets_the_stretch_finish() {
        let mut c = elastic(100.0);
        c.wheel(Vec2::new(0.0, 2.0), ScrollKind::Line, false);
        c.advance(0.05);
        assert!(c.offset().y < 0.0);
        c.stop();
        play(&mut c);
        assert_eq!(c.offset().y, 0.0);
    }

    #[test]
    fn smooth_disabled_keeps_the_immediate_wheel() {
        let mut controller = controller();
        controller.set_smooth(true);
        controller.set_smooth(false);
        assert!(controller.wheel(Vec2::new(0.0, -1.0), ScrollKind::Line, false));
        assert_eq!(controller.offset().y, 32.0);
        assert_eq!(controller.target(), controller.offset());
        assert!(!controller.is_moving());
    }

    #[test]
    fn reveal_above_and_below() {
        let mut controller = controller();
        assert!(controller.ensure_visible(200.0, 240.0, 100.0));
        assert_eq!(controller.offset().y, 140.0);
        assert!(controller.ensure_visible(40.0, 60.0, 100.0));
        assert_eq!(controller.offset().y, 40.0);
        assert!(!controller.ensure_visible(50.0, 60.0, 100.0));
        assert!(controller.scroll_to_index(40, 24.0, 100.0));
        assert_eq!(controller.offset().y, 884.0);
    }

    #[test]
    fn a_viewport_larger_than_the_content_cannot_scroll() {
        let mut controller = ScrollController::new();
        controller.set_bounds(Vec2::new(500.0, 500.0), Vec2::new(100.0, 100.0));
        assert_eq!(controller.max(), Vec2::ZERO);
        assert!(!controller.wheel(Vec2::new(0.0, 1.0), ScrollKind::Line, false));
        assert!(!controller.advance(0.016));
    }

    #[test]
    fn zero_deltas_are_no_ops() {
        let mut controller = controller();
        assert!(!controller.wheel(Vec2::ZERO, ScrollKind::Line, false));
        assert!(!controller.advance(0.0));
        assert!(!controller.is_moving());
    }
}
