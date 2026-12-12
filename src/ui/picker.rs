use super::{
    OverlayPlan, OverlayView, PacedWheelTracker, TiledCaptureTexture, adjusted_zoom_level,
    clipboard::spawn_clipboard_helper,
    close_overlay, configure_style,
    loupe::{
        Loupe, LoupeDetails, LoupePlacement, capture_image_rect, draw_loupe as draw_shared_loupe,
        point_position, screen_to_pixel,
    },
    overlay_options, spawn_editor,
    zoom_window::{self, ZoomWindowLayout, ZoomWindowState},
};
use crate::{
    APP_NAME,
    capture::{CaptureBackend, CaptureFrame, CaptureRegion, capture_screen},
    color::{Rgb, format_template},
    config::{
        ActivationAction, ClickAction, ColorNamePosition, History, LoupeStyle,
        MAX_ZOOM_WINDOW_MAX_LEVEL, MIN_ZOOM_WINDOW_MAX_LEVEL, STANDARD_PICKER_MAX_ZOOM_LEVEL,
        Settings,
    },
    measurement::Point,
};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke};
use std::{
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

pub fn run_picker(image_path: Option<&Path>) -> anyhow::Result<()> {
    let settings = Settings::load_or_default();
    if settings.picker.activation_action == ActivationAction::Editor && image_path.is_none() {
        return super::run_editor(None, None, false);
    }
    let frame = if let Some(path) = image_path {
        CaptureFrame::from_path(path, settings.ruler.fallback_dpi)?
    } else {
        capture_screen(
            settings.picker.interactive_portal,
            settings.ruler.fallback_dpi,
        )?
    };
    let title = format!("Color Picker — {APP_NAME}");
    let overlay = OverlayPlan::new(&frame);
    let options = overlay_options(&title, &overlay);
    super::map_eframe(eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            configure_style(&cc.egui_ctx);
            Ok(Box::new(PickerApp::new(cc, settings, frame, overlay)))
        }),
    ))
}

struct PendingPick {
    text: String,
    editor: Option<Rgb>,
    helper: Option<(mpsc::Receiver<()>, Instant)>,
}

impl PendingPick {
    fn ready(&mut self, now: Instant) -> bool {
        let (receiver, started) = self.helper.get_or_insert_with(|| {
            (
                spawn_clipboard_helper(std::mem::take(&mut self.text), Duration::ZERO),
                now,
            )
        });
        let elapsed = now.duration_since(*started);
        match receiver.try_recv() {
            Ok(()) => true,
            // No data-control or XWayland. Keep keyboard focus while egui's
            // asynchronous clipboard worker serves the compositor's request.
            Err(mpsc::TryRecvError::Disconnected) => elapsed >= Duration::from_millis(150),
            Err(mpsc::TryRecvError::Empty) => elapsed >= Duration::from_secs(2),
        }
    }
}

struct PickerApp {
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
    /// The mouse button pressed inside the picker, so a pick happens on its
    /// release even when the press was long or the pointer drifted.
    pressed_button: Option<egui::PointerButton>,
    pending_clipboard: Option<PendingPick>,
    completed: bool,
}

