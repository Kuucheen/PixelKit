use super::{
    OverlayPlan, OverlayView, PacedWheelTracker, TiledCaptureTexture,
    annotations::{Annotation, AnnotationKind, Drawing},
    centered_setting_row, close_overlay, color32, configure_style, key_press_modifiers,
    loupe::capture_image_rect,
    monitor_target_rect, overlay_options,
    zoom_camera::{ViewMapping, ZoomCamera},
};
use crate::{
    APP_NAME,
    capture::{
        CaptureFrame, CaptureOptions, capture_screen, is_wayland_session, x11_pointer_position,
    },
    config::{PenColor, Settings},
};
use eframe::egui::{
    self, Color32, CursorIcon, Event, Key, PointerButton, Pos2, Rect, Stroke, StrokeKind, Vec2,
    vec2,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

const FALLBACK_DPI: f32 = 96.0;
/// How long the opening zoom waits for the windows and the pointer.
const OPENING_ZOOM_TIMEOUT: Duration = Duration::from_millis(1_000);
/// Lets the X server notice which window the pointer is over.
const POINTER_SETTLE_TIME: Duration = Duration::from_millis(50);
/// Narrower monitors get a compact toolbar without tool names.
const FULL_TOOLBAR_WIDTH: f32 = 1040.0;
/// The share of the view that one arrow key press moves.
const KEYBOARD_PAN: f32 = 0.1;

pub fn run_zoom_draw(image_path: Option<&Path>) -> anyhow::Result<()> {
    let settings = Settings::load_or_default();
    let frame = if let Some(path) = image_path {
        CaptureFrame::from_path(path, FALLBACK_DPI)?
    } else {
        capture_screen(CaptureOptions {
            interactive_portal: settings.zoom_draw.interactive_portal,
            hide_cursor: settings.capture.hide_cursor,
            fallback_dpi: FALLBACK_DPI,
        })?
    };
    let title = format!("Zoom & Draw — {APP_NAME}");
    let overlay = OverlayPlan::new(&frame);
    let options = overlay_options(&title, &overlay);
    super::map_eframe(eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            configure_style(&cc.egui_ctx);
            // Ctrl with plus or minus zooms the capture, not the toolbar.
            cc.egui_ctx
                .options_mut(|options| options.zoom_with_keyboard = false);
            Ok(Box::new(ZoomDrawApp::new(
                &cc.egui_ctx,
                &settings,
                &frame,
                overlay,
            )))
        }),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Move,
    Draw(AnnotationKind),
}

impl Tool {
    const ALL: [(Key, Self); 4] = [
        (Key::Num1, Self::Move),
        (Key::Num2, Self::Draw(AnnotationKind::Freehand)),
        (Key::Num3, Self::Draw(AnnotationKind::Arrow)),
        (Key::Num4, Self::Draw(AnnotationKind::Rectangle)),
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Move => "Move",
            Self::Draw(AnnotationKind::Freehand) => "Pen",
            Self::Draw(AnnotationKind::Arrow) => "Arrow",
            Self::Draw(AnnotationKind::Rectangle) => "Rectangle",
        }
    }

    const fn hint(self) -> &'static str {
        match self {
            Self::Move => "Drag to move the zoomed view",
            Self::Draw(AnnotationKind::Freehand) => "Drag to draw freehand",
            Self::Draw(AnnotationKind::Arrow) => "Drag to the spot the arrow points at",
            Self::Draw(AnnotationKind::Rectangle) => "Drag to draw a box",
        }
    }
}

/// What a held mouse button is doing on one monitor.
struct Gesture {
    view: usize,
    button: PointerButton,
    action: GestureAction,
}

enum GestureAction {
    /// Keeps this source position under the pointer.
    Pan(Pos2),
    Draw(Annotation),
}

struct ZoomDrawApp {
    texture: TiledCaptureTexture,
    overlay: OverlayPlan,
    /// One per overlay view, in the same order.
    cameras: Vec<ZoomCamera>,
    tool: Tool,
    color: PenColor,
    line_width: f32,
    drawing: Drawing,
    gesture: Option<Gesture>,
    /// The view the pointer was last seen in, and where in its image.
    pointer: Option<(usize, Vec2)>,
    /// The zoom to open with, until the pointer position is known.
    opening_zoom: Option<u8>,
    opened: Instant,
    /// Which views cover their monitor, and since when all of them do.
    placed: Vec<bool>,
    settled: Option<Instant>,
    /// Capture pixels are X11 desktop pixels, and the overlay uses X11 windows.
    pointer_from_x11: bool,
    controls_visible: bool,
    wheel: PacedWheelTracker,
}

