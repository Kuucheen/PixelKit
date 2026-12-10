use super::{
    OverlayPlan, OverlayView, PacedWheelTracker, TiledCaptureTexture, adjusted_zoom_level,
    close_overlay, configure_style,
    loupe::{
        Loupe, LoupePlacement, capture_image_rect, draw_loupe as draw_shared_loupe, point_position,
        screen_to_pixel,
    },
    overlay_options,
    zoom_window::{self, ZoomWindowLayout, ZoomWindowState},
};
use crate::{
    APP_NAME,
    capture::{CaptureBackend, CaptureFrame, CaptureRegion, capture_screen},
    config::{LoupeStyle, MAX_ZOOM_WINDOW_MAX_LEVEL, MIN_ZOOM_WINDOW_MAX_LEVEL, Settings},
    measurement::Point,
};
use eframe::egui::{self, Color32, FontId, Pos2, Rect};
use std::{path::Path, sync::Arc, time::Instant};

const FALLBACK_DPI: f32 = 96.0;

pub fn run_magnifier(image_path: Option<&Path>) -> anyhow::Result<()> {
    let settings = Settings::load_or_default();
    let frame = if let Some(path) = image_path {
        CaptureFrame::from_path(path, FALLBACK_DPI)?
    } else {
        capture_screen(settings.magnifier.interactive_portal, FALLBACK_DPI)?
    };
    let title = format!("Magnifier — {APP_NAME}");
    let overlay = OverlayPlan::new(&frame);
    let options = overlay_options(&title, &overlay);
    super::map_eframe(eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            configure_style(&cc.egui_ctx);
            Ok(Box::new(MagnifierApp::new(cc, settings, frame, overlay)))
        }),
    ))
}

struct MagnifierApp {
    settings: Settings,
    frame: Arc<CaptureFrame>,
    texture: TiledCaptureTexture,
    overlay: OverlayPlan,
    point: Point,
    last_pointer: Option<(egui::ViewportId, Pos2)>,
    keyboard_focus: bool,
    zoom_level: i32,
    zoom_window: Option<ZoomWindowState>,
    was_zoom_animating: bool,
    wheel: PacedWheelTracker,
}