impl PickerApp {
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
        let texture = TiledCaptureTexture::load(&cc.egui_ctx, "pixelkit-screen-capture", &frame);
        let zoom_level = if settings.picker.loupe_style == LoupeStyle::ZoomWindow {
            0
        } else {
            2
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
            pressed_button: None,
            pending_clipboard: None,
            completed: false,
        }
    }

    fn is_zoom_window(&self) -> bool {
        self.settings.picker.loupe_style == LoupeStyle::ZoomWindow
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

    fn selected_color(&self) -> Rgb {
        self.frame
            .pixel_checked(self.point.x, self.point.y)
            .unwrap_or_default()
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
        let released = self.released_button(ctx);
        let primary = released == Some(egui::PointerButton::Primary);
        let middle = released == Some(egui::PointerButton::Middle);
        let secondary = released == Some(egui::PointerButton::Secondary);
        let (left, right, up, down, enter, space, escape, backspace, shift) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowLeft),
                input.key_pressed(egui::Key::ArrowRight),
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::ArrowDown),
                input.key_pressed(egui::Key::Enter),
                input.key_pressed(egui::Key::Space),
                input.key_pressed(egui::Key::Escape),
                input.key_pressed(egui::Key::Backspace),
                input.modifiers.shift,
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
                    .picker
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
                let maximum = if self.settings.picker.use_standard_zoom_range {
                    STANDARD_PICKER_MAX_ZOOM_LEVEL
                } else {
                    self.settings.picker.maximum_zoom_level
                };
                self.zoom_level = adjusted_zoom_level(self.zoom_level, zoom_steps, maximum);
            }
        }
        if escape || backspace {
            self.finish(ctx, ClickAction::Close);
        } else if enter || space || primary {
            self.finish(ctx, self.settings.picker.primary_click);
        } else if middle {
            self.finish(ctx, self.settings.picker.middle_click);
        } else if secondary {
            self.finish(ctx, self.settings.picker.secondary_click);
        }
    }

    /// egui's `button_clicked` ignores presses held longer than 0.8 s or
    /// moved more than 6 points, which careful aiming with a touchpad or pen
    /// easily exceeds. Any press that started in the picker picks on release.
    fn released_button(&mut self, ctx: &egui::Context) -> Option<egui::PointerButton> {
        const BUTTONS: [egui::PointerButton; 3] = [
            egui::PointerButton::Primary,
            egui::PointerButton::Middle,
            egui::PointerButton::Secondary,
        ];
        ctx.input(|input| {
            let mut released = None;
            for button in BUTTONS {
                if input.pointer.button_pressed(button) {
                    self.pressed_button = Some(button);
                }
                if input.pointer.button_released(button) && self.pressed_button == Some(button) {
                    self.pressed_button = None;
                    released = Some(button);
                }
            }
            released
        })
    }

    fn finish(&mut self, ctx: &egui::Context, action: ClickAction) {
        if self.completed {
            return;
        }
        self.completed = true;
        if action != ClickAction::Close {
            let color = self.selected_color();
            let text = format_template(color, self.settings.selected_format());
            // Keep the picker focused until the native copy is dispatched.
            // A newly opened editor can otherwise steal keyboard focus first.
            ctx.copy_text(text.clone());
            self.pending_clipboard = Some(PendingPick {
                text,
                editor: (action == ClickAction::PickThenEditor).then_some(color),
                helper: None,
            });
            let mut history = History::load_or_default();
            if let Err(error) = history.push(color, self.settings.picker.history_limit) {
                eprintln!("PixelKit: failed to save color history: {error:#}");
            }
            ctx.request_repaint();
            ctx.request_repaint_of(egui::ViewportId::ROOT);
            return;
        }
        close_overlay(ctx);
    }

    fn draw_loupe(&self, ctx: &egui::Context, image_rect: Rect, region: CaptureRegion) {
        let color = self.selected_color();
        let value = self
            .settings
            .picker
            .show_copied_value
            .then(|| format_template(color, self.settings.selected_format()));
        let name = self.settings.picker.show_color_name.then(|| color.name());
        let selected_position = point_position(region, self.point, image_rect);
        let centered = self.settings.picker.loupe_style == LoupeStyle::Centered;
        let anchor = if centered {
            ctx.input(|input| input.pointer.hover_pos())
                .unwrap_or(selected_position)
        } else {
            selected_position
        };
        draw_shared_loupe(
            ctx,
            Loupe {
                frame: &self.frame,
                point: self.point,
                anchor,
                image_rect,
                zoom_level: self.zoom_level,
                cells: 13,
                placement: if centered {
                    LoupePlacement::Centered
                } else {
                    LoupePlacement::Tooltip
                },
                details: Some(LoupeDetails {
                    value: value.as_deref(),
                    name,
                    name_above_value: self.settings.picker.color_name_position
                        == ColorNamePosition::AboveCopiedValue,
                }),
                layer_id: "picker-loupe",
            },
        );
    }

    fn draw_zoom_tooltip(&self, ctx: &egui::Context, image_rect: Rect, anchor: Pos2) {
        let color = self.selected_color();
        let value = self
            .settings
            .picker
            .show_copied_value
            .then(|| format_template(color, self.settings.selected_format()));
        let name = self.settings.picker.show_color_name.then(|| color.name());
        zoom_window::draw_color_tooltip(
            ctx,
            color,
            anchor,
            image_rect,
            LoupeDetails {
                value: value.as_deref(),
                name,
                name_above_value: self.settings.picker.color_name_position
                    == ColorNamePosition::AboveCopiedValue,
            },
        );
    }

    fn render_view(&mut self, ctx: &egui::Context, view: OverlayView) {
        self.overlay.apply_view_geometry(ctx, view);
        if ctx.input(|input| input.viewport().close_requested()) {
            close_overlay(ctx);
            return;
        }
        if self.settings.picker.change_cursor {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::BLACK))
            .show(ctx, |ui| {
                let available = ui.max_rect();
                let image_rect = capture_image_rect(view.region, available);
                self.texture
                    .paint_region(ui.painter(), image_rect, view.region);
                if !self.completed {
                    self.handle_input(ctx, image_rect, view.region);
                }
                if self.is_zoom_window() {
                    let now = Instant::now();
                    let pointer = ctx.input(|input| input.pointer.hover_pos());
                    let zoom_layout = self.zoom_window_layout(ctx.viewport_id(), image_rect, now);
                    if let Some(layout) = zoom_layout {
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
                    if view.region.contains(self.point.x, self.point.y) {
                        let zoom_cell = zoom_layout.and_then(|layout| layout.cell_rect(self.point));
                        let point_screen = point_position(view.region, self.point, image_rect);
                        if zoom_cell.is_none() {
                            ui.painter().circle_stroke(
                                point_screen,
                                6.0,
                                Stroke::new(1.5_f32, Color32::WHITE),
                            );
                            ui.painter().circle_stroke(
                                point_screen,
                                8.0,
                                Stroke::new(1.0_f32, Color32::BLACK),
                            );
                        }
                        let tooltip_anchor = if !self.keyboard_focus {
                            pointer
                                .or_else(|| zoom_cell.map(|rect| rect.center()))
                                .unwrap_or(point_screen)
                        } else {
                            zoom_cell.map(|rect| rect.center()).unwrap_or(point_screen)
                        };
                        self.draw_zoom_tooltip(ctx, image_rect, tooltip_anchor);
                    }
                } else if view.region.contains(self.point.x, self.point.y) {
                    let point_screen = point_position(view.region, self.point, image_rect);
                    ui.painter().circle_stroke(
                        point_screen,
                        6.0,
                        Stroke::new(1.5_f32, Color32::WHITE),
                    );
                    ui.painter().circle_stroke(
                        point_screen,
                        8.0,
                        Stroke::new(1.0_f32, Color32::BLACK),
                    );
                    self.draw_loupe(ctx, image_rect, view.region);
                }
                let source = match self.frame.backend {
                    CaptureBackend::X11 => "direct X11 capture",
                    CaptureBackend::Portal => "Wayland portal snapshot",
                    CaptureBackend::File => "image preview",
                };
                let help = format!(
                    "Click / Enter to pick  •  arrows move 1 px  •  Shift+arrows move 10 px  •  wheel zooms  •  Esc closes  •  {}×{}  •  {source}",
                    self.frame.width, self.frame.height
                );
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
            });
    }
}