impl ZoomDrawApp {
    fn new(
        ctx: &egui::Context,
        settings: &Settings,
        frame: &CaptureFrame,
        overlay: OverlayPlan,
    ) -> Self {
        Self {
            texture: TiledCaptureTexture::load(ctx, "pixelkit-zoom-draw-capture", frame),
            cameras: overlay
                .views
                .iter()
                .map(|view| ZoomCamera::new(view.region))
                .collect(),
            placed: vec![false; overlay.views.len()],
            settled: None,
            pointer_from_x11: overlay.separate_monitor_windows
                || (frame.desktop_layout.is_some() && !is_wayland_session()),
            overlay,
            tool: Tool::Move,
            color: settings.zoom_draw.pen_color,
            line_width: f32::from(settings.zoom_draw.line_width),
            drawing: Drawing::default(),
            gesture: None,
            pointer: None,
            opening_zoom: Some(settings.zoom_draw.initial_zoom),
            opened: Instant::now(),
            controls_visible: true,
            wheel: PacedWheelTracker::default(),
        }
    }

    fn mapping(&self, view: usize, image_rect: Rect, now: Instant) -> ViewMapping {
        ViewMapping {
            image_rect,
            visible: self.cameras[view].visible(now),
        }
    }

    /// Zooms in around the pointer once the windows are in place.
    fn apply_opening_zoom(&mut self, ctx: &egui::Context, view: usize, image_rect: Rect) {
        let Some(factor) = self.opening_zoom else {
            return;
        };
        let (fullscreen, hover) = ctx.input(|input| {
            (
                input.viewport().fullscreen == Some(true),
                input.pointer.hover_pos(),
            )
        });
        // A monitor window reports fullscreen as soon as it asks for it.
        let target = monitor_target_rect(self.overlay.views[view].region, ctx.pixels_per_point());
        self.placed[view] = fullscreen
            && (!self.overlay.separate_monitor_windows
                || (image_rect.size() - target.size()).abs().max_elem() < 2.0);

        let now = Instant::now();
        let all_placed = self.placed.iter().all(|placed| *placed);
        if all_placed && self.settled.is_none() {
            self.settled = Some(now);
        }
        let ready = if self.pointer_from_x11 {
            self.settled
                .is_some_and(|settled| now.duration_since(settled) >= POINTER_SETTLE_TIME)
        } else {
            all_placed && hover.is_some()
        };
        if !ready && self.opened.elapsed() < OPENING_ZOOM_TIMEOUT {
            ctx.request_repaint_after(Duration::from_millis(30));
            return;
        }
        // One window showing several monitors or a chosen area has bars around
        // the picture. The pointer is not on what it was pointing at then, so
        // the user picks the place to zoom into.
        if !self.overlay.separate_monitor_windows
            && (image_rect.size() - ctx.content_rect().size())
                .abs()
                .max_elem()
                >= 2.0
        {
            self.opening_zoom = None;
            return;
        }
        self.pointer = if self.pointer_from_x11 {
            // The window's own last position may still be relative to where it
            // was before it went fullscreen.
            x11_pointer_position().and_then(|(x, y)| {
                let source = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
                self.cameras.iter().enumerate().find_map(|(index, camera)| {
                    Some((index, camera.fraction_at_full_view(source)?))
                })
            })
        } else {
            hover
                .filter(|position| image_rect.contains(*position))
                .map(|position| (view, self.mapping(view, image_rect, now).fraction(position)))
        };
        let (view, anchor) = self.pointer.unwrap_or((0, Vec2::splat(0.5)));
        self.cameras[view].zoom_to(factor, anchor, now);
        self.opening_zoom = None;
        ctx.request_repaint();
    }

    fn select_color(&mut self, color: PenColor) {
        self.color = color;
        // Choosing a color means the user wants to draw.
        if self.tool == Tool::Move {
            self.tool = Tool::Draw(AnnotationKind::Freehand);
        }
    }

