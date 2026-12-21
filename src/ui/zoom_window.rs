use super::{TiledCaptureTexture, color32, loupe::LoupeDetails};
use crate::{
    capture::{CaptureFrame, CaptureRegion},
    color::Rgb,
    config::MAX_ZOOM_WINDOW_MAX_LEVEL,
    measurement::Point,
};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::time::{Duration, Instant};

/// Base anchored patch size in logical points: 50×50 logical pts (scaled by
/// display DPI so HiDPI screens retain full native pixel resolution).
pub(super) const BASE_ZOOM_LOGICAL_SIZE: f32 = 50.0;
/// Maximum inner image side in logical points (matches PowerToys' 400×400 box at 8×).
const MAX_ZOOM_WINDOW_SIDE: f32 = 400.0;
/// Smooth resize transition duration between zoom levels.
const ZOOM_ANIMATION_DURATION: Duration = Duration::from_millis(200);
/// Minimum magnified pixel size (in physical screen pixels) at which the radial grid activates.
const GRID_MIN_PHYSICAL_CELL_SIZE: f32 = 4.0;
/// Radial grid radius: 0.04 of the 50 px base image (= 2 source pixels).
const GRID_RADIUS_CELLS: f32 = 0.04 * BASE_ZOOM_LOGICAL_SIZE;
/// Padding plus border thickness around the zoomed image.
const BORDER_PADDING: f32 = 4.0;
const EDGE_MARGIN: f32 = 4.0;

#[derive(Clone, Debug)]
pub(super) struct ZoomWindowState {
    pub viewport_id: egui::ViewportId,
    base_patch: CaptureRegion,
    anchor_point: Point,
    anchor_screen: Pos2,
    pixels_per_point: f32,
    level: i32,
    anim_from_size: Vec2,
    anim_to_size: Vec2,
    anim_start: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ZoomWindowLayout {
    pub patch: CaptureRegion,
    pub zoom_image_rect: Rect,
    pub box_rect: Rect,
    pub cell_size: Vec2,
    pub pixels_per_point: f32,
    pub animating: bool,
}

impl ZoomWindowState {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn open(
        viewport_id: egui::ViewportId,
        region: CaptureRegion,
        anchor_point: Point,
        anchor_screen: Pos2,
        level: i32,
        image_rect: Rect,
        pixels_per_point: f32,
        now: Instant,
    ) -> Self {
        let pixels_per_point = normalized_pixels_per_point(pixels_per_point);
        let level = level.clamp(1, i32::from(MAX_ZOOM_WINDOW_MAX_LEVEL));
        let base_patch = anchor_patch_region(region, anchor_point, pixels_per_point);
        let (_, target_size) = target_patch_and_size(
            base_patch,
            anchor_point,
            level,
            image_rect,
            pixels_per_point,
        );
        // Skip resize animation when opening from level 0.
        Self {
            viewport_id,
            base_patch,
            anchor_point,
            anchor_screen,
            pixels_per_point,
            level,
            anim_from_size: target_size,
            anim_to_size: target_size,
            anim_start: now,
        }
    }

    pub(super) fn set_level(
        &mut self,
        level: i32,
        image_rect: Rect,
        pixels_per_point: f32,
        now: Instant,
    ) {
        let pixels_per_point = normalized_pixels_per_point(pixels_per_point);
        let level = level.clamp(1, i32::from(MAX_ZOOM_WINDOW_MAX_LEVEL));
        let current_size = self.current_size(now).0;
        let (_, target_size) = target_patch_and_size(
            self.base_patch,
            self.anchor_point,
            level,
            image_rect,
            pixels_per_point,
        );
        self.pixels_per_point = pixels_per_point;
        self.level = level;
        self.anim_from_size = current_size;
        self.anim_to_size = target_size;
        self.anim_start = now;
    }