impl eframe::App for PickerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(pick) = &mut self.pending_clipboard {
            if pick.ready(Instant::now()) {
                if let Some(color) = pick.editor.take()
                    && let Err(error) = spawn_editor(color)
                {
                    eprintln!("PixelKit: failed to open editor: {error:#}");
                }
                close_overlay(ctx);
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        self.render_view(ctx, self.overlay.root());
        let children = self.overlay.children().to_vec();
        for view in children {
            let builder =
                self.overlay
                    .child_viewport(&format!("Color Picker — {APP_NAME}"), false, view);
            ctx.show_viewport_immediate(view.viewport_id, builder, |ctx, class| {
                if class != egui::ViewportClass::Embedded {
                    self.render_view(ctx, view);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::zoom_cell_size;

    #[test]
    fn picker_waits_for_clipboard_ownership_before_releasing_focus() {
        let now = Instant::now();
        let (ready, receiver) = mpsc::channel();
        let mut pick = PendingPick {
            text: String::new(),
            editor: Some(Rgb::new(1, 2, 3)),
            helper: Some((receiver, now)),
        };
        assert!(!pick.ready(now));
        assert!(!pick.ready(now + Duration::from_millis(200)));
        ready.send(()).unwrap();
        assert!(pick.ready(now + Duration::from_millis(201)));
    }

    #[test]
    fn picker_allows_native_delivery_and_recovers_from_a_stalled_helper() {
        let now = Instant::now();
        let (ready, receiver) = mpsc::channel();
        let mut pick = PendingPick {
            text: String::new(),
            editor: None,
            helper: Some((receiver, now)),
        };
        assert!(pick.ready(now + Duration::from_secs(2)));
        drop(ready);
        assert!(!pick.ready(now));
        assert!(pick.ready(now + Duration::from_millis(150)));
    }

    #[test]
    fn zoom_level_respects_standard_and_custom_limits() {
        assert_eq!(adjusted_zoom_level(5, 1, 5), 5);
        assert_eq!(adjusted_zoom_level(5, 1, 12), 6);
        assert_eq!(adjusted_zoom_level(11, 10, 12), 12);
        assert_eq!(adjusted_zoom_level(0, -1, 12), 0);
        assert_eq!(adjusted_zoom_level(254, 10, 255), 255);
    }

    #[test]
    fn zoom_level_adjustment_cannot_overflow() {
        assert_eq!(adjusted_zoom_level(i32::MAX, 1, 16), 16);
        assert_eq!(adjusted_zoom_level(i32::MIN, -1, 16), 0);
    }

    #[test]
    fn custom_zoom_sizes_preserve_standard_levels_and_remain_usable() {
        assert_eq!(zoom_cell_size(0), 3.0);
        assert_eq!(zoom_cell_size(5), 11.5);
        assert!(zoom_cell_size(6) > zoom_cell_size(5));
        assert!(zoom_cell_size(255) > zoom_cell_size(64));
        assert!(zoom_cell_size(255) < 40.0);
    }
}
