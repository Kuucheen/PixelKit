use super::{
    OverlayPlan, OverlayView, TiledCaptureTexture, button_release_modifiers, close_overlay,
    configure_style, copy_text, key_press_modifiers, overlay_options, parse_rgba, wheel_steps,
};
use crate::{
    APP_NAME,
    capture::{
        CaptureBackend, CaptureFrame, CaptureOptions, CaptureRegion, capture_screen,
        recapture_failure,
    },
    config::{RulerMode, Settings},
    measurement::{MeasureRect, Point, detect_edges},
};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, StrokeKind, Vec2};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

pub fn run_ruler(image_path: Option<&Path>) -> anyhow::Result<()> {
    let settings = Settings::load_or_default();
    let frame = if let Some(path) = image_path {
        CaptureFrame::from_path(path, settings.ruler.fallback_dpi)?
    } else {
        capture_screen(CaptureOptions {
            interactive_portal: settings.ruler.interactive_portal,
            hide_cursor: settings.capture.hide_cursor,
            fallback_dpi: settings.ruler.fallback_dpi,
        })?
    };
    let overlay = OverlayPlan::new(&frame);
    let mut options = overlay_options(&format!("Screen Ruler — {APP_NAME}"), &overlay);
    options.viewport = options.viewport.with_transparent(true);
    super::map_eframe(eframe::run_native(
        &format!("Screen Ruler — {APP_NAME}"),
        options,
        Box::new(move |cc| {
            configure_style(&cc.egui_ctx);
            Ok(Box::new(RulerApp::new(cc, settings, frame, overlay)))
        }),
    ))
}

#[derive(Clone, Copy)]
struct MeasurementRecord {
    rect: MeasureRect,
    anchor: Point,
    mode: RulerMode,
}

struct RefreshTask {
    /// `Err(None)` means the user dismissed the screenshot dialog.
    receiver: Receiver<Result<CaptureFrame, Option<String>>>,
    started: Instant,
}

struct RulerApp {
    settings: Settings,
    frame: CaptureFrame,
    texture: TiledCaptureTexture,
    overlay: OverlayPlan,
    point: Point,
    last_pointer: Option<(egui::ViewportId, Pos2)>,
    mode: RulerMode,
    drag_start: Option<Point>,
    retained: Vec<MeasurementRecord>,
    tolerance: u8,
    wheel_remainder: f32,
    last_capture: Instant,
    last_capture_point: Point,
    refresh_task: Option<RefreshTask>,
    capture_warning: Option<String>,
}