    fn toolbar(&mut self, ctx: &egui::Context, view: usize, width: f32) -> Rect {
        let labels = width >= FULL_TOOLBAR_WIDTH;
        egui::Area::new(egui::Id::unique("zoom-draw-toolbar"))
            .anchor(egui::Align2::CENTER_TOP, [0.0, 12.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(10)
                    .inner_margin(8)
                    .show(ui, |ui| {
                        if !labels {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            ui.spacing_mut().button_padding.x = 7.0;
                        }
                        centered_setting_row(ui, |ui| {
                            for (index, (_, tool)) in Tool::ALL.into_iter().enumerate() {
                                if tool_button(ui, tool, self.tool == tool, labels)
                                    .on_hover_text(format!("{} · {}", tool.hint(), index + 1))
                                    .clicked()
                                {
                                    self.tool = tool;
                                }
                            }
                            ui.separator();
                            ui.scope(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for color in PenColor::ALL {
                                    if color_swatch(ui, color, self.color == color).clicked() {
                                        self.select_color(color);
                                    }
                                }
                            });
                            ui.separator();
                            self.zoom_controls(ui, view);
                            ui.separator();
                            if ui
                                .add_enabled(self.drawing.can_undo(), egui::Button::new("Undo"))
                                .on_hover_text("Undo the last change · Ctrl+Z")
                                .clicked()
                            {
                                self.drawing.undo();
                            }
                            if ui
                                .add_enabled(!self.drawing.is_empty(), egui::Button::new("Clear"))
                                .on_hover_text("Remove everything you drew · Delete")
                                .clicked()
                            {
                                self.drawing.clear();
                            }
                            if ui.button("Close").on_hover_text("Esc").clicked() {
                                close_overlay(ctx);
                            }
                        });
                    })
                    .response
                    .rect
            })
            .inner
    }

    fn zoom_controls(&mut self, ui: &mut egui::Ui, view: usize) {
        let camera = &mut self.cameras[view];
        let mut step = 0;
        if ui
            .add_enabled(camera.factor() > 1, egui::Button::new("−"))
            .on_hover_text("Zoom out · −")
            .clicked()
        {
            step = -1;
        }
        // A fixed width keeps the buttons still while the number changes.
        ui.add_sized(
            [30.0, ui.spacing().interact_size.y],
            egui::Label::new(format!("{}×", camera.factor())).selectable(false),
        );
        if ui
            .add_enabled(camera.can_zoom_in(), egui::Button::new("+"))
            .on_hover_text("Zoom in · +")
            .clicked()
        {
            step = 1;
        }
        if step != 0 {
            camera.step(step, Vec2::splat(0.5), Instant::now());
            self.opening_zoom = None;
        }
    }

    fn handle_input(
        &mut self,
        ctx: &egui::Context,
        view: usize,
        image_rect: Rect,
        toolbar_rect: Option<Rect>,
    ) {
        let now = Instant::now();
        let events = ctx.input(|input| input.events.clone());
        for event in &events {
            match *event {
                Event::PointerMoved(position) => {
                    self.pointer_moved(view, image_rect, position, now)
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    ..
                } => {
                    self.pointer_moved(view, image_rect, pos, now);
                    let over_toolbar = toolbar_rect.is_some_and(|rect| rect.contains(pos));
                    if !pressed {
                        self.release(ctx, view, image_rect, button, over_toolbar, now);
                    } else if !over_toolbar {
                        self.press(view, image_rect, pos, button, now);
                    }
                }
                // The release goes elsewhere once the desktop takes over, for
                // example for its window overview. Do not leave the pen down.
                Event::WindowFocused(false)
                    if self
                        .gesture
                        .as_ref()
                        .is_some_and(|gesture| gesture.view == view) =>
                {
                    self.finish_gesture(view, image_rect, now);
                }
                _ => {}
            }
        }

        let steps = self.wheel.steps(ctx, now);
        if steps != 0 {
            self.zoom(view, steps, now);
        }
        self.handle_keys(ctx, view, &events, now);
    }

    fn pointer_moved(&mut self, view: usize, image_rect: Rect, position: Pos2, now: Instant) {
        let mapping = self.mapping(view, image_rect, now);
        if image_rect.contains(position) {
            self.pointer = Some((view, mapping.fraction(position)));
        }
        if let Some(gesture) = &mut self.gesture
            && gesture.view == view
        {
            match &mut gesture.action {
                GestureAction::Pan(grabbed) => {
                    self.cameras[view].pan_to(*grabbed, mapping.fraction(position));
                }
                GestureAction::Draw(annotation) => annotation.extend(position, mapping),
            }
        }
    }

    fn press(
        &mut self,
        view: usize,
        image_rect: Rect,
        position: Pos2,
        button: PointerButton,
        now: Instant,
    ) {
        if self.gesture.is_some() {
            return;
        }
        let mapping = self.mapping(view, image_rect, now);
        let action = match (button, self.tool) {
            (PointerButton::Primary, Tool::Draw(kind)) => GestureAction::Draw(Annotation::new(
                kind,
                color32(self.color.rgb()),
                self.line_width,
                position,
                mapping,
            )),
            (PointerButton::Primary, Tool::Move) | (PointerButton::Middle, _) => {
                GestureAction::Pan(mapping.to_source(position))
            }
            _ => return,
        };
        self.opening_zoom = None;
        self.gesture = Some(Gesture {
            view,
            button,
            action,
        });
    }

    fn release(
        &mut self,
        ctx: &egui::Context,
        view: usize,
        image_rect: Rect,
        button: PointerButton,
        over_toolbar: bool,
        now: Instant,
    ) {
        if self
            .gesture
            .as_ref()
            .is_some_and(|gesture| gesture.view == view && gesture.button == button)
        {
            self.finish_gesture(view, image_rect, now);
        } else if button == PointerButton::Secondary && !over_toolbar {
            // Each right-click steps back once: stroke, tool, then the overlay.
            if !self.cancel_stroke() {
                if self.tool == Tool::Move {
                    close_overlay(ctx);
                } else {
                    self.tool = Tool::Move;
                }
            }
        }
    }

    fn finish_gesture(&mut self, view: usize, image_rect: Rect, now: Instant) {
        if let Some(Gesture {
            action: GestureAction::Draw(annotation),
            ..
        }) = self.gesture.take()
        {
            self.drawing
                .add(annotation, self.mapping(view, image_rect, now));
        }
    }

    /// Drops an unfinished shape. Returns whether there was one.
    fn cancel_stroke(&mut self) -> bool {
        let drawing = matches!(
            self.gesture,
            Some(Gesture {
                action: GestureAction::Draw(_),
                ..
            })
        );
        if drawing {
            self.gesture = None;
        }
        drawing
    }

    /// Zooms the monitor the pointer is on, around the pointer. `view` is only
    /// the fallback: with several monitors, the keys go to the focused one.
    fn zoom(&mut self, view: usize, steps: i32, now: Instant) {
        self.opening_zoom = None;
        let (view, anchor) = self.pointer.unwrap_or((view, Vec2::splat(0.5)));
        self.cameras[view].step(steps, anchor, now);
    }

    fn handle_keys(&mut self, ctx: &egui::Context, view: usize, events: &[Event], now: Instant) {
        let pressed = |wanted| {
            events
                .iter()
                .any(|event| pressed_key(event) == Some(wanted))
        };
        // Holding a key down must not toggle or step back more than once.
        let tapped = |wanted| {
            events.iter().any(|event| {
                pressed_key(event) == Some(wanted)
                    && matches!(event, Event::Key { repeat: false, .. })
            })
        };
        if tapped(Key::Escape) {
            if !self.cancel_stroke() {
                close_overlay(ctx);
            }
            return;
        }
        for (key, tool) in Tool::ALL {
            if pressed(key) {
                self.tool = tool;
            }
        }
        if key_press_modifiers(events, Key::Z).is_some_and(|modifiers| modifiers.ctrl) {
            self.drawing.undo();
        }
        if pressed(Key::Delete) {
            self.drawing.clear();
        }
        if tapped(Key::H) {
            self.controls_visible = !self.controls_visible;
        }
        if pressed(Key::Plus) || pressed(Key::Equals) {
            self.zoom(view, 1, now);
        }
        if pressed(Key::Minus) {
            self.zoom(view, -1, now);
        }
        if pressed(Key::Num0) {
            self.zoom(view, i32::MIN, now);
        }
        let mut pan = Vec2::ZERO;
        for (key, direction) in [
            (Key::ArrowLeft, Vec2::LEFT),
            (Key::ArrowRight, Vec2::RIGHT),
            (Key::ArrowUp, Vec2::UP),
            (Key::ArrowDown, Vec2::DOWN),
        ] {
            if pressed(key) {
                pan += direction * KEYBOARD_PAN;
            }
        }
        if pan != Vec2::ZERO {
            let view = self.pointer.map_or(view, |(view, _)| view);
            self.cameras[view].pan_by(pan);
        }
    }

    fn cursor(&self, view: usize) -> CursorIcon {
        match (&self.gesture, self.tool) {
            (
                Some(Gesture {
                    action: GestureAction::Pan(_),
                    ..
                }),
                _,
            ) => CursorIcon::Grabbing,
            (Some(_), _) | (None, Tool::Draw(_)) => CursorIcon::Crosshair,
            (None, Tool::Move) if self.cameras[view].factor() > 1 => CursorIcon::Grab,
            (None, Tool::Move) => CursorIcon::Default,
        }
    }

    fn render_view(&mut self, ui: &mut egui::Ui, index: usize, view: OverlayView) {
        let ctx = &ui.ctx().clone();
        self.overlay.apply_view_geometry(ctx, view);
        if ctx.input(|input| input.viewport().close_requested()) {
            close_overlay(ctx);
            return;
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::BLACK))
            .show(ui, |ui| {
                let available = ui.max_rect();
                let image_rect = capture_image_rect(view.region, available);
                self.apply_opening_zoom(ctx, index, image_rect);
                let toolbar_rect = self
                    .controls_visible
                    .then(|| self.toolbar(ctx, index, available.width()));
                self.handle_input(ctx, index, image_rect, toolbar_rect);

                let now = Instant::now();
                if self.cameras[index].animating(now) {
                    ctx.request_repaint();
                }
                let mapping = self.mapping(index, image_rect, now);
                let painter = ui.painter().with_clip_rect(image_rect);
                let (region, target) = mapping.covering_region();
                self.texture.paint_region(&painter, target, region);
                self.drawing.paint(&painter, mapping);
                if let Some(Gesture {
                    action: GestureAction::Draw(annotation),
                    ..
                }) = &self.gesture
                {
                    annotation.paint(&painter, mapping);
                }

                let pointer = ctx.input(|input| input.pointer.hover_pos());
                let over_toolbar = pointer
                    .zip(toolbar_rect)
                    .is_some_and(|(position, rect)| rect.contains(position));
                if !over_toolbar || self.gesture.is_some() {
                    ctx.set_cursor_icon(self.cursor(index));
                }
                if self.controls_visible {
                    show_help(ctx, self.tool);
                }
            });
    }
}