    fn current_size(&self, now: Instant) -> (Vec2, bool) {
        let elapsed = now.saturating_duration_since(self.anim_start).as_secs_f32();
        let (w, anim_w) = eased_zoom_extent(self.anim_from_size.x, self.anim_to_size.x, elapsed);
        let (h, anim_h) = eased_zoom_extent(self.anim_from_size.y, self.anim_to_size.y, elapsed);
        (Vec2::new(w, h), anim_w || anim_h)
    }

    pub(super) fn layout(&self, image_rect: Rect, now: Instant) -> ZoomWindowLayout {
        let (patch, target_size) = target_patch_and_size(
            self.base_patch,
            self.anchor_point,
            self.level,
            image_rect,
            self.pixels_per_point,
        );
        let (animated_size, animating) = self.current_size(now);
        let max_inner = max_zoom_inner_size(image_rect);
        let chosen = if animating {
            animated_size
        } else {
            target_size
        };
        let size = Vec2::new(
            chosen.x.clamp(1.0, max_inner.x),
            chosen.y.clamp(1.0, max_inner.y),
        );
        let zoom_image_rect = centered_zoom_rect(self.anchor_screen, image_rect, size);
        let box_rect = zoom_image_rect.expand(BORDER_PADDING);
        let cell_size = Vec2::new(
            zoom_image_rect.width() / patch.width as f32,
            zoom_image_rect.height() / patch.height as f32,
        );
        ZoomWindowLayout {
            patch,
            zoom_image_rect,
            box_rect,
            cell_size,
            pixels_per_point: self.pixels_per_point,
            animating,
        }
    }
}

impl ZoomWindowLayout {
    pub(super) fn pixel_at_pointer(&self, position: Pos2) -> Option<Point> {
        if !self.box_rect.contains(position) {
            return None;
        }
        let rx = ((position.x - self.zoom_image_rect.left()) / self.zoom_image_rect.width())
            .clamp(0.0, 1.0);
        let ry = ((position.y - self.zoom_image_rect.top()) / self.zoom_image_rect.height())
            .clamp(0.0, 1.0);
        let x = (rx * self.patch.width as f32).floor() as u32;
        let y = (ry * self.patch.height as f32).floor() as u32;
        Some(Point {
            x: self.patch.x + x.min(self.patch.width - 1),
            y: self.patch.y + y.min(self.patch.height - 1),
        })
    }

    pub(super) fn cell_rect(&self, point: Point) -> Option<Rect> {
        if !self.patch.contains(point.x, point.y) {
            return None;
        }
        let gx = (point.x - self.patch.x) as f32;
        let gy = (point.y - self.patch.y) as f32;
        Some(Rect::from_min_size(
            Pos2::new(
                self.zoom_image_rect.left() + gx * self.cell_size.x,
                self.zoom_image_rect.top() + gy * self.cell_size.y,
            ),
            self.cell_size,
        ))
    }
}

fn normalized_pixels_per_point(pixels_per_point: f32) -> f32 {
    if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point.max(1.0)
    } else {
        1.0
    }
}

/// Physical pixel magnification per zoom level:
/// levels 1..=4 match PowerToys (`1×`, `2×`, `4×`, `8×`); optional levels 5..=6 add `12×` and `16×`.
pub(super) fn zoom_window_factor(level: i32) -> f32 {
    match level.clamp(1, i32::from(MAX_ZOOM_WINDOW_MAX_LEVEL)) {
        1 => 1.0,
        2 => 2.0,
        3 => 4.0,
        4 => 8.0,
        5 => 12.0,
        _ => 16.0,
    }
}

pub(super) fn zoom_window_level_label(level: u8) -> &'static str {
    match level {
        2 => "2×",
        3 => "4×",
        4 => "8× (default)",
        5 => "12×",
        _ => "16×",
    }
}