impl RulerApp {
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
        let texture = TiledCaptureTexture::load(&cc.egui_ctx, "pixelkit-ruler-capture", &frame);
        Self {
            point,
            mode: settings.ruler.default_mode,
            tolerance: settings.ruler.pixel_tolerance,
            settings,
            frame,
            texture,
            overlay,
            last_pointer: None,
            drag_start: None,
            retained: Vec::new(),
            last_capture: Instant::now(),
            last_capture_point: point,
            wheel_remainder: 0.0,
            refresh_task: None,
            capture_warning: None,
        }
    }

    fn image_rect(region: CaptureRegion, available: Rect) -> Rect {
        let scale = (available.width() / region.width as f32)
            .min(available.height() / region.height as f32);
        Rect::from_center_size(
            available.center(),
            Vec2::new(region.width as f32 * scale, region.height as f32 * scale),
        )
    }

    fn screen_to_pixel(region: CaptureRegion, position: Pos2, rect: Rect) -> Option<Point> {
        if !rect.contains(position) {
            return None;
        }
        Some(Point {
            x: region.x
                + (((position.x - rect.left()) / rect.width() * region.width as f32).floor()
                    as u32)
                    .min(region.width - 1),
            y: region.y
                + (((position.y - rect.top()) / rect.height() * region.height as f32).floor()
                    as u32)
                    .min(region.height - 1),
        })
    }

    fn set_mode(&mut self, mode: RulerMode) {
        if self.mode != mode {
            self.mode = mode;
            self.drag_start = None;
            self.retained.clear();
        }
    }

    fn toolbar(&mut self, ctx: &egui::Context) -> Rect {
        let result = egui::Area::new(egui::Id::unique("ruler-toolbar"))
            .anchor(egui::Align2::CENTER_TOP, [0.0, 12.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(10)
                    .inner_margin(8)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (index, mode) in [
                                (1, RulerMode::Bounds),
                                (2, RulerMode::Spacing),
                                (3, RulerMode::Horizontal),
                                (4, RulerMode::Vertical),
                            ] {
                                let response = mode_button(ui, mode, self.mode == mode)
                                    .on_hover_text(format!("{} · Ctrl+{index}", mode_hint(mode)));
                                if response.clicked() {
                                    self.set_mode(mode);
                                }
                            }
                            ui.separator();
                            ui.label("Tolerance");
                            ui.add_sized(
                                [52.0, 30.0],
                                egui::DragValue::new(&mut self.tolerance)
                                    .range(0..=255)
                                    .speed(1.0)
                                    .max_decimals(0)
                                    .update_while_editing(true),
                            )
                            .on_hover_text("Click to type an exact value from 0 to 255");
                            if ui.small_button("−").clicked() {
                                self.tolerance = self.tolerance.saturating_sub(15);
                            }
                            if ui.small_button("+").clicked() {
                                self.tolerance = self.tolerance.saturating_add(15);
                            }
                            let recapture = ui
                                .add_enabled(
                                    self.refresh_task.is_none(),
                                    egui::Button::new("Recapture"),
                                )
                                .on_hover_text(
                                    "Take a fresh screen snapshot after the content underneath has changed (R)",
                                );
                            if recapture.clicked() {
                                self.begin_refresh(ctx);
                            }
                            if ui.button("Close").clicked() {
                                close_overlay(ctx);
                            }
                        });
                    })
                    .response
                    .rect
            });
        result.inner
    }

    fn begin_refresh(&mut self, ctx: &egui::Context) {
        if self.refresh_task.is_some() {
            return;
        }
        let options = CaptureOptions {
            interactive_portal: self.settings.ruler.interactive_portal,
            hide_cursor: self.settings.capture.hide_cursor,
            fallback_dpi: self.settings.ruler.fallback_dpi,
        };
        let (sender, receiver) = mpsc::channel();
        match thread::Builder::new()
            .name("pixelkit-screen-capture".into())
            .spawn(move || {
                // Give the event loop time to submit one fully transparent
                // frame so PixelKit is not included in its own screenshot.
                thread::sleep(Duration::from_millis(160));
                let result = capture_screen(options).map_err(recapture_failure);
                let _ = sender.send(result);
            }) {
            Ok(_) => {
                self.capture_warning = None;
                self.refresh_task = Some(RefreshTask {
                    receiver,
                    started: Instant::now(),
                });
                ctx.request_repaint();
            }
            Err(error) => {
                self.capture_warning = Some(format!("Could not start recapture: {error}"));
            }
        }
    }

    fn poll_refresh(&mut self, ctx: &egui::Context) -> bool {
        const REFRESH_TIMEOUT: Duration = Duration::from_secs(90);

        let mut finished = None;
        if let Some(task) = &self.refresh_task {
            match task.receiver.try_recv() {
                Ok(result) => finished = Some(result),
                Err(TryRecvError::Disconnected) => {
                    finished = Some(Err(Some("the capture worker stopped unexpectedly".into())));
                }
                Err(TryRecvError::Empty) if task.started.elapsed() >= REFRESH_TIMEOUT => {
                    finished = Some(Err(Some(
                        "recapture timed out while waiting for the desktop portal".into(),
                    )));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(result) = finished {
            self.refresh_task = None;
            self.last_capture = Instant::now();
            match result {
                Ok(frame) if frame.width > 0 && frame.height > 0 => {
                    self.frame = frame;
                    self.texture.update(ctx, &self.frame);
                    self.overlay = self.overlay.recaptured(&self.frame);
                    self.point.x = self.point.x.min(self.frame.width - 1);
                    self.point.y = self.point.y.min(self.frame.height - 1);
                    self.drag_start = None;
                    self.retained.clear();
                    self.last_capture_point = self.point;
                    self.capture_warning = None;
                }
                Ok(_) => self.capture_warning = Some("Recapture returned an empty image".into()),
                Err(Some(error)) => {
                    self.capture_warning = Some(format!("Recapture failed: {error}"));
                }
                Err(None) => {}
            }
            ctx.request_repaint();
        }
        if self.refresh_task.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
            true
        } else {
            false
        }
    }

    fn continuous_capture_tick(&mut self, ctx: &egui::Context) {
        if !self.settings.ruler.continuous_capture
            || self.frame.backend != CaptureBackend::X11
            || self.refresh_task.is_some()
        {
            return;
        }
        let capture_interval = if self.point == self.last_capture_point {
            Duration::from_millis(1_250)
        } else {
            Duration::from_millis(180)
        };
        if self.last_capture.elapsed() >= capture_interval {
            self.begin_refresh(ctx);
        } else {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }

    fn current_record(&self) -> Option<MeasurementRecord> {
        match self.mode {
            RulerMode::Bounds => self.drag_start.map(|start| MeasurementRecord {
                rect: MeasureRect::from_points(start, self.point),
                anchor: self.point,
                mode: self.mode,
            }),
            RulerMode::Spacing | RulerMode::Horizontal | RulerMode::Vertical => {
                Some(MeasurementRecord {
                    rect: detect_edges(
                        &self.frame,
                        self.point,
                        self.settings.ruler.per_color_channel_edge_detection,
                        self.tolerance,
                    ),
                    anchor: self.point,
                    mode: self.mode,
                })
            }
        }
    }

    fn copy_records(&self, ctx: &egui::Context, current: Option<MeasurementRecord>) {
        let mut records = self.retained.clone();
        if let Some(record) = current {
            records.push(record);
        }
        let text = records
            .iter()
            .map(|record| {
                let (width, height) = axes(record.mode);
                record
                    .rect
                    .clipboard_text(width, height, self.settings.ruler.units, self.frame.dpi)
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            copy_text(ctx, text);
        }
    }

    fn handle_input(
        &mut self,
        ctx: &egui::Context,
        image_rect: Rect,
        toolbar_rect: Rect,
        region: CaptureRegion,
    ) {
        let pointer = ctx.input(|input| input.pointer.hover_pos());
        if let Some(position) = pointer
            && self.last_pointer.is_none_or(|(viewport, last)| {
                viewport != ctx.viewport_id() || last.distance(position) > 0.25
            })
        {
            if !toolbar_rect.contains(position)
                && let Some(point) = Self::screen_to_pixel(region, position, image_rect)
            {
                self.point = point;
            }
            self.last_pointer = Some((ctx.viewport_id(), position));
        }
        let (mode, shift, escape, refresh, pressed, released, secondary) = ctx.input(|input| {
            let mode = [
                (egui::Key::Num1, RulerMode::Bounds),
                (egui::Key::Num2, RulerMode::Spacing),
                (egui::Key::Num3, RulerMode::Horizontal),
                (egui::Key::Num4, RulerMode::Vertical),
            ]
            .into_iter()
            .find(|(key, _)| {
                key_press_modifiers(&input.events, *key).is_some_and(|modifiers| modifiers.ctrl)
            })
            .map(|(_, mode)| mode);
            (
                mode,
                button_release_modifiers(&input.events, egui::PointerButton::Primary)
                    .is_some_and(|modifiers| modifiers.shift),
                input.key_pressed(egui::Key::Escape),
                input.key_pressed(egui::Key::R),
                input.pointer.button_pressed(egui::PointerButton::Primary),
                input.pointer.button_released(egui::PointerButton::Primary),
                input.pointer.button_clicked(egui::PointerButton::Secondary),
            )
        });
        if let Some(mode) = mode {
            self.set_mode(mode);
        }
        if refresh {
            self.begin_refresh(ctx);
        }
        let tolerance_steps = wheel_steps(ctx, &mut self.wheel_remainder);
        let tolerance_adjustment = tolerance_steps
            .unsigned_abs()
            .saturating_mul(15)
            .min(u32::from(u8::MAX)) as u8;
        if tolerance_steps > 0 {
            self.tolerance = self.tolerance.saturating_add(tolerance_adjustment);
        } else if tolerance_steps < 0 {
            self.tolerance = self.tolerance.saturating_sub(tolerance_adjustment);
        }
        let over_toolbar = pointer.is_some_and(|position| toolbar_rect.contains(position));
        if escape {
            if self.mode == RulerMode::Bounds {
                self.copy_records(ctx, self.current_record());
            }
            close_overlay(ctx);
            return;
        }
        if secondary && !over_toolbar {
            if self.mode == RulerMode::Bounds {
                if self.drag_start.take().is_none() {
                    if self.retained.is_empty() {
                        close_overlay(ctx);
                    } else {
                        self.retained.clear();
                    }
                }
            } else {
                close_overlay(ctx);
            }
            return;
        }
        if self.mode == RulerMode::Bounds {
            if pressed && !over_toolbar {
                self.drag_start = Some(self.point);
            }
            if released && self.drag_start.is_some() && !over_toolbar {
                let record = self.current_record();
                self.copy_records(ctx, record);
                if shift && let Some(record) = record {
                    self.retained.push(record);
                }
                self.drag_start = None;
            }
        } else if released && !over_toolbar {
            let record = self.current_record();
            self.copy_records(ctx, record);
            if shift && let Some(record) = record {
                self.retained.push(record);
            } else {
                close_overlay(ctx);
            }
        }
    }

    fn draw_record(
        &self,
        painter: &egui::Painter,
        image: Rect,
        region: CaptureRegion,
        record: MeasurementRecord,
    ) {
        let color =
            parse_rgba(&self.settings.ruler.cross_color).unwrap_or(Color32::from_rgb(255, 69, 0));
        let stroke = Stroke::new(1.5_f32, color);
        let map_x =
            |x: f32| image.left() + (x - region.x as f32) / region.width as f32 * image.width();
        let map_y =
            |y: f32| image.top() + (y - region.y as f32) / region.height as f32 * image.height();
        let left = map_x(record.rect.left as f32);
        let right = map_x((record.rect.right + 1) as f32);
        let top = map_y(record.rect.top as f32);
        let bottom = map_y((record.rect.bottom + 1) as f32);
        let anchor = Pos2::new(
            map_x(record.anchor.x as f32 + 0.5),
            map_y(record.anchor.y as f32 + 0.5),
        );
        match record.mode {
            RulerMode::Bounds => {
                painter.rect_stroke(
                    Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom)),
                    0.0,
                    stroke,
                    StrokeKind::Inside,
                );
            }
            RulerMode::Spacing | RulerMode::Horizontal | RulerMode::Vertical => {
                let (horizontal, vertical) = axes(record.mode);
                if horizontal {
                    painter.line_segment(
                        [Pos2::new(left, anchor.y), Pos2::new(right, anchor.y)],
                        stroke,
                    );
                    if self.settings.ruler.draw_feet_on_cross {
                        painter.line_segment(
                            [
                                Pos2::new(left, anchor.y - 4.0),
                                Pos2::new(left, anchor.y + 4.0),
                            ],
                            stroke,
                        );
                        painter.line_segment(
                            [
                                Pos2::new(right, anchor.y - 4.0),
                                Pos2::new(right, anchor.y + 4.0),
                            ],
                            stroke,
                        );
                    }
                }
                if vertical {
                    painter.line_segment(
                        [Pos2::new(anchor.x, top), Pos2::new(anchor.x, bottom)],
                        stroke,
                    );
                    if self.settings.ruler.draw_feet_on_cross {
                        painter.line_segment(
                            [
                                Pos2::new(anchor.x - 4.0, top),
                                Pos2::new(anchor.x + 4.0, top),
                            ],
                            stroke,
                        );
                        painter.line_segment(
                            [
                                Pos2::new(anchor.x - 4.0, bottom),
                                Pos2::new(anchor.x + 4.0, bottom),
                            ],
                            stroke,
                        );
                    }
                }
            }
        }
        if !region.contains(record.anchor.x, record.anchor.y) {
            return;
        }
        let (show_width, show_height) = axes(record.mode);
        let text = record.rect.display_text(
            show_width,
            show_height,
            self.settings.ruler.units,
            self.frame.dpi,
        );
        let lines = text.lines().count() as f32;
        let label_size = Vec2::new(160.0, 12.0 + lines * 18.0);
        let mut label = Rect::from_center_size(anchor + Vec2::new(0.0, -34.0), label_size);
        label = label.translate(Vec2::new(
            (image.left() - label.left()).max(0.0) - (label.right() - image.right()).max(0.0),
            (image.top() - label.top()).max(0.0) - (label.bottom() - image.bottom()).max(0.0),
        ));
        painter.rect_filled(label, 5.0, Color32::from_black_alpha(205));
        painter.rect_stroke(
            label,
            5.0,
            Stroke::new(1.0_f32, Color32::from_white_alpha(55)),
            StrokeKind::Inside,
        );
        painter.text(
            label.center(),
            egui::Align2::CENTER_CENTER,
            text,
            FontId::monospace(13.0),
            Color32::WHITE,
        );
    }

    fn draw_measurements(&self, ctx: &egui::Context, image_rect: Rect, region: CaptureRegion) {
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::unique("ruler-measurements"),
        ));
        for record in self.retained.iter().copied() {
            if record_intersects_region(record, region) {
                self.draw_record(&painter, image_rect, region, record);
            }
        }
        if let Some(record) = self
            .current_record()
            .filter(|record| record_intersects_region(*record, region))
        {
            self.draw_record(&painter, image_rect, region, record);
        }
    }

    fn render_view(&mut self, ui: &mut egui::Ui, view: OverlayView, refreshing: bool) {
        let ctx = &ui.ctx().clone();
        self.overlay.apply_view_geometry(ctx, view);
        if ctx.input(|input| input.viewport().close_requested()) {
            close_overlay(ctx);
            return;
        }
        if refreshing {
            ctx.set_cursor_icon(egui::CursorIcon::Progress);
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
                .show(ui, |_| {});
            return;
        }

        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        let live_transparent =
            self.settings.ruler.continuous_capture && self.frame.backend == CaptureBackend::X11;
        let image_rect = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
            .show(ui, |ui| {
                let rect = Self::image_rect(view.region, ui.max_rect());
                if !live_transparent {
                    self.texture.paint_region(ui.painter(), rect, view.region);
                }
                rect
            })
            .inner;
        let toolbar_rect = self.toolbar(ctx);
        self.handle_input(ctx, image_rect, toolbar_rect, view.region);
        self.draw_measurements(ctx, image_rect, view.region);
        if self.frame.backend == CaptureBackend::Portal {
            egui::Area::new(egui::Id::unique("wayland-continuous-note"))
                .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -12.0])
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(
                            "Wayland snapshot — use Recapture (R) after content underneath changes",
                        );
                    });
                });
        }
        if let Some(warning) = &self.capture_warning {
            egui::Area::new(egui::Id::unique("capture-warning"))
                .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -48.0])
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.colored_label(Color32::LIGHT_RED, warning);
                    });
                });
        }
    }
}