impl eframe::App for ZoomDrawApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        self.render_view(ui, 0, self.overlay.root());
        let children = self.overlay.children().to_vec();
        for (index, view) in children.into_iter().enumerate() {
            let builder =
                self.overlay
                    .child_viewport(&format!("Zoom & Draw — {APP_NAME}"), false, view);
            ctx.show_viewport_immediate(view.viewport_id, builder, |ui, class| {
                if class != egui::ViewportClass::EmbeddedWindow {
                    self.render_view(ui, index + 1, view);
                }
            });
        }
    }
}

/// The key an event presses. The digits this tool uses also count by position,
/// because layouts such as French and Czech type other characters there.
fn pressed_key(event: &Event) -> Option<Key> {
    let Event::Key {
        key,
        physical_key,
        pressed: true,
        modifiers,
        ..
    } = event
    else {
        return None;
    };
    match physical_key {
        // Without Num Lock, the number pad sends arrows from digit positions.
        Some(digit @ (Key::Num0 | Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4))
            if !modifiers.shift && !matches!(key, Key::ArrowLeft | Key::ArrowDown) =>
        {
            Some(*digit)
        }
        _ => Some(*key),
    }
}

fn show_help(ctx: &egui::Context, tool: Tool) {
    let drag = match tool {
        Tool::Move => "Drag to move",
        Tool::Draw(_) => "Drag to draw  •  Middle-drag to move",
    };
    egui::Area::new(egui::Id::unique("zoom-draw-help"))
        .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -12.0])
        .order(egui::Order::Foreground)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                // The text gets longer with a drawing tool, and an area would
                // otherwise wrap it to its previous width.
                let text =
                    format!("Scroll to zoom  •  {drag}  •  H hides the controls  •  Esc closes");
                ui.add(egui::Label::new(text).extend());
            });
        });
}