pub(super) fn anchor_patch_region(
    region: CaptureRegion,
    anchor: Point,
    pixels_per_point: f32,
) -> CaptureRegion {
    let target_side = (BASE_ZOOM_LOGICAL_SIZE * normalized_pixels_per_point(pixels_per_point))
        .round()
        .max(1.0) as u32;
    let width = region.width.clamp(1, target_side);
    let height = region.height.clamp(1, target_side);
    let max_x = region.x.saturating_add(region.width - width);
    let max_y = region.y.saturating_add(region.height - height);
    let x = anchor.x.saturating_sub(width / 2).clamp(region.x, max_x);
    let y = anchor.y.saturating_sub(height / 2).clamp(region.y, max_y);
    CaptureRegion {
        x,
        y,
        width,
        height,
    }
}

fn max_zoom_inner_size(image_rect: Rect) -> Vec2 {
    let pad = (BORDER_PADDING + EDGE_MARGIN) * 2.0;
    Vec2::new(
        (image_rect.width() - pad).clamp(1.0, MAX_ZOOM_WINDOW_SIDE),
        (image_rect.height() - pad).clamp(1.0, MAX_ZOOM_WINDOW_SIDE),
    )
}

fn target_patch_and_size(
    base_patch: CaptureRegion,
    anchor: Point,
    level: i32,
    image_rect: Rect,
    pixels_per_point: f32,
) -> (CaptureRegion, Vec2) {
    let cell_logical = zoom_window_factor(level) / normalized_pixels_per_point(pixels_per_point);
    let max_inner = max_zoom_inner_size(image_rect);
    let visible_w = ((max_inner.x / cell_logical).floor() as u32).clamp(1, base_patch.width);
    let visible_h = ((max_inner.y / cell_logical).floor() as u32).clamp(1, base_patch.height);
    let patch = if visible_w == base_patch.width && visible_h == base_patch.height {
        base_patch
    } else {
        let max_x = base_patch.x + base_patch.width - visible_w;
        let max_y = base_patch.y + base_patch.height - visible_h;
        CaptureRegion {
            x: anchor
                .x
                .saturating_sub(visible_w / 2)
                .clamp(base_patch.x, max_x),
            y: anchor
                .y
                .saturating_sub(visible_h / 2)
                .clamp(base_patch.y, max_y),
            width: visible_w,
            height: visible_h,
        }
    };
    (
        patch,
        Vec2::new(
            patch.width as f32 * cell_logical,
            patch.height as f32 * cell_logical,
        ),
    )
}

fn centered_zoom_rect(anchor_screen: Pos2, image_rect: Rect, size: Vec2) -> Rect {
    let margin = BORDER_PADDING + EDGE_MARGIN;
    let min_x = image_rect.left() + margin;
    let max_x = (image_rect.right() - margin - size.x).max(min_x);
    let min_y = image_rect.top() + margin;
    let max_y = (image_rect.bottom() - margin - size.y).max(min_y);
    let left = (anchor_screen.x - size.x * 0.5).clamp(min_x, max_x);
    let top = (anchor_screen.y - size.y * 0.5).clamp(min_y, max_y);
    Rect::from_min_size(Pos2::new(left, top), size)
}

fn eased_zoom_extent(from: f32, to: f32, elapsed_secs: f32) -> (f32, bool) {
    let duration = ZOOM_ANIMATION_DURATION.as_secs_f32();
    if (to - from).abs() < 0.05 || elapsed_secs >= duration {
        return (to, false);
    }
    let t = (elapsed_secs / duration).clamp(0.0, 1.0);
    let eased = if to > from {
        // SineEase EaseOut when expanding.
        (t * std::f32::consts::FRAC_PI_2).sin()
    } else {
        // QuadraticEase EaseIn when shrinking.
        t * t
    };
    (from + (to - from) * eased, true)
}

fn is_bright_pixel(color: Rgb) -> bool {
    // Matches r > 0.8 && g > 0.8 && b > 0.8 (0.8 * 255 = 204.0).
    color.r > 204 && color.g > 204 && color.b > 204
}