impl eframe::App for RulerApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let refreshing = self.poll_refresh(ctx);
        if !refreshing {
            self.continuous_capture_tick(ctx);
        }

        self.render_view(ui, self.overlay.root(), refreshing);
        let children = self.overlay.children().to_vec();
        for view in children {
            let builder =
                self.overlay
                    .child_viewport(&format!("Screen Ruler — {APP_NAME}"), true, view);
            ctx.show_viewport_immediate(view.viewport_id, builder, |ui, class| {
                if class != egui::ViewportClass::EmbeddedWindow {
                    self.render_view(ui, view, refreshing);
                }
            });
        }
    }
}

fn record_intersects_region(record: MeasurementRecord, region: CaptureRegion) -> bool {
    record.rect.right.saturating_add(1) > region.x
        && record.rect.bottom.saturating_add(1) > region.y
        && record.rect.left < region.x.saturating_add(region.width)
        && record.rect.top < region.y.saturating_add(region.height)
}

fn mode_button(ui: &mut egui::Ui, mode: RulerMode, selected: bool) -> egui::Response {
    let response = ui.add(
        egui::Button::new(format!("      {}", mode.label()))
            .selected(selected)
            .corner_radius(7)
            .min_size(Vec2::new(0.0, 30.0)),
    );
    let stroke = ui
        .style()
        .interact_selectable(&response, selected)
        .fg_stroke;
    let icon = Rect::from_center_size(
        Pos2::new(response.rect.left() + 17.0, response.rect.center().y),
        Vec2::splat(15.0),
    );
    paint_mode_icon(ui.painter(), icon, mode, stroke);
    response
}