impl MagnifierApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        settings: Settings,
        frame: CaptureFrame,
        overlay: OverlayPlan,
    ) -> Self {
        let root = overlay.root().region;
        let point = Point {
            x: root.x + root.width / 2,
            y: root.y + root.height / 2,
        };
        let texture = TiledCaptureTexture::load(&cc.egui_ctx, "pixelkit-magnifier-capture", &frame);
        let zoom_level = if settings.magnifier.style == LoupeStyle::ZoomWindow {
            0
        } else {
            i32::from(settings.magnifier.initial_zoom_level)
        };
        Self {
            settings,
            frame: Arc::new(frame),
            texture,
            overlay,
            point,
            last_pointer: None,
            keyboard_focus: false,
            zoom_level,
            zoom_window: None,
            was_zoom_animating: false,
            wheel: PacedWheelTracker::default(),
        }
    }

    fn is_zoom_window(&self) -> bool {
        self.settings.magnifier.style == LoupeStyle::ZoomWindow
    }

    fn zoom_window_layout(
        &self,
        viewport_id: egui::ViewportId,
        image_rect: Rect,
        now: Instant,
    ) -> Option<ZoomWindowLayout> {
        self.zoom_window
            .as_ref()
            .filter(|zoom| zoom.viewport_id == viewport_id)
            .map(|zoom| zoom.layout(image_rect, now))
    }

    fn handle_input(&mut self, ctx: &egui::Context, image_rect: Rect, region: CaptureRegion) {
        let now = Instant::now();
        let active_zoom = self.zoom_window_layout(ctx.viewport_id(), image_rect, now);
        let is_animating = active_zoom.is_some_and(|zoom| zoom.animating);
        let pointer = ctx.input(|input| input.pointer.hover_pos());
        if let Some(position) = pointer {
            let moved = self.last_pointer.is_none_or(|(viewport, last)| {
                viewport != ctx.viewport_id() || last.distance(position) > 0.25
            });
            let resizing = !self.keyboard_focus && (is_animating || self.was_zoom_animating);
            if moved || resizing {
                if moved {
                    self.keyboard_focus = false;
                }
                if let Some(point) = active_zoom
                    .and_then(|zoom| zoom.pixel_at_pointer(position))
                    .or_else(|| screen_to_pixel(region, position, image_rect))
                {
                    self.point = point;
                }
                self.last_pointer = Some((ctx.viewport_id(), position));
            }
        }
        self.was_zoom_animating = is_animating;

        let (left, right, up, down, shift, close) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowLeft),
                input.key_pressed(egui::Key::ArrowRight),
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::ArrowDown),
                input.modifiers.shift,
                input.key_pressed(egui::Key::Escape) || input.key_pressed(egui::Key::Backspace),
            )
        });
        let step = if shift { 10 } else { 1 };
        if left || right || up || down {
            self.keyboard_focus = true;
        }
        if left {
            self.point.x = self.point.x.saturating_sub(step);
        }
        if right {
            self.point.x = (self.point.x + step).min(self.frame.width - 1);
        }
        if up {
            self.point.y = self.point.y.saturating_sub(step);
        }
        if down {
            self.point.y = (self.point.y + step).min(self.frame.height - 1);
        }

        let zoom_steps = self.wheel.steps(ctx, now);
        if zoom_steps != 0 {
            if self.is_zoom_window() {
                let pixels_per_point = ctx.pixels_per_point();
                let maximum = self
                    .settings
                    .magnifier
                    .zoom_window_max_level
                    .clamp(MIN_ZOOM_WINDOW_MAX_LEVEL, MAX_ZOOM_WINDOW_MAX_LEVEL);
                let next_level = adjusted_zoom_level(self.zoom_level, zoom_steps, maximum);
                if next_level == 0 {
                    self.zoom_level = 0;
                    self.zoom_window = None;
                    if !self.keyboard_focus
                        && let Some(position) = pointer
                        && let Some(point) = screen_to_pixel(region, position, image_rect)
                    {
                        self.point = point;
                    }
                } else if self.zoom_level == 0
                    || self
                        .zoom_window
                        .as_ref()
                        .is_none_or(|zoom| zoom.viewport_id != ctx.viewport_id())
                {
                    let anchor_screen =
                        pointer.unwrap_or_else(|| point_position(region, self.point, image_rect));
                    let zoom = ZoomWindowState::open(
                        ctx.viewport_id(),
                        region,
                        self.point,
                        anchor_screen,
                        next_level,
                        image_rect,
                        pixels_per_point,
                        now,
                    );
                    if !self.keyboard_focus
                        && let Some(position) = pointer
                        && let Some(point) = zoom.layout(image_rect, now).pixel_at_pointer(position)
                    {
                        self.point = point;
                    }
                    self.zoom_window = Some(zoom);
                    self.zoom_level = next_level;
                } else if next_level != self.zoom_level {
                    if let Some(zoom) = &mut self.zoom_window {
                        zoom.set_level(next_level, image_rect, pixels_per_point, now);
                        ctx.request_repaint();
                    }
                    self.zoom_level = next_level;
                }
            } else {
                self.zoom_level = adjusted_zoom_level(
                    self.zoom_level,
                    zoom_steps,
                    self.settings.magnifier.maximum_zoom_level,
                )
                .max(1);
            }
        }

        if close {
            close_overlay(ctx);
        }
    }

    fn draw_loupe(&self, ctx: &egui::Context, image_rect: Rect, region: CaptureRegion) {
        let anchor = ctx
            .input(|input| input.pointer.hover_pos())
            .unwrap_or_else(|| point_position(region, self.point, image_rect));
        let tooltip = self.settings.magnifier.style == LoupeStyle::Tooltip;
        draw_shared_loupe(
            ctx,
            Loupe {
                frame: &self.frame,
                point: self.point,
                anchor,
                image_rect,
                zoom_level: self.zoom_level,
                cells: i32::from(self.settings.magnifier.grid_size),
                placement: if tooltip {
                    LoupePlacement::Tooltip
                } else {
                    LoupePlacement::Centered
                },
                details: None,
                layer_id: "magnifier-loupe",
            },
        );
    }

    fn render_view(&mut self, ctx: &egui::Context, view: OverlayView) {
        self.overlay.apply_view_geometry(ctx, view);
        if ctx.input(|input| input.viewport().close_requested()) {
            close_overlay(ctx);
            return;
        }
        if self.settings.magnifier.change_cursor {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::BLACK))
            .show(ctx, |ui| {
                let available = ui.max_rect();
                let image_rect = capture_image_rect(view.region, available);
                self.texture
                    .paint_region(ui.painter(), image_rect, view.region);
                self.handle_input(ctx, image_rect, view.region);

                let source = match self.frame.backend {
                    CaptureBackend::X11 => "direct X11 capture",
                    CaptureBackend::Portal => "Wayland portal snapshot",
                    CaptureBackend::File => "image preview",
                };
                let help = if self.is_zoom_window() {
                    let max_level = self
                        .settings
                        .magnifier
                        .zoom_window_max_level
                        .clamp(MIN_ZOOM_WINDOW_MAX_LEVEL, MAX_ZOOM_WINDOW_MAX_LEVEL);
                    let max_factor = zoom_window::zoom_window_factor(i32::from(max_level)) as u32;
                    if self.zoom_level == 0 {
                        format!(
                            "zoom window  •  scroll to zoom in (up to {max_factor}×)  •  Esc closes  •  {source}"
                        )
                    } else {
                        let current = zoom_window::zoom_window_factor(self.zoom_level) as u32;
                        format!(
                            "zoom window  •  {current}× / {max_factor}×  •  scroll out to release  •  Esc closes  •  {source}"
                        )
                    }
                } else {
                    let style = match self.settings.magnifier.style {
                        LoupeStyle::Centered => "centered on pointer",
                        LoupeStyle::Tooltip => "tooltip",
                        LoupeStyle::ZoomWindow => "zoom window",
                    };
                    format!(
                        "{style}  •  wheel zooms  •  Esc closes  •  zoom {}/{}  •  {}×{} grid  •  {source}",
                        self.zoom_level,
                        self.settings.magnifier.maximum_zoom_level,
                        self.settings.magnifier.grid_size,
                        self.settings.magnifier.grid_size,
                    )
                };
                ui.painter().rect_filled(
                    Rect::from_min_max(
                        Pos2::new(available.left() + 10.0, available.bottom() - 36.0),
                        Pos2::new(available.right() - 10.0, available.bottom() - 8.0),
                    ),
                    7.0,
                    Color32::from_black_alpha(205),
                );
                ui.painter().text(
                    Pos2::new(available.center().x, available.bottom() - 22.0),
                    egui::Align2::CENTER_CENTER,
                    help,
                    FontId::proportional(13.0),
                    Color32::WHITE,
                );
                if self.is_zoom_window() {
                    let now = Instant::now();
                    let pointer = ctx.input(|input| input.pointer.hover_pos());
                    if let Some(layout) = self.zoom_window_layout(ctx.viewport_id(), image_rect, now) {
                        if layout.animating {
                            ctx.request_repaint();
                        }
                        zoom_window::draw_zoom_window(
                            ctx,
                            &self.frame,
                            &self.texture,
                            layout,
                            self.point,
                            pointer,
                            self.keyboard_focus,
                        );
                    }
                } else if view.region.contains(self.point.x, self.point.y) {
                    self.draw_loupe(ctx, image_rect, view.region);
                }
            });
    }
}

impl eframe::App for MagnifierApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render_view(ctx, self.overlay.root());
        let children = self.overlay.children().to_vec();
        for view in children {
            let builder =
                self.overlay
                    .child_viewport(&format!("Magnifier — {APP_NAME}"), false, view);
            ctx.show_viewport_immediate(view.viewport_id, builder, |ctx, class| {
                if class != egui::ViewportClass::Embedded {
                    self.render_view(ctx, view);
                }
            });
        }
    }
}