pub(super) fn draw_zoom_window(
    ctx: &egui::Context,
    frame: &CaptureFrame,
    texture: &TiledCaptureTexture,
    layout: ZoomWindowLayout,
    selected_point: Point,
    hover_pos: Option<Pos2>,
    keyboard_focus: bool,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("picker-zoom-window"),
    ));
    painter.rect_filled(layout.box_rect, 7.0, Color32::from_rgb(32, 32, 32));
    painter.rect_stroke(
        layout.box_rect,
        7.0,
        Stroke::new(1.0_f32, Color32::from_white_alpha(95)),
        StrokeKind::Outside,
    );
    painter.rect_stroke(
        layout.box_rect.expand(1.0),
        8.0,
        Stroke::new(1.0_f32, Color32::from_black_alpha(120)),
        StrokeKind::Outside,
    );

    texture.paint_region(&painter, layout.zoom_image_rect, layout.patch);

    let Some(selected_rect) = layout.cell_rect(selected_point) else {
        return;
    };

    let physical_cell = layout.cell_size.min_elem() * layout.pixels_per_point;
    let stroke_width = (1.0 / layout.pixels_per_point).max(0.5);
    if physical_cell >= GRID_MIN_PHYSICAL_CELL_SIZE {
        let grid_center = hover_pos
            .filter(|pos| layout.zoom_image_rect.contains(*pos) && selected_rect.contains(*pos))
            .unwrap_or_else(|| selected_rect.center());
        draw_radial_pixel_grid(
            &painter,
            frame,
            layout,
            selected_point,
            grid_center,
            stroke_width,
        );
        let selected_color = frame
            .pixel_checked(selected_point.x, selected_point.y)
            .unwrap_or_default();
        let border_color = if is_bright_pixel(selected_color) {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        painter.rect_stroke(
            selected_rect,
            0.0,
            Stroke::new(stroke_width, border_color),
            StrokeKind::Outside,
        );
    } else if keyboard_focus {
        let selected_color = frame
            .pixel_checked(selected_point.x, selected_point.y)
            .unwrap_or_default();
        let border_color = if is_bright_pixel(selected_color) {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        painter.rect_stroke(
            selected_rect,
            0.0,
            Stroke::new(stroke_width, border_color),
            StrokeKind::Outside,
        );
    }
}

fn draw_radial_pixel_grid(
    painter: &egui::Painter,
    frame: &CaptureFrame,
    layout: ZoomWindowLayout,
    selected_point: Point,
    grid_center: Pos2,
    stroke_width: f32,
) {
    let clipped = painter.with_clip_rect(layout.zoom_image_rect);
    let gx = (selected_point.x - layout.patch.x) as i32;
    let gy = (selected_point.y - layout.patch.y) as i32;
    let cell_w = layout.cell_size.x;
    let cell_h = layout.cell_size.y;
    let span = GRID_RADIUS_CELLS.ceil() as i32 + 1;
    let sub_steps = 4_usize;

    let min_col = (gx - span).max(1);
    let max_col = (gx + span + 1).min(layout.patch.width as i32 - 1);
    let min_row_cell = (gy - span).max(0);
    let max_row_cell = (gy + span).min(layout.patch.height as i32 - 1);

    for col in min_col..=max_col {
        let x = layout.zoom_image_rect.left() + col as f32 * cell_w;
        for row in min_row_cell..=max_row_cell {
            if (col == gx || col == gx + 1) && row == gy {
                continue;
            }
            let pixel = frame
                .pixel_checked(layout.patch.x + col as u32, layout.patch.y + row as u32)
                .unwrap_or_default();
            let bright = is_bright_pixel(pixel);
            let y0 = layout.zoom_image_rect.top() + row as f32 * cell_h;
            let step = cell_h / sub_steps as f32;
            for sub in 0..sub_steps {
                let sy0 = y0 + sub as f32 * step;
                let sy1 = sy0 + step;
                let mid = Pos2::new(x, (sy0 + sy1) * 0.5);
                if let Some(color) = radial_grid_color(mid, grid_center, cell_w, cell_h, bright) {
                    clipped.line_segment(
                        [Pos2::new(x, sy0), Pos2::new(x, sy1)],
                        Stroke::new(stroke_width, color),
                    );
                }
            }
        }
    }

    let min_row = (gy - span).max(1);
    let max_row = (gy + span + 1).min(layout.patch.height as i32 - 1);
    let min_col_cell = (gx - span).max(0);
    let max_col_cell = (gx + span).min(layout.patch.width as i32 - 1);

    for row in min_row..=max_row {
        let y = layout.zoom_image_rect.top() + row as f32 * cell_h;
        for col in min_col_cell..=max_col_cell {
            if (row == gy || row == gy + 1) && col == gx {
                continue;
            }
            let pixel = frame
                .pixel_checked(layout.patch.x + col as u32, layout.patch.y + row as u32)
                .unwrap_or_default();
            let bright = is_bright_pixel(pixel);
            let x0 = layout.zoom_image_rect.left() + col as f32 * cell_w;
            let step = cell_w / sub_steps as f32;
            for sub in 0..sub_steps {
                let sx0 = x0 + sub as f32 * step;
                let sx1 = sx0 + step;
                let mid = Pos2::new((sx0 + sx1) * 0.5, y);
                if let Some(color) = radial_grid_color(mid, grid_center, cell_w, cell_h, bright) {
                    clipped.line_segment(
                        [Pos2::new(sx0, y), Pos2::new(sx1, y)],
                        Stroke::new(stroke_width, color),
                    );
                }
            }
        }
    }
}

fn radial_grid_color(
    point: Pos2,
    center: Pos2,
    cell_w: f32,
    cell_h: f32,
    bright_pixel: bool,
) -> Option<Color32> {
    let dx = (point.x - center.x) / cell_w;
    let dy = (point.y - center.y) / cell_h;
    let distance = (dx * dx + dy * dy).sqrt();
    if distance >= GRID_RADIUS_CELLS {
        return None;
    }
    let alpha = ((1.0 - distance / GRID_RADIUS_CELLS) * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8;
    if alpha == 0 {
        return None;
    }
    Some(if bright_pixel {
        Color32::from_black_alpha(alpha)
    } else {
        Color32::from_white_alpha(alpha)
    })
}

pub(super) fn draw_color_tooltip(
    ctx: &egui::Context,
    color: Rgb,
    anchor: Pos2,
    image_rect: Rect,
    details: LoupeDetails<'_>,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("picker-zoom-tooltip"),
    ));
    let value_font = FontId::monospace(15.0);
    let name_font = FontId::proportional(13.0);

    let value_galley = details
        .value
        .map(|value| painter.layout_no_wrap(value.to_owned(), value_font.clone(), Color32::WHITE));
    let name_galley = details.name.map(|name| {
        let color = if details.value.is_some() {
            Color32::LIGHT_GRAY
        } else {
            Color32::WHITE
        };
        painter.layout_no_wrap(name.to_owned(), name_font.clone(), color)
    });

    let line_count = usize::from(value_galley.is_some()) + usize::from(name_galley.is_some());
    let swatch_side = if line_count == 2 { 48.0 } else { 36.0 };
    let padding = 5.0;
    let text_gap = 10.0;
    let right_padding = 10.0;
    let text_width = value_galley
        .as_ref()
        .map_or(0.0, |galley| galley.size().x)
        .max(name_galley.as_ref().map_or(0.0, |galley| galley.size().x));

    let box_width = if line_count == 0 {
        swatch_side + padding * 2.0
    } else {
        padding + swatch_side + text_gap + text_width + right_padding
    };
    let box_height = swatch_side + padding * 2.0;
    let origin = tooltip_origin(anchor, image_rect, Vec2::new(box_width, box_height));
    let box_rect = Rect::from_min_size(origin, Vec2::new(box_width, box_height));

    painter.rect_filled(box_rect, 8.0, Color32::from_black_alpha(230));
    painter.rect_stroke(
        box_rect,
        8.0,
        Stroke::new(1.0_f32, Color32::from_white_alpha(80)),
        StrokeKind::Outside,
    );

    let swatch_rect = Rect::from_min_size(
        box_rect.min + Vec2::splat(padding),
        Vec2::splat(swatch_side),
    );
    painter.rect_filled(swatch_rect, 5.0, color32(color));
    painter.rect_stroke(
        swatch_rect,
        5.0,
        Stroke::new(1.0_f32, Color32::from_black_alpha(130)),
        StrokeKind::Inside,
    );
    painter.rect_stroke(
        swatch_rect,
        5.0,
        Stroke::new(1.0_f32, Color32::from_white_alpha(105)),
        StrokeKind::Outside,
    );

    let text_x = swatch_rect.right() + text_gap;
    match (value_galley, name_galley) {
        (Some(value), Some(name)) => {
            let line_gap = 3.0;
            let total_h = value.size().y + line_gap + name.size().y;
            let start_y = box_rect.center().y - total_h * 0.5;
            if details.name_above_value {
                let value_y = start_y + name.size().y + line_gap;
                painter.galley(Pos2::new(text_x, start_y), name, Color32::LIGHT_GRAY);
                painter.galley(Pos2::new(text_x, value_y), value, Color32::WHITE);
            } else {
                let name_y = start_y + value.size().y + line_gap;
                painter.galley(Pos2::new(text_x, start_y), value, Color32::WHITE);
                painter.galley(Pos2::new(text_x, name_y), name, Color32::LIGHT_GRAY);
            }
        }
        (Some(value), None) => {
            let y = box_rect.center().y - value.size().y * 0.5;
            painter.galley(Pos2::new(text_x, y), value, Color32::WHITE);
        }
        (None, Some(name)) => {
            let y = box_rect.center().y - name.size().y * 0.5;
            painter.galley(Pos2::new(text_x, y), name, Color32::WHITE);
        }
        (None, None) => {}
    }
}

