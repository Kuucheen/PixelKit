//! The part of a capture that Zoom & Draw shows on one monitor.

use crate::{capture::CaptureRegion, config::ZOOM_DRAW_FACTORS};
use eframe::egui::{Pos2, Rect, Vec2, lerp, pos2, vec2};
use std::time::{Duration, Instant};

const ZOOM_ANIMATION: Duration = Duration::from_millis(160);

/// All rectangles are in source pixels. Positions on the monitor are fractions
/// of the drawn image, so the camera is independent of window size and scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ZoomCamera {
    bounds: Rect,
    level: usize,
    from: Rect,
    to: Rect,
    started: Option<Instant>,
}

impl ZoomCamera {
    pub(super) fn new(region: CaptureRegion) -> Self {
        let bounds = Rect::from_min_size(
            pos2(region.x as f32, region.y as f32),
            vec2(region.width as f32, region.height as f32),
        );
        Self {
            bounds,
            level: 0,
            from: bounds,
            to: bounds,
            started: None,
        }
    }

    pub(super) fn factor(&self) -> u8 {
        ZOOM_DRAW_FACTORS[self.level]
    }

    pub(super) fn can_zoom_in(&self) -> bool {
        self.level + 1 < ZOOM_DRAW_FACTORS.len()
    }

    pub(super) fn animating(&self, now: Instant) -> bool {
        self.started
            .is_some_and(|started| now.saturating_duration_since(started) < ZOOM_ANIMATION)
    }

    /// The source rectangle to draw at `now`.
    pub(super) fn visible(&self, now: Instant) -> Rect {
        let Some(started) = self.started.filter(|_| self.animating(now)) else {
            return self.to;
        };
        let progress =
            now.saturating_duration_since(started).as_secs_f32() / ZOOM_ANIMATION.as_secs_f32();
        let eased = 1.0 - (1.0 - progress).powi(3);
        // Both corners move linearly, so a point that is fixed in `from` and
        // `to` also stays under the pointer in between.
        Rect::from_min_max(
            self.from.min + (self.to.min - self.from.min) * eased,
            pos2(
                lerp(self.from.max.x..=self.to.max.x, eased),
                lerp(self.from.max.y..=self.to.max.y, eased),
            ),
        )
    }

    /// Where a source position is on this monitor at 1x, or `None` elsewhere.
    pub(super) fn fraction_at_full_view(&self, source: Pos2) -> Option<Vec2> {
        self.bounds
            .contains(source)
            .then(|| (source - self.bounds.min) / self.bounds.size())
    }

    /// Zooms by whole steps while keeping the source pixel at `anchor` in place.
    pub(super) fn step(&mut self, steps: i32, anchor: Vec2, now: Instant) {
        let last = ZOOM_DRAW_FACTORS.len() - 1;
        let level = (self.level as i64 + i64::from(steps)).clamp(0, last as i64) as usize;
        self.set_level(level, anchor, now);
    }

    pub(super) fn zoom_to(&mut self, factor: u8, anchor: Vec2, now: Instant) {
        let level = ZOOM_DRAW_FACTORS
            .iter()
            .rposition(|candidate| *candidate <= factor)
            .unwrap_or(0);
        self.set_level(level, anchor, now);
    }

    fn set_level(&mut self, level: usize, anchor: Vec2, now: Instant) {
        if level == self.level {
            return;
        }
        let current = self.visible(now);
        let fixed = current.min + current.size() * anchor;
        self.level = level;
        let size = self.bounds.size() / f32::from(self.factor());
        self.from = current;
        self.to = self.inside_bounds(fixed - size * anchor, size);
        self.started = Some(now);
    }

    /// Moves the view until source position `source` is drawn at `anchor`.
    pub(super) fn pan_to(&mut self, source: Pos2, anchor: Vec2) {
        let size = self.to.size();
        self.to = self.inside_bounds(source - size * anchor, size);
        self.started = None;
    }

    /// Moves the view by a fraction of what it currently shows.
    pub(super) fn pan_by(&mut self, fraction: Vec2) {
        let size = self.to.size();
        self.pan_to(self.to.min + size * fraction, Vec2::ZERO);
    }

    fn inside_bounds(&self, min: Pos2, size: Vec2) -> Rect {
        let last = (self.bounds.max - size).max(self.bounds.min);
        Rect::from_min_size(min.clamp(self.bounds.min, last), size)
    }
}

/// Converts between source pixels and screen points for one drawn frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ViewMapping {
    pub image_rect: Rect,
    pub visible: Rect,
}

impl ViewMapping {
    pub(super) fn points_per_pixel(&self) -> f32 {
        self.image_rect.width() / self.visible.width()
    }

    pub(super) fn to_screen(self, source: Pos2) -> Pos2 {
        self.image_rect.min
            + (source - self.visible.min) / self.visible.size() * self.image_rect.size()
    }

    pub(super) fn to_source(self, position: Pos2) -> Pos2 {
        self.visible.min + self.visible.size() * self.fraction(position)
    }

    /// Where `position` is inside the image, from 0 to 1 on each axis.
    pub(super) fn fraction(&self, position: Pos2) -> Vec2 {
        ((position - self.image_rect.min) / self.image_rect.size()).clamp(Vec2::ZERO, Vec2::ONE)
    }