fn paint_mode_icon(painter: &egui::Painter, rect: Rect, mode: RulerMode, stroke: Stroke) {
    let center = rect.center();
    match mode {
        RulerMode::Bounds => {
            painter.rect_stroke(rect.shrink(1.5), 2.0, stroke, StrokeKind::Inside);
        }
        RulerMode::Spacing => {
            painter.line_segment(
                [
                    Pos2::new(rect.left(), center.y),
                    Pos2::new(rect.right(), center.y),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(center.x, rect.top()),
                    Pos2::new(center.x, rect.bottom()),
                ],
                stroke,
            );
            for x in [rect.left(), rect.right()] {
                painter.line_segment(
                    [Pos2::new(x, center.y - 2.5), Pos2::new(x, center.y + 2.5)],
                    stroke,
                );
            }
            for y in [rect.top(), rect.bottom()] {
                painter.line_segment(
                    [Pos2::new(center.x - 2.5, y), Pos2::new(center.x + 2.5, y)],
                    stroke,
                );
            }
            painter.circle_filled(center, 1.75, stroke.color);
        }
        RulerMode::Horizontal => {
            painter.line_segment(
                [
                    Pos2::new(rect.left(), center.y),
                    Pos2::new(rect.right(), center.y),
                ],
                stroke,
            );
            for x in [rect.left(), rect.right()] {
                painter.line_segment(
                    [Pos2::new(x, center.y - 3.5), Pos2::new(x, center.y + 3.5)],
                    stroke,
                );
            }
        }
        RulerMode::Vertical => {
            painter.line_segment(
                [
                    Pos2::new(center.x, rect.top()),
                    Pos2::new(center.x, rect.bottom()),
                ],
                stroke,
            );
            for y in [rect.top(), rect.bottom()] {
                painter.line_segment(
                    [Pos2::new(center.x - 3.5, y), Pos2::new(center.x + 3.5, y)],
                    stroke,
                );
            }
        }
    }
}

fn mode_hint(mode: RulerMode) -> &'static str {
    match mode {
        RulerMode::Bounds => "Drag to measure a rectangle",
        RulerMode::Spacing => "Measure matching-color space in both directions",
        RulerMode::Horizontal => "Measure matching-color horizontal space",
        RulerMode::Vertical => "Measure matching-color vertical space",
    }
}

fn axes(mode: RulerMode) -> (bool, bool) {
    match mode {
        RulerMode::Horizontal => (true, false),
        RulerMode::Vertical => (false, true),
        RulerMode::Bounds | RulerMode::Spacing => (true, true),
    }
}