fn tooltip_origin(anchor: Pos2, image_rect: Rect, size: Vec2) -> Pos2 {
    let offset = Vec2::new(16.0, 18.0);
    let mut origin = anchor + offset;
    if origin.x + size.x + 8.0 > image_rect.right() {
        origin.x = anchor.x - size.x - offset.x;
    }
    if origin.y + size.y + 8.0 > image_rect.bottom() {
        origin.y = anchor.y - size.y - offset.y;
    }
    let min = image_rect.min + Vec2::splat(8.0);
    let max = Pos2::new(
        (image_rect.right() - size.x - 8.0).max(min.x),
        (image_rect.bottom() - size.y - 8.0).max(min.y),
    );
    Pos2::new(origin.x.clamp(min.x, max.x), origin.y.clamp(min.y, max.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_factors_are_strictly_increasing_across_valid_levels() {
        assert_eq!(zoom_window_factor(1), 1.0);
        assert_eq!(zoom_window_factor(2), 2.0);
        assert_eq!(zoom_window_factor(3), 4.0);
        assert_eq!(zoom_window_factor(4), 8.0);
        assert_eq!(zoom_window_factor(5), 12.0);
        assert_eq!(zoom_window_factor(6), 16.0);
        for level in 2..=i32::from(MAX_ZOOM_WINDOW_MAX_LEVEL) {
            assert!(zoom_window_factor(level) > zoom_window_factor(level - 1));
        }
    }

    #[test]
    fn anchor_patch_scales_with_display_dpi_and_clamps_to_region() {
        let region = CaptureRegion {
            x: 100,
            y: 200,
            width: 1920,
            height: 1080,
        };
        assert_eq!(
            anchor_patch_region(region, Point { x: 500, y: 600 }, 1.0),
            CaptureRegion {
                x: 475,
                y: 575,
                width: 50,
                height: 50,
            }
        );
        // On a 2× HiDPI display, a 50×50 logical area captures 100×100 full-res pixels.
        assert_eq!(
            anchor_patch_region(region, Point { x: 500, y: 600 }, 2.0),
            CaptureRegion {
                x: 450,
                y: 550,
                width: 100,
                height: 100,
            }
        );
        assert_eq!(
            anchor_patch_region(region, Point { x: 102, y: 204 }, 1.0),
            CaptureRegion {
                x: 100,
                y: 200,
                width: 50,
                height: 50,
            }
        );
        assert_eq!(
            anchor_patch_region(region, Point { x: 2019, y: 1279 }, 1.0),
            CaptureRegion {
                x: 1970,
                y: 1230,
                width: 50,
                height: 50,
            }
        );
    }

    #[test]
    fn anchor_patch_handles_images_smaller_than_50px() {
        let region = CaptureRegion {
            x: 0,
            y: 0,
            width: 20,
            height: 12,
        };
        assert_eq!(
            anchor_patch_region(region, Point { x: 10, y: 6 }, 1.0),
            CaptureRegion {
                x: 0,
                y: 0,
                width: 20,
                height: 12,
            }
        );
    }

    #[test]
    fn zoom_layout_maps_pointer_to_exact_magnified_pixels() {
        let region = CaptureRegion {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let image_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let now = Instant::now();
        let state = ZoomWindowState::open(
            egui::ViewportId::ROOT,
            region,
            Point { x: 500, y: 400 },
            Pos2::new(500.0, 400.0),
            4,
            image_rect,
            1.0,
            now,
        );
        let layout = state.layout(image_rect, now);
        assert_eq!(layout.zoom_image_rect.width(), 400.0);
        assert_eq!(layout.zoom_image_rect.height(), 400.0);
        assert_eq!(layout.zoom_image_rect.center(), Pos2::new(500.0, 400.0));
        assert_eq!(layout.cell_size, Vec2::splat(8.0));

        // Top-left cell of the 50×50 patch is (475, 375).
        assert_eq!(
            layout.pixel_at_pointer(layout.zoom_image_rect.min + Vec2::new(1.0, 1.0)),
            Some(Point { x: 475, y: 375 })
        );
        // Next cell to the right is (476, 375).
        assert_eq!(
            layout.pixel_at_pointer(layout.zoom_image_rect.min + Vec2::new(8.5, 1.0)),
            Some(Point { x: 476, y: 375 })
        );
        // Bottom-right cell is (524, 424).
        assert_eq!(
            layout.pixel_at_pointer(layout.zoom_image_rect.max - Vec2::new(1.0, 1.0)),
            Some(Point { x: 524, y: 424 })
        );
        // Outside the zoom box returns None so normal screen picking applies.
        assert_eq!(layout.pixel_at_pointer(Pos2::new(10.0, 10.0)), None);
    }

    #[test]
    fn hidpi_zoom_preserves_high_res_100x100_patch_at_true_8x_magnification() {
        let region = CaptureRegion {
            x: 0,
            y: 0,
            width: 2880,
            height: 1800,
        };
        let image_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0));
        let now = Instant::now();
        let state = ZoomWindowState::open(
            egui::ViewportId::ROOT,
            region,
            Point { x: 1440, y: 900 },
            Pos2::new(720.0, 450.0),
            4,
            image_rect,
            2.0,
            now,
        );
        let layout = state.layout(image_rect, now);
        assert_eq!(layout.patch.width, 100);
        assert_eq!(layout.patch.height, 100);
        assert_eq!(layout.zoom_image_rect.size(), Vec2::splat(400.0));
        // 4.0 logical pts * 2.0 pixels_per_point = exact 8.0 physical screen pixels per source pixel.
        assert_eq!(layout.cell_size, Vec2::splat(4.0));
        assert_eq!(layout.cell_size.x * layout.pixels_per_point, 8.0);
    }

    #[test]
    fn zoom_window_clamps_inside_viewport_near_edges() {
        let image_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 800.0));
        let rect = centered_zoom_rect(Pos2::new(5.0, 5.0), image_rect, Vec2::splat(400.0));
        assert_eq!(rect.min, Pos2::new(8.0, 8.0));
        assert_eq!(rect.size(), Vec2::splat(400.0));
    }

    #[test]
    fn resize_animation_eases_growing_and_shrinking_and_finishes() {
        let (mid_grow, anim) = eased_zoom_extent(100.0, 200.0, 0.1);
        assert!(anim);
        assert!(mid_grow > 150.0 && mid_grow < 200.0);

        let (mid_shrink, anim) = eased_zoom_extent(200.0, 100.0, 0.1);
        assert!(anim);
        assert!(mid_shrink > 150.0 && mid_shrink < 200.0);

        let (done, anim) = eased_zoom_extent(100.0, 200.0, 0.25);
        assert!(!anim);
        assert_eq!(done, 200.0);
    }

    #[test]
    fn radial_grid_fades_within_two_cells_and_flips_contrast_on_bright_pixels() {
        let center = Pos2::new(100.0, 100.0);
        let dark_near = radial_grid_color(Pos2::new(100.0, 100.0), center, 8.0, 8.0, false);
        assert_eq!(dark_near, Some(Color32::from_white_alpha(255)));

        let bright_mid = radial_grid_color(Pos2::new(108.0, 100.0), center, 8.0, 8.0, true);
        assert_eq!(bright_mid, Some(Color32::from_black_alpha(128)));

        let outside = radial_grid_color(Pos2::new(116.0, 100.0), center, 8.0, 8.0, false);
        assert_eq!(outside, None);
    }

    #[test]
    fn tooltip_flips_away_from_bottom_right_edge() {
        let image_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(500.0, 400.0));
        let origin = tooltip_origin(Pos2::new(490.0, 390.0), image_rect, Vec2::new(140.0, 46.0));
        assert!(origin.x + 140.0 <= image_rect.right() - 8.0);
        assert!(origin.y + 46.0 <= image_rect.bottom() - 8.0);
    }

    #[test]
    fn wide_capture_patch_maps_cleanly_across_2048px_tile_seam_and_border() {
        let region = CaptureRegion {
            x: 1920,
            y: 120,
            width: 2560,
            height: 1440,
        };
        let image_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let now = Instant::now();
        let anchor = Point { x: 2048, y: 800 };
        let state = ZoomWindowState::open(
            egui::ViewportId::ROOT,
            region,
            anchor,
            Pos2::new(64.0, 340.0),
            4,
            image_rect,
            1.0,
            now,
        );
        let layout = state.layout(image_rect, now);
        assert_eq!(layout.patch.x, 2023);
        assert_eq!(layout.patch.width, 50);

        for x in [2047_u32, 2048, 2049] {
            let point = Point { x, y: 800 };
            let rect = layout.cell_rect(point).expect("point must lie in patch");
            assert_eq!(layout.pixel_at_pointer(rect.center()), Some(point));
        }

        let on_left_border = Pos2::new(
            layout.zoom_image_rect.left() - 2.0,
            layout.zoom_image_rect.top() + 2.0,
        );
        assert_eq!(
            layout.pixel_at_pointer(on_left_border),
            Some(Point {
                x: layout.patch.x,
                y: layout.patch.y,
            })
        );
    }

    #[test]
    fn maximum_level_never_exceeds_400px_window_cap() {
        let region = CaptureRegion {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let image_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let now = Instant::now();
        let state = ZoomWindowState::open(
            egui::ViewportId::ROOT,
            region,
            Point { x: 960, y: 540 },
            Pos2::new(960.0, 540.0),
            i32::from(MAX_ZOOM_WINDOW_MAX_LEVEL),
            image_rect,
            1.0,
            now,
        );
        let layout = state.layout(image_rect, now);
        assert!(layout.zoom_image_rect.width() <= MAX_ZOOM_WINDOW_SIDE);
        assert!(layout.zoom_image_rect.height() <= MAX_ZOOM_WINDOW_SIDE);
        assert!(image_rect.contains_rect(layout.box_rect));
        assert!(layout.patch.contains(960, 540));
    }
}