    /// The whole source pixels needed to cover the view, and where they go.
    pub(super) fn covering_region(&self) -> (CaptureRegion, Rect) {
        let left = self.visible.left().floor().max(0.0);
        let top = self.visible.top().floor().max(0.0);
        let right = self.visible.right().ceil().max(left + 1.0);
        let bottom = self.visible.bottom().ceil().max(top + 1.0);
        let region = CaptureRegion {
            x: left as u32,
            y: top as u32,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
        };
        let target = Rect::from_min_max(
            self.to_screen(pos2(left, top)),
            self.to_screen(pos2(right, bottom)),
        );
        (region, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT_MONITOR: CaptureRegion = CaptureRegion {
        x: 1920,
        y: 0,
        width: 2560,
        height: 1440,
    };

    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))
    }

    fn mapping(camera: &ZoomCamera, now: Instant) -> ViewMapping {
        ViewMapping {
            image_rect: screen(),
            visible: camera.visible(now),
        }
    }

    fn assert_close(actual: Pos2, expected: Pos2) {
        assert!(
            actual.distance(expected) < 0.05,
            "{actual:?} is not {expected:?}"
        );
    }

    #[test]
    fn zoom_keeps_the_pixel_under_the_pointer_during_the_whole_animation() {
        let start = Instant::now();
        let pointer = pos2(400.0, 300.0);
        let mut camera = ZoomCamera::new(RIGHT_MONITOR);
        let pixel = mapping(&camera, start).to_source(pointer);
        let anchor = mapping(&camera, start).fraction(pointer);
        camera.step(1, anchor, start);
        // A second notch arrives before the first animation is finished.
        camera.step(2, anchor, start + Duration::from_millis(40));
        assert_eq!(camera.factor(), 4);
        for elapsed in [40, 60, 90, 150, 200, 500] {
            let now = start + Duration::from_millis(elapsed);
            assert_close(mapping(&camera, now).to_source(pointer), pixel);
        }
        let settled = camera.visible(start + Duration::from_secs(1));
        assert_eq!(settled.size(), vec2(640.0, 360.0));
        assert!(!camera.animating(start + Duration::from_secs(1)));
    }

    #[test]
    fn view_never_leaves_its_own_monitor() {
        let now = Instant::now();
        let later = now + Duration::from_secs(1);
        let bounds = Rect::from_min_size(pos2(1920.0, 0.0), vec2(2560.0, 1440.0));
        let mut camera = ZoomCamera::new(RIGHT_MONITOR);
        camera.pan_by(vec2(-3.0, 5.0));
        assert_eq!(camera.visible(later), bounds, "nothing to pan at 1x");

        camera.zoom_to(16, vec2(1.0, 1.0), now);
        assert_eq!(camera.visible(later).max, bounds.max);
        assert!(!camera.can_zoom_in());
        camera.pan_by(vec2(-100.0, -100.0));
        assert_eq!(camera.visible(later).min, bounds.min);
        camera.pan_to(bounds.max, Vec2::ZERO);
        assert_eq!(camera.visible(later).max, bounds.max);

        camera.step(-100, vec2(0.5, 0.5), later);
        assert_eq!(camera.factor(), 1);
        assert_eq!(camera.visible(later + Duration::from_secs(1)), bounds);
    }

    #[test]
    fn desktop_positions_belong_to_one_monitor() {
        let camera = ZoomCamera::new(RIGHT_MONITOR);
        assert_eq!(
            camera.fraction_at_full_view(pos2(2560.5, 720.0)),
            Some(vec2(640.5 / 2560.0, 0.5))
        );
        assert_eq!(camera.fraction_at_full_view(pos2(1919.5, 720.0)), None);
    }

    #[test]
    fn dragging_keeps_the_grabbed_pixel_under_the_pointer() {
        let now = Instant::now();
        let mut camera = ZoomCamera::new(RIGHT_MONITOR);
        camera.zoom_to(4, vec2(0.5, 0.5), now);
        let later = now + Duration::from_secs(1);
        let grabbed = mapping(&camera, later).to_source(pos2(600.0, 300.0));
        let target = pos2(450.0, 410.0);
        camera.pan_to(grabbed, mapping(&camera, later).fraction(target));
        assert_close(mapping(&camera, later).to_source(target), grabbed);
    }

    #[test]
    fn mapping_round_trips_and_covers_partial_pixels() {
        let mapping = ViewMapping {
            image_rect: Rect::from_min_size(pos2(10.0, 20.0), vec2(800.0, 400.0)),
            visible: Rect::from_min_size(pos2(100.25, 50.5), vec2(200.0, 100.0)),
        };
        assert_eq!(mapping.points_per_pixel(), 4.0);
        let source = pos2(123.0, 77.0);
        assert_close(mapping.to_source(mapping.to_screen(source)), source);

        let (region, target) = mapping.covering_region();
        assert_eq!(
            region,
            CaptureRegion {
                x: 100,
                y: 50,
                width: 201,
                height: 101,
            }
        );
        assert!(target.contains_rect(mapping.image_rect));
        // Cropping must not change the size of a source pixel.
        assert!((target.width() / region.width as f32 - 4.0).abs() < 1e-3);
        assert!((target.height() / region.height as f32 - 4.0).abs() < 1e-3);
    }

    #[test]
    fn covering_region_stays_inside_the_capture() {
        let now = Instant::now();
        let mut camera = ZoomCamera::new(RIGHT_MONITOR);
        for (steps, anchor) in [
            (3, vec2(1.0, 1.0)),
            (2, vec2(0.3, 0.9)),
            (-1, vec2(1.0, 0.0)),
        ] {
            camera.step(steps, anchor, now);
            for elapsed in 0..20 {
                let now = now + Duration::from_millis(elapsed * 10);
                let (region, _) = mapping(&camera, now).covering_region();
                assert!(region.x >= RIGHT_MONITOR.x);
                assert!(region.x + region.width <= RIGHT_MONITOR.x + RIGHT_MONITOR.width);
                assert!(region.y + region.height <= RIGHT_MONITOR.height);
            }
        }
    }
}