fn tool_button(ui: &mut egui::Ui, tool: Tool, selected: bool, label: bool) -> egui::Response {
    let (text, width) = if label {
        (format!("      {}", tool.label()), 0.0)
    } else {
        (String::new(), 34.0)
    };
    let response = ui.add(
        egui::Button::new(text)
            .selected(selected)
            .corner_radius(7)
            .min_size(vec2(width, 30.0)),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, tool.label())
    });
    let color = ui
        .style()
        .interact_selectable(&response, selected)
        .fg_stroke
        .color;
    let icon = Rect::from_center_size(
        Pos2::new(response.rect.left() + 17.0, response.rect.center().y),
        Vec2::splat(15.0),
    );
    paint_tool_icon(ui.painter(), icon, tool, Stroke::new(1.5_f32, color));
    response
}

fn paint_tool_icon(painter: &egui::Painter, rect: Rect, tool: Tool, stroke: Stroke) {
    let center = rect.center();
    let arrow = |from: Pos2, to: Pos2, head: f32| {
        painter.line_segment([from, to], stroke);
        let back = (from - to).normalized() * head;
        for side in [back.rot90(), -back.rot90()] {
            painter.line_segment([to, to + (back + side) * 0.75], stroke);
        }
    };
    match tool {
        Tool::Move => {
            for direction in [Vec2::LEFT, Vec2::RIGHT, Vec2::UP, Vec2::DOWN] {
                arrow(center, center + direction * 7.5, 3.5);
            }
        }
        Tool::Draw(AnnotationKind::Freehand) => {
            let tip = rect.left_bottom() + vec2(1.0, -1.0);
            let along = vec2(1.0, -1.0).normalized();
            let side = along.rot90() * 2.4;
            let (neck, end) = (tip + along * 5.0, tip + along * 17.0);
            painter.add(egui::Shape::closed_line(
                vec![tip, neck + side, end + side, end - side, neck - side],
                stroke,
            ));
        }
        Tool::Draw(AnnotationKind::Arrow) => {
            arrow(
                rect.left_bottom() + vec2(1.0, -1.0),
                rect.right_top() + vec2(-1.0, 1.0),
                6.0,
            );
        }
        Tool::Draw(AnnotationKind::Rectangle) => {
            painter.rect_stroke(
                rect.shrink2(vec2(0.0, 2.0)),
                1.0,
                stroke,
                StrokeKind::Inside,
            );
        }
    }
}

fn color_swatch(ui: &mut egui::Ui, color: PenColor, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::RadioButton,
            ui.is_enabled(),
            selected,
            color.label(),
        )
    });
    let visuals = ui.style().interact(&response);
    ui.painter()
        .circle_filled(rect.center(), 8.0, color32(color.rgb()));
    // The outline keeps white and black visible on either theme.
    ui.painter().circle_stroke(
        rect.center(),
        8.0,
        Stroke::new(1.0_f32, ui.visuals().weak_text_color()),
    );
    if selected || response.hovered() || response.has_focus() {
        let width = if selected { 2.0 } else { 1.0 };
        ui.painter().circle_stroke(
            rect.center(),
            11.0,
            Stroke::new(width, visuals.fg_stroke.color),
        );
    }
    response.on_hover_text(color.label())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::{CaptureBackend, CaptureRegion, DesktopLayout};
    use eframe::egui::{Modifiers, pos2};

    const SCREEN: Rect = Rect::from_min_max(Pos2::ZERO, pos2(200.0, 100.0));

    /// Two 200x100 monitors side by side, already past the opening zoom.
    fn two_monitors(ctx: &egui::Context) -> ZoomDrawApp {
        let monitor = |x| CaptureRegion {
            x,
            y: 0,
            width: 200,
            height: 100,
        };
        let frame = CaptureFrame {
            width: 400,
            height: 100,
            rgba: vec![0; 400 * 100 * 4],
            dpi: FALLBACK_DPI,
            backend: CaptureBackend::File,
            desktop_layout: Some(DesktopLayout {
                width: 400,
                height: 100,
                scale_factor: 1.0,
                monitors: vec![monitor(0), monitor(200)],
                active_monitor: 0,
            }),
        };
        let overlay = OverlayPlan::new(&frame);
        let mut app = ZoomDrawApp::new(ctx, &Settings::default(), &frame, overlay);
        app.opening_zoom = None;
        app
    }

    /// Delivers all events in one frame. Returns whether the overlay closes.
    fn frame(ctx: &egui::Context, app: &mut ZoomDrawApp, view: usize, events: Vec<Event>) -> bool {
        let input = egui::RawInput {
            screen_rect: Some(SCREEN),
            events,
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            app.handle_input(&ui.ctx().clone(), view, SCREEN, None);
        });
        let closes = output
            .viewport_output
            .values()
            .any(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close));
        output.drop_without_applying_deltas();
        closes
    }

    /// Opens one fullscreen window on `SCREEN` and returns its zoom factor.
    fn opening_factor(capture_width: u32) -> u8 {
        let ctx = egui::Context::default();
        let frame = CaptureFrame {
            width: capture_width,
            height: 100,
            rgba: vec![0; capture_width as usize * 100 * 4],
            dpi: FALLBACK_DPI,
            backend: CaptureBackend::File,
            desktop_layout: None,
        };
        let overlay = OverlayPlan::new(&frame);
        let image_rect = capture_image_rect(overlay.root().region, SCREEN);
        let mut app = ZoomDrawApp::new(&ctx, &Settings::default(), &frame, overlay);
        app.pointer_from_x11 = false;
        let mut input = egui::RawInput {
            screen_rect: Some(SCREEN),
            events: vec![Event::PointerMoved(pos2(60.0, 50.0))],
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .fullscreen = Some(true);
        ctx.run_ui(input, |ui| {
            app.apply_opening_zoom(&ui.ctx().clone(), 0, image_rect);
        })
        .drop_without_applying_deltas();
        assert!(app.opening_zoom.is_none());
        app.cameras[0].factor()
    }

    #[test]
    fn opening_zoom_needs_a_picture_that_matches_the_screen() {
        assert_eq!(opening_factor(200), 2);
        // Two monitors in one window: the pointer is over something else now.
        assert_eq!(opening_factor(400), 1);
    }

    fn button(button: PointerButton, pressed: bool, x: f32, y: f32) -> Event {
        Event::PointerButton {
            pos: pos2(x, y),
            button,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn key(key: Key, repeat: bool) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::NONE,
        }
    }

    use PointerButton::{Primary, Secondary};

    #[test]
    fn a_pen_stroke_keeps_every_position_of_a_frame() {
        let ctx = egui::Context::default();
        let mut app = two_monitors(&ctx);
        app.select_color(PenColor::Blue);
        assert_eq!(app.tool, Tool::Draw(AnnotationKind::Freehand));
        let mut events = vec![button(Primary, true, 10.0, 10.0)];
        events.extend((1..=20).map(|step| {
            Event::PointerMoved(pos2(
                10.0 + step as f32 * 5.0,
                10.0 + (step % 2) as f32 * 9.0,
            ))
        }));
        frame(&ctx, &mut app, 1, events);
        let Some(Gesture {
            action: GestureAction::Draw(stroke),
            view: 1,
            ..
        }) = &app.gesture
        else {
            panic!("the pen is not down");
        };
        assert_eq!(stroke.points().len(), 21);
        // The second monitor starts 200 pixels into the capture.
        assert_eq!(stroke.points()[0], pos2(210.0, 10.0));

        frame(&ctx, &mut app, 1, vec![button(Primary, false, 110.0, 10.0)]);
        assert!(app.gesture.is_none() && app.drawing.can_undo());
    }

    #[test]
    fn a_tap_within_one_frame_draws_a_dot() {
        let ctx = egui::Context::default();
        let mut app = two_monitors(&ctx);
        app.tool = Tool::Draw(AnnotationKind::Freehand);
        let tap = vec![
            button(Primary, true, 50.0, 50.0),
            button(Primary, false, 50.0, 50.0),
        ];
        frame(&ctx, &mut app, 0, tap);
        assert!(app.gesture.is_none() && !app.drawing.is_empty());
    }

    #[test]
    fn each_right_click_steps_back_once() {
        let ctx = egui::Context::default();
        let mut app = two_monitors(&ctx);
        app.tool = Tool::Draw(AnnotationKind::Arrow);
        let right_click = || {
            vec![
                button(Secondary, true, 90.0, 50.0),
                button(Secondary, false, 90.0, 50.0),
            ]
        };
        frame(&ctx, &mut app, 0, vec![button(Primary, true, 10.0, 10.0)]);
        assert!(!frame(&ctx, &mut app, 0, right_click()));
        assert!(app.gesture.is_none() && app.drawing.is_empty());
        assert_eq!(app.tool, Tool::Draw(AnnotationKind::Arrow));

        assert!(!frame(&ctx, &mut app, 0, right_click()));
        assert_eq!(app.tool, Tool::Move);
        assert!(frame(&ctx, &mut app, 0, right_click()));
    }

    #[test]
    fn escape_drops_an_unfinished_shape_and_closes_only_when_pressed_again() {
        let ctx = egui::Context::default();
        let mut app = two_monitors(&ctx);
        app.tool = Tool::Draw(AnnotationKind::Rectangle);
        frame(&ctx, &mut app, 0, vec![button(Primary, true, 10.0, 10.0)]);
        assert!(!frame(&ctx, &mut app, 0, vec![key(Key::Escape, false)]));
        assert!(app.gesture.is_none());
        assert!(!frame(&ctx, &mut app, 0, vec![key(Key::Escape, true)]));
        let release = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert!(frame(
            &ctx,
            &mut app,
            0,
            vec![release, key(Key::Escape, false)]
        ));
    }

    #[test]
    fn losing_the_focus_lifts_the_pen_on_that_monitor_only() {
        let ctx = egui::Context::default();
        let mut app = two_monitors(&ctx);
        app.tool = Tool::Draw(AnnotationKind::Freehand);
        frame(&ctx, &mut app, 1, vec![button(Primary, true, 50.0, 50.0)]);
        frame(&ctx, &mut app, 0, vec![Event::WindowFocused(false)]);
        assert!(app.gesture.is_some());
        frame(&ctx, &mut app, 1, vec![Event::WindowFocused(false)]);
        assert!(app.gesture.is_none() && !app.drawing.is_empty());
    }

    #[test]
    fn digits_work_by_position_on_other_keyboard_layouts() {
        let ctx = egui::Context::default();
        let mut app = two_monitors(&ctx);
        let press = |key, physical, shift| Event::Key {
            key,
            physical_key: Some(physical),
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                shift,
                ..Modifiers::NONE
            },
        };
        // French 4, then Czech 1, which must not zoom in as a plus.
        frame(&ctx, &mut app, 0, vec![press(Key::Quote, Key::Num4, false)]);
        assert_eq!(app.tool, Tool::Draw(AnnotationKind::Rectangle));
        frame(&ctx, &mut app, 0, vec![press(Key::Plus, Key::Num1, false)]);
        assert_eq!((app.tool, app.cameras[0].factor()), (Tool::Move, 1));
        // Shift+0 is an equals sign in German and still zooms in.
        frame(&ctx, &mut app, 0, vec![press(Key::Equals, Key::Num0, true)]);
        assert_eq!(app.cameras[0].factor(), 2);
        // Number pad 4 without Num Lock is an arrow key.
        frame(
            &ctx,
            &mut app,
            0,
            vec![press(Key::ArrowLeft, Key::Num4, false)],
        );
        assert_eq!(app.tool, Tool::Move);
    }

    #[test]
    fn keys_zoom_the_monitor_the_pointer_is_on() {
        let ctx = egui::Context::default();
        let mut app = two_monitors(&ctx);
        frame(
            &ctx,
            &mut app,
            1,
            vec![Event::PointerMoved(pos2(50.0, 50.0))],
        );
        // The focused first window hears about a pointer outside of it.
        frame(
            &ctx,
            &mut app,
            0,
            vec![Event::PointerMoved(pos2(250.0, 50.0))],
        );
        frame(&ctx, &mut app, 0, vec![key(Key::Plus, false)]);
        assert_eq!((app.cameras[0].factor(), app.cameras[1].factor()), (1, 2));
        frame(&ctx, &mut app, 0, vec![key(Key::Num0, false)]);
        assert_eq!(app.cameras[1].factor(), 1);
    }
}
