mod annotations;
mod clipboard;
mod editor;
mod hub;
mod loupe;
mod magnifier;
mod picker;
mod ruler;
mod scanner;
mod zoom_camera;
mod zoom_draw;
mod zoom_window;

use crate::{
    APP_ID, APP_NAME,
    capture::{CaptureFrame, CaptureRegion, DesktopLayout},
    color::Rgb,
    config::STANDARD_PICKER_MAX_ZOOM_LEVEL,
    measurement::Point,
};
use anyhow::{Result, anyhow};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, Stroke, Vec2, ViewportBuilder};
use std::{
    process::{Command, Stdio},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use clipboard::copy_text;
pub use clipboard::serve_clipboard;
pub use editor::run_editor;
pub use hub::run_hub;
pub use magnifier::run_magnifier;
pub use picker::run_picker;
pub use ruler::run_ruler;
pub use scanner::run_scanner;
pub use zoom_draw::run_zoom_draw;

fn adjusted_zoom_level(current: i32, steps: i32, maximum: u8) -> i32 {
    current.saturating_add(steps).clamp(0, i32::from(maximum))
}

fn zoom_cell_size(level: i32) -> f32 {
    let level = level.max(0) as f32;
    let standard_max = f32::from(STANDARD_PICKER_MAX_ZOOM_LEVEL);
    if level <= standard_max {
        3.0 + level * 1.7
    } else {
        // Preserve the existing standard levels, then grow more gradually so
        // high custom levels remain usable without pushing the loupe off-screen.
        3.0 + standard_max * 1.7 + (level - standard_max).sqrt() * 1.7
    }
}

pub fn show_error(message: String) -> Result<()> {
    map_eframe(eframe::run_native(
        &format!("Error — {APP_NAME}"),
        native_options([620.0, 300.0]),
        Box::new(move |cc| {
            configure_style(&cc.egui_ctx);
            Ok(Box::new(ErrorApp { message }))
        }),
    ))
}

struct ErrorApp {
    message: String,
}

impl eframe::App for ErrorApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("PixelKit could not complete the request");
            ui.add_space(8.0);
            panel_frame().show(ui, |ui| {
                ui.label(&self.message);
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Copy details").clicked() {
                    copy_text(ctx, self.message.clone());
                }
                if ui.button("Close").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
    }
}

fn native_options(size: [f32; 2]) -> eframe::NativeOptions {
    native_options_with_min_size(size, [560.0, 420.0])
}

fn native_options_with_min_size(size: [f32; 2], min_size: [f32; 2]) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_title(APP_NAME)
            .with_inner_size(size)
            .with_min_inner_size(min_size)
            .with_icon(app_icon()),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct OverlayView {
    viewport_id: egui::ViewportId,
    region: CaptureRegion,
    position: Pos2,
    size: Vec2,
}

#[derive(Clone, Debug)]
struct OverlayPlan {
    views: Vec<OverlayView>,
    separate_monitor_windows: bool,
}

impl OverlayPlan {
    fn new(frame: &CaptureFrame) -> Self {
        // One monitor needs no per-monitor placement: the plain fullscreen
        // window covers it on any backend without a staging step.
        if let Some(layout) = &frame.desktop_layout
            && layout.monitors.len() > 1
            && layout.scale_factor.is_finite()
            && layout.scale_factor > 0.0
        {
            let views = monitor_overlay_views(layout);
            return Self {
                views,
                separate_monitor_windows: true,
            };
        }

        Self::single(frame)
    }

    fn single(frame: &CaptureFrame) -> Self {
        Self {
            views: vec![OverlayView {
                viewport_id: egui::ViewportId::ROOT,
                region: frame.full_region(),
                position: Pos2::ZERO,
                size: Vec2::new(frame.width as f32, frame.height as f32),
            }],
            separate_monitor_windows: false,
        }
    }

    /// The plan for a recaptured frame. A tool that started with one
    /// fullscreen window may be running on native Wayland, where per-monitor
    /// placement is impossible, so it never switches to monitor windows.
    fn recaptured(&self, frame: &CaptureFrame) -> Self {
        let plan = Self::new(frame);
        if plan.separate_monitor_windows && !self.separate_monitor_windows {
            Self::single(frame)
        } else {
            plan
        }
    }

    fn root(&self) -> OverlayView {
        self.views[0]
    }

    fn children(&self) -> &[OverlayView] {
        &self.views[1..]
    }

    fn child_viewport(&self, title: &str, transparent: bool, view: OverlayView) -> ViewportBuilder {
        debug_assert!(self.separate_monitor_windows);
        monitor_viewport(title, view)
            .with_transparent(transparent)
            .with_active(false)
    }

    fn apply_view_geometry(&self, ctx: &egui::Context, view: OverlayView) {
        let viewport = ctx.input(|input| input.viewport().clone());
        if self.separate_monitor_windows {
            // egui reports and applies window geometry with this window's
            // own scale, which can differ from the layout's scale on
            // mixed-DPI desktops.
            let target = monitor_target_rect(view.region, ctx.pixels_per_point());
            let on_target_monitor = viewport
                .outer_rect
                .is_some_and(|rect| target.contains(rect.center()));
            if viewport.fullscreen == Some(true) && on_target_monitor {
                return;
            }
            if viewport.fullscreen == Some(true) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
            if on_target_monitor {
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            } else {
                let staging = monitor_staging_rect(target);
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(staging.min));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(staging.size()));
            }
        } else if viewport.fullscreen != Some(true) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        }
    }
}

fn monitor_overlay_views(layout: &DesktopLayout) -> Vec<OverlayView> {
    let active = layout.active_monitor.min(layout.monitors.len() - 1);
    let order =
        std::iter::once(active).chain((0..layout.monitors.len()).filter(|index| *index != active));
    order
        .enumerate()
        .map(|(view_index, monitor_index)| {
            let region = layout.monitors[monitor_index];
            let scale = layout.scale_factor;
            OverlayView {
                viewport_id: if view_index == 0 {
                    egui::ViewportId::ROOT
                } else {
                    egui::ViewportId::from_hash_of((
                        "pixelkit-monitor-overlay",
                        region.x,
                        region.y,
                        region.width,
                        region.height,
                    ))
                },
                region,
                position: Pos2::new(region.x as f32 / scale, region.y as f32 / scale),
                size: Vec2::new(region.width as f32 / scale, region.height as f32 / scale),
            }
        })
        .collect()
}

/// Where a monitor overlay window waits before it goes fullscreen: half the
/// monitor, centered. Mutter keeps a non-fullscreen window entirely inside a
/// monitor's work area, so a window as large as a monitor with a top bar is
/// moved to another monitor and never reaches its target.
fn monitor_staging_rect(monitor: Rect) -> Rect {
    let size = (monitor.size() * 0.5).max(Vec2::splat(1.0));
    Rect::from_center_size(monitor.center(), size)
}

/// A monitor's physical capture region in the logical points of a window
/// whose scale is `pixels_per_point`.
fn monitor_target_rect(region: CaptureRegion, pixels_per_point: f32) -> Rect {
    let scale = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    Rect::from_min_size(
        Pos2::new(region.x as f32 / scale, region.y as f32 / scale),
        Vec2::new(region.width as f32 / scale, region.height as f32 / scale),
    )
}

fn monitor_viewport(title: &str, view: OverlayView) -> ViewportBuilder {
    let staging = monitor_staging_rect(Rect::from_min_size(view.position, view.size));
    // Not marked non-resizable: on X11 that pins min/max size hints to the
    // staging size and Mutter then refuses to make the window fullscreen.
    ViewportBuilder::default()
        .with_app_id(APP_ID)
        .with_title(title)
        .with_position(staging.min)
        .with_inner_size(staging.size())
        .with_decorations(false)
        .with_always_on_top()
        .with_icon(app_icon())
}

fn overlay_options(title: &str, plan: &OverlayPlan) -> eframe::NativeOptions {
    let viewport = if plan.separate_monitor_windows {
        monitor_viewport(title, plan.root()).with_active(true)
    } else {
        ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_title(title)
            .with_fullscreen(true)
            .with_decorations(false)
            .with_always_on_top()
            .with_active(true)
            .with_icon(app_icon())
    };
    let mut options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    if plan.separate_monitor_windows {
        options.event_loop_builder = Some(Box::new(|builder| {
            use winit::platform::x11::EventLoopBuilderExtX11 as _;
            builder.with_x11();
        }));
    }
    options
}

fn close_overlay(ctx: &egui::Context) {
    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
}

fn app_icon() -> Arc<egui::IconData> {
    static ICON: OnceLock<Arc<egui::IconData>> = OnceLock::new();
    ICON.get_or_init(|| {
        let image = image::load_from_memory(include_bytes!(
            "../../packaging/linux/io.github.Kuucheen.PixelKit.png"
        ))
        .expect("embedded PixelKit icon must be a valid PNG")
        .into_rgba8();
        let (width, height) = image.dimensions();
        Arc::new(egui::IconData {
            rgba: image.into_raw(),
            width,
            height,
        })
    })
    .clone()
}

fn map_eframe(result: eframe::Result) -> Result<()> {
    result.map_err(|error| anyhow!(error.to_string()))
}

fn configure_style(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = Vec2::new(10.0, 9.0);
        style.spacing.button_padding = Vec2::new(12.0, 7.0);
        style.visuals.widgets.inactive.corner_radius = CornerRadius::same(7);
        style.visuals.widgets.hovered.corner_radius = CornerRadius::same(7);
        style.visuals.widgets.active.corner_radius = CornerRadius::same(7);
        style.visuals.selection.bg_fill = Color32::from_rgb(0, 110, 210);
        style.visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    });
}

fn spawn_action(action: &str) -> Result<()> {
    let executable = std::env::current_exe()?;
    Command::new(executable)
        .arg(action)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()?;
    Ok(())
}

fn spawn_editor(color: Rgb) -> Result<()> {
    let executable = std::env::current_exe()?;
    Command::new(executable)
        .args(["color-editor", "--color", &color.hex()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()?;
    Ok(())
}

fn setting_control_height(ui: &egui::Ui, text_height: f32) -> f32 {
    let spacing = ui.spacing();
    (text_height.max(spacing.icon_width) + spacing.button_padding.y * 2.0)
        .max(spacing.interact_size.y)
}

/// Reserves a settings-control-height row before laying out its contents, so
/// mixed labels, combo boxes, checkboxes, and buttons share one vertical
/// center instead of growing the row after earlier widgets were positioned.
fn centered_setting_row<R>(
    ui: &mut egui::Ui,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let text_height = ui.text_style_height(&egui::TextStyle::Body);
    let control_height = setting_control_height(ui, text_height);
    ui.allocate_ui_with_layout(
        egui::vec2(0.0, control_height),
        egui::Layout::left_to_right(egui::Align::Center),
        add_contents,
    )
}

/// Gives a nested control the same interaction height reserved by
/// [`centered_setting_row`]. This matters for `ComboBox`, which creates an
/// additional horizontal child UI and otherwise positions its button low.
fn centered_setting_control<R>(
    ui: &mut egui::Ui,
    add_control: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let text_height = ui.text_style_height(&egui::TextStyle::Body);
    let control_height = setting_control_height(ui, text_height);
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = control_height;
        add_control(ui)
    })
}

/// Paints a label in a row that may also contain taller controls. Egui cannot
/// retroactively re-center an earlier label after a later button grows the
/// row, so reserve the control height before painting the text.
fn centered_setting_label(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = ui.visuals().text_color();
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let control_height = setting_control_height(ui, galley.size().y);
    let size = egui::vec2(galley.size().x.ceil(), control_height);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, ui.is_enabled(), text));
    if ui.is_rect_visible(rect) {
        let position = egui::pos2(rect.left(), rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(position, galley, color);
    }
    response
}

fn centered_setting_spinner(ui: &mut egui::Ui) -> egui::Response {
    let spinner_size = ui.spacing().interact_size.y;
    let text_height = ui.text_style_height(&egui::TextStyle::Body);
    let control_height = setting_control_height(ui, text_height);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(spinner_size, control_height),
        egui::Sense::hover(),
    );
    response.widget_info(|| egui::WidgetInfo::new(egui::Role::ProgressIndicator));
    egui::Spinner::new().size(spinner_size).paint_at(
        ui,
        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(spinner_size)),
    );
    response
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CaptureTileRegion {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

struct CaptureTextureTile {
    region: CaptureTileRegion,
    texture: egui::TextureHandle,
}

/// Renders a capture at its original resolution while respecting the GPU's
/// maximum size for any one texture. High-resolution and multi-monitor
/// captures are split into lossless tiles rather than downscaled.
struct TiledCaptureTexture {
    label: String,
    source_size: [u32; 2],
    tiles: Vec<CaptureTextureTile>,
}

impl TiledCaptureTexture {
    fn load(ctx: &egui::Context, label: impl Into<String>, frame: &CaptureFrame) -> Self {
        let label = label.into();
        let regions = capture_tile_regions(
            frame.width,
            frame.height,
            ctx.input(|input| input.max_texture_side),
        );
        let tiles = regions
            .into_iter()
            .enumerate()
            .map(|(index, region)| CaptureTextureTile {
                texture: ctx.load_texture(
                    format!("{label}-{index}"),
                    frame.egui_image_region(region.x, region.y, region.width, region.height),
                    egui::TextureOptions::NEAREST,
                ),
                region,
            })
            .collect();
        Self {
            label,
            source_size: [frame.width, frame.height],
            tiles,
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &CaptureFrame) {
        let regions = capture_tile_regions(
            frame.width,
            frame.height,
            ctx.input(|input| input.max_texture_side),
        );
        let can_reuse = self.source_size == [frame.width, frame.height]
            && self.tiles.len() == regions.len()
            && self
                .tiles
                .iter()
                .zip(&regions)
                .all(|(tile, region)| tile.region == *region);
        if !can_reuse {
            *self = Self::load(ctx, self.label.clone(), frame);
            return;
        }
        for tile in &mut self.tiles {
            let region = tile.region;
            tile.texture.set(
                frame.egui_image_region(region.x, region.y, region.width, region.height),
                egui::TextureOptions::NEAREST,
            );
        }
    }

    fn paint_region(&self, painter: &egui::Painter, target: Rect, source: CaptureRegion) {
        let source_left = source.x;
        let source_top = source.y;
        let source_right = source.x.saturating_add(source.width);
        let source_bottom = source.y.saturating_add(source.height);
        for tile in &self.tiles {
            let region = tile.region;
            let left = source_left.max(region.x);
            let top = source_top.max(region.y);
            let right = source_right.min(region.x.saturating_add(region.width));
            let bottom = source_bottom.min(region.y.saturating_add(region.height));
            if left >= right || top >= bottom {
                continue;
            }
            let tile_rect = Rect::from_min_max(
                Pos2::new(
                    target.left() + (left - source.x) as f32 / source.width as f32 * target.width(),
                    target.top() + (top - source.y) as f32 / source.height as f32 * target.height(),
                ),
                Pos2::new(
                    target.left()
                        + (right - source.x) as f32 / source.width as f32 * target.width(),
                    target.top()
                        + (bottom - source.y) as f32 / source.height as f32 * target.height(),
                ),
            );
            let uv = Rect::from_min_max(
                Pos2::new(
                    (left - region.x) as f32 / region.width as f32,
                    (top - region.y) as f32 / region.height as f32,
                ),
                Pos2::new(
                    (right - region.x) as f32 / region.width as f32,
                    (bottom - region.y) as f32 / region.height as f32,
                ),
            );
            painter.image(tile.texture.id(), tile_rect, uv, Color32::WHITE);
        }
    }
}

fn capture_tile_regions(
    width: u32,
    height: u32,
    max_texture_side: usize,
) -> Vec<CaptureTileRegion> {
    let side = u32::try_from(max_texture_side).unwrap_or(u32::MAX).max(1);
    let mut regions = Vec::new();
    let mut y = 0;
    while y < height {
        let tile_height = side.min(height - y);
        let mut x = 0;
        while x < width {
            let tile_width = side.min(width - x);
            regions.push(CaptureTileRegion {
                x,
                y,
                width: tile_width,
                height: tile_height,
            });
            x += tile_width;
        }
        y += tile_height;
    }
    regions
}

const SMOOTH_WHEEL_EVENT_LIMIT: f32 = 80.0;
const SMOOTH_WHEEL_STEP_POINTS: f32 = 36.0;
const SMOOTH_ZOOM_STEP_POINTS: f32 = 54.0;
const SMOOTH_ZOOM_COOLDOWN: Duration = Duration::from_millis(120);

/// Tracks raw scroll events for discrete zoom levels so notched mouse wheels
/// stay instant while continuous trackpad gestures step predictably instead of
/// jumping straight to maximum zoom on one flick.
#[derive(Debug, Default)]
struct PacedWheelTracker {
    smooth_remainder: f32,
    last_smooth_direction: i32,
    last_smooth_step: Option<Instant>,
}

impl PacedWheelTracker {
    fn steps(&mut self, ctx: &egui::Context, now: Instant) -> i32 {
        let events = raw_wheel_events(ctx);
        events
            .into_iter()
            .map(|(unit, delta)| self.event_steps(unit, delta, now))
            .sum()
    }

    fn event_steps(&mut self, unit: egui::MouseWheelUnit, delta: f32, now: Instant) -> i32 {
        if !delta.is_finite() || delta == 0.0 {
            return 0;
        }
        if unit != egui::MouseWheelUnit::Point || delta.abs() >= SMOOTH_WHEEL_EVENT_LIMIT {
            self.smooth_remainder = 0.0;
            self.last_smooth_direction = 0;
            self.last_smooth_step = None;
            return delta.signum() as i32;
        }
        let direction = delta.signum() as i32;
        if self.last_smooth_direction != 0 && self.last_smooth_direction != direction {
            self.smooth_remainder = 0.0;
            self.last_smooth_step = None;
        }
        self.last_smooth_direction = direction;
        if self
            .last_smooth_step
            .is_some_and(|last| now.saturating_duration_since(last) < SMOOTH_ZOOM_COOLDOWN)
        {
            return 0;
        }
        self.smooth_remainder += delta;
        if self.smooth_remainder.abs() >= SMOOTH_ZOOM_STEP_POINTS {
            self.smooth_remainder = 0.0;
            self.last_smooth_step = Some(now);
            return direction;
        }
        0
    }
}

fn raw_wheel_events(ctx: &egui::Context) -> Vec<(egui::MouseWheelUnit, f32)> {
    ctx.input(|input| {
        input
            .events
            .iter()
            .filter_map(|event| match event {
                egui::Event::MouseWheel { unit, delta, .. } if delta.y != 0.0 => {
                    Some((*unit, delta.y))
                }
                _ => None,
            })
            .collect()
    })
}

/// Converts raw wheel events into intentional, device-independent steps.
/// Egui deliberately smooths notched mouse wheels over several frames; that is
/// pleasant for scrolling, but would turn one notch into many zoom changes.
fn wheel_steps(ctx: &egui::Context, smooth_remainder: &mut f32) -> i32 {
    raw_wheel_events(ctx)
        .into_iter()
        .map(|(unit, delta)| wheel_event_steps(unit, delta, smooth_remainder))
        .sum()
}

fn wheel_event_steps(unit: egui::MouseWheelUnit, delta: f32, smooth_remainder: &mut f32) -> i32 {
    if !delta.is_finite() || delta == 0.0 {
        return 0;
    }
    if unit != egui::MouseWheelUnit::Point || delta.abs() >= SMOOTH_WHEEL_EVENT_LIMIT {
        *smooth_remainder = 0.0;
        return delta.signum() as i32;
    }
    if *smooth_remainder != 0.0 && smooth_remainder.signum() != delta.signum() {
        *smooth_remainder = 0.0;
    }
    *smooth_remainder += delta;
    let steps = (*smooth_remainder / SMOOTH_WHEEL_STEP_POINTS).trunc() as i32;
    *smooth_remainder -= steps as f32 * SMOOTH_WHEEL_STEP_POINTS;
    steps
}

/// The modifiers held when `key` was pressed this frame. Unlike
/// `InputState::modifiers`, which only has the state after the frame's last
/// event, this still sees a modifier tapped and released within one frame.
fn key_press_modifiers(events: &[egui::Event], key: egui::Key) -> Option<egui::Modifiers> {
    events.iter().rev().find_map(|event| match event {
        egui::Event::Key {
            key: pressed_key,
            pressed: true,
            modifiers,
            ..
        } if *pressed_key == key => Some(*modifiers),
        _ => None,
    })
}

/// The modifiers held when `button` was released this frame. See
/// [`key_press_modifiers`].
fn button_release_modifiers(
    events: &[egui::Event],
    button: egui::PointerButton,
) -> Option<egui::Modifiers> {
    events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton {
            button: released_button,
            pressed: false,
            modifiers,
            ..
        } if *released_button == button => Some(*modifiers),
        _ => None,
    })
}

/// Where the arrow keys pressed this frame move `point`: one pixel each, or
/// ten with Shift, kept inside the capture. `None` without an arrow key.
fn arrow_key_target(ctx: &egui::Context, mut point: Point, frame: &CaptureFrame) -> Option<Point> {
    let [left, right, up, down] = ctx.input(|input| {
        [
            egui::Key::ArrowLeft,
            egui::Key::ArrowRight,
            egui::Key::ArrowUp,
            egui::Key::ArrowDown,
        ]
        .map(|key| {
            key_press_modifiers(&input.events, key)
                .map(|modifiers| if modifiers.shift { 10 } else { 1 })
        })
    });
    left.or(right).or(up).or(down)?;
    point.x = point.x.saturating_sub(left.unwrap_or(0));
    point.x = (point.x + right.unwrap_or(0)).min(frame.width - 1);
    point.y = point.y.saturating_sub(up.unwrap_or(0));
    point.y = (point.y + down.unwrap_or(0)).min(frame.height - 1);
    Some(point)
}

fn color32(color: Rgb) -> Color32 {
    Color32::from_rgb(color.r, color.g, color.b)
}

fn contrasting_text(color: Rgb) -> Color32 {
    let luminance =
        0.2126 * f32::from(color.r) + 0.7152 * f32::from(color.g) + 0.0722 * f32::from(color.b);
    if luminance > 145.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

fn parse_rgba(value: &str) -> Option<Color32> {
    let [r, g, b, a] = parse_rgba_bytes(value)?;
    Some(Color32::from_rgba_unmultiplied(r, g, b, a))
}

fn parse_rgba_bytes(value: &str) -> Option<[u8; 4]> {
    let value = value.trim().trim_start_matches('#');
    if value.len() != 6 && value.len() != 8 {
        return None;
    }
    let r = u8::from_str_radix(&value[0..2], 16).ok()?;
    let g = u8::from_str_radix(&value[2..4], 16).ok()?;
    let b = u8::from_str_radix(&value[4..6], 16).ok()?;
    let a = if value.len() == 8 {
        u8::from_str_radix(&value[6..8], 16).ok()?
    } else {
        255
    };
    Some([r, g, b, a])
}

fn format_rgba_hex([r, g, b, a]: [u8; 4]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

#[derive(Clone, Copy)]
struct RgbaPickerState {
    rgba: [u8; 4],
    hsva: egui::ecolor::Hsva,
}

fn rgba_color_picker_button(ui: &mut egui::Ui, rgba: &mut [u8; 4]) -> egui::Response {
    const CONTENT_WIDTH: f32 = 340.0;
    const CHANNEL_WIDTH: f32 = 64.0;

    let [r, g, b, a] = *rgba;
    let color = Color32::from_rgba_unmultiplied(r, g, b, a);
    let (rect, mut response) =
        ui.allocate_exact_size(ui.spacing().interact_size, egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::ColorWell,
            ui.is_enabled(),
            "Choose a color and opacity",
        )
    });

    let popup_id = response.id.with("popup");
    let open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    if ui.is_rect_visible(rect) {
        let visuals = if open {
            &ui.visuals().widgets.open
        } else {
            ui.style().interact(&response)
        };
        let rect = rect.expand(visuals.expansion);
        egui::color_picker::show_color_at(ui.painter(), color, rect.shrink(1.0));
        ui.painter().rect_stroke(
            rect,
            visuals.corner_radius.at_most(2),
            (1.0, visuals.bg_fill),
            egui::StrokeKind::Inside,
        );
    }

    let state_id = response.id.with("hsva");
    let mut hsva = ui.ctx().data_mut(|data| {
        data.get_temp::<RgbaPickerState>(state_id)
            .filter(|state| state.rgba == *rgba)
            .map(|state| state.hsva)
            .unwrap_or_else(|| egui::ecolor::Hsva::from_srgba_unmultiplied(*rgba))
    });

    egui::Popup::from_toggle_button_response(&response)
        .id(popup_id)
        .kind(egui::PopupKind::Popup)
        .info(egui::UiStackInfo::new(egui::UiKind::Picker))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.spacing_mut().slider_width = CONTENT_WIDTH;
            ui.spacing_mut().interact_size.x = CHANNEL_WIDTH;
            ui.spacing_mut().button_padding.x = 6.0;
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.style_mut().drag_value_text_style = egui::TextStyle::Monospace;
            if egui::color_picker::color_picker_hsva_2d(
                ui,
                &mut hsva,
                egui::color_picker::Alpha::OnlyBlend,
            ) {
                response.mark_changed();
            }
        });

    if response.changed() {
        *rgba = hsva.to_srgba_unmultiplied();
    }
    ui.ctx().data_mut(|data| {
        data.insert_temp(state_id, RgbaPickerState { rgba: *rgba, hsva });
    });
    response.on_hover_text("Choose a color and opacity")
}

fn rgba_hex_input(ui: &mut egui::Ui, value: &mut String) -> egui::Response {
    ui.horizontal(|ui| {
        let text_response = ui.text_edit_singleline(value);
        let mut rgba = parse_rgba_bytes(value).unwrap_or([0, 0, 0, 0]);
        let picker_response = rgba_color_picker_button(ui, &mut rgba);
        if picker_response.changed() {
            *value = format_rgba_hex(rgba);
        }
        text_response.union(picker_response)
    })
    .inner
}

fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(Color32::from_black_alpha(22))
        .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(24)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_modifiers_survive_a_release_in_the_same_frame() {
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        let click = |pressed, modifiers| egui::Event::PointerButton {
            pos: Pos2::ZERO,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        let events = [
            key(egui::Key::Num2, true, egui::Modifiers::CTRL),
            key(egui::Key::Num2, false, egui::Modifiers::CTRL),
            click(true, egui::Modifiers::SHIFT),
            click(false, egui::Modifiers::SHIFT),
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            key(egui::Key::Num3, false, egui::Modifiers::CTRL),
        ];
        assert_eq!(
            key_press_modifiers(&events, egui::Key::Num2),
            Some(egui::Modifiers::CTRL)
        );
        assert_eq!(key_press_modifiers(&events, egui::Key::Num3), None);
        assert_eq!(
            button_release_modifiers(&events, egui::PointerButton::Primary),
            Some(egui::Modifiers::SHIFT)
        );
        assert_eq!(
            button_release_modifiers(&events, egui::PointerButton::Secondary),
            None
        );
    }

    #[test]
    fn monitor_staging_rect_fits_inside_its_monitor_work_area() {
        // Two side-by-side 1920x1080 monitors where only the left one has a
        // 32 px top bar (GNOME). A staged window must sit entirely inside its
        // own monitor's work area so Mutter does not relocate it.
        let layout = DesktopLayout {
            width: 3840,
            height: 1080,
            scale_factor: 1.0,
            monitors: vec![
                CaptureRegion {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
                CaptureRegion {
                    x: 1920,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
            ],
            active_monitor: 0,
        };
        for view in monitor_overlay_views(&layout) {
            let monitor = Rect::from_min_size(view.position, view.size);
            let work_area = Rect::from_min_max(monitor.min + Vec2::new(0.0, 32.0), monitor.max);
            let staging = monitor_staging_rect(monitor);
            assert!(
                work_area.contains_rect(staging),
                "{staging:?} outside {work_area:?}"
            );
            assert!(monitor.contains(staging.center()));
        }
    }

    #[test]
    fn monitor_targets_follow_each_window_scale() {
        let right = CaptureRegion {
            x: 3840,
            y: 0,
            width: 1920,
            height: 1080,
        };
        // A 1x window and a 2x window must each compare against the same
        // physical monitor expressed in their own logical points.
        assert_eq!(
            monitor_target_rect(right, 1.0),
            Rect::from_min_size(Pos2::new(3840.0, 0.0), Vec2::new(1920.0, 1080.0))
        );
        assert_eq!(
            monitor_target_rect(right, 2.0),
            Rect::from_min_size(Pos2::new(1920.0, 0.0), Vec2::new(960.0, 540.0))
        );
        assert_eq!(
            monitor_target_rect(right, 0.0),
            monitor_target_rect(right, 1.0)
        );
    }

    #[test]
    fn single_monitor_and_recaptured_wayland_plans_stay_one_window() {
        let monitor = |x| CaptureRegion {
            x,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let frame = |monitors: Vec<CaptureRegion>| CaptureFrame {
            width: 1920 * monitors.len() as u32,
            height: 1080,
            rgba: Vec::new(),
            dpi: 96.0,
            backend: crate::capture::CaptureBackend::Portal,
            desktop_layout: Some(DesktopLayout {
                width: 1920 * monitors.len() as u32,
                height: 1080,
                scale_factor: 1.0,
                monitors,
                active_monitor: 0,
            }),
        };
        let single = OverlayPlan::new(&frame(vec![monitor(0)]));
        assert!(!single.separate_monitor_windows);
        let dual = frame(vec![monitor(0), monitor(1920)]);
        assert!(OverlayPlan::new(&dual).separate_monitor_windows);
        assert!(!single.recaptured(&dual).separate_monitor_windows);
        assert!(
            OverlayPlan::new(&dual)
                .recaptured(&dual)
                .separate_monitor_windows
        );
    }

    #[test]
    fn rgba_hex_round_trip_preserves_alpha_and_transparent_rgb() {
        for rgba in [[255, 69, 0, 128], [255, 69, 0, 0], [0, 0, 0, 255]] {
            assert_eq!(parse_rgba_bytes(&format_rgba_hex(rgba)), Some(rgba));
        }
        assert_eq!(parse_rgba_bytes("#FF4500"), Some([255, 69, 0, 255]));
    }

    #[test]
    fn centered_setting_row_aligns_mixed_controls() {
        egui::__run_test_ui(|ui| {
            ui.spacing_mut().button_padding = egui::vec2(12.0, 7.0);
            let controls = centered_setting_row(ui, |ui| {
                let spinner = centered_setting_spinner(ui);
                let combo = centered_setting_control(ui, |ui| {
                    egui::ComboBox::from_id_salt("centered-combo-test")
                        .selected_text("Detected codes")
                        .show_ui(ui, |_| {})
                        .response
                })
                .inner;
                let button = ui.button("Close");
                (spinner.rect, combo.rect, button.rect)
            });
            let (spinner, combo, button) = controls.inner;
            assert!((spinner.center().y - combo.center().y).abs() <= 0.5);
            assert!((button.center().y - combo.center().y).abs() <= 0.5);
        });
    }

    #[test]
    fn capture_tiles_cover_the_full_image_without_scaling() {
        let regions = capture_tile_regions(5, 3, 2);
        assert_eq!(regions.len(), 6);
        assert!(
            regions
                .iter()
                .all(|region| region.width <= 2 && region.height <= 2)
        );
        assert_eq!(
            regions
                .iter()
                .map(|region| region.width * region.height)
                .sum::<u32>(),
            15
        );
        assert_eq!(
            regions.last(),
            Some(&CaptureTileRegion {
                x: 4,
                y: 2,
                width: 1,
                height: 1,
            })
        );
    }

    #[test]
    fn active_monitor_becomes_the_root_overlay_at_native_scale() {
        let left = CaptureRegion {
            x: 0,
            y: 0,
            width: 2240,
            height: 1400,
        };
        let right = CaptureRegion {
            x: 2240,
            y: 0,
            width: 2880,
            height: 1620,
        };
        let views = monitor_overlay_views(&DesktopLayout {
            width: 5120,
            height: 1620,
            scale_factor: 1.5,
            monitors: vec![left, right],
            active_monitor: 1,
        });
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].viewport_id, egui::ViewportId::ROOT);
        assert_eq!(views[0].region, right);
        assert_eq!(views[0].position, Pos2::new(2240.0 / 1.5, 0.0));
        assert_eq!(views[0].size, Vec2::new(1920.0, 1080.0));
        assert_eq!(views[1].region, left);
    }

    #[test]
    fn missing_monitor_layout_keeps_one_full_capture_view() {
        let frame = CaptureFrame {
            width: 5120,
            height: 1620,
            rgba: Vec::new(),
            dpi: 96.0,
            backend: crate::capture::CaptureBackend::Portal,
            desktop_layout: None,
        };
        let plan = OverlayPlan::new(&frame);
        assert!(!plan.separate_monitor_windows);
        assert_eq!(plan.views.len(), 1);
        assert_eq!(plan.root().region, frame.full_region());
    }

    #[test]
    fn notched_wheel_event_is_exactly_one_step() {
        let mut remainder = 0.0;
        assert_eq!(
            wheel_event_steps(egui::MouseWheelUnit::Point, 120.0, &mut remainder),
            1
        );
        assert_eq!(
            wheel_event_steps(egui::MouseWheelUnit::Line, -3.0, &mut remainder),
            -1
        );
    }

    #[test]
    fn smooth_touchpad_events_accumulate_gradually() {
        let mut remainder = 0.0;
        assert_eq!(
            wheel_event_steps(egui::MouseWheelUnit::Point, 12.0, &mut remainder),
            0
        );
        assert_eq!(
            wheel_event_steps(egui::MouseWheelUnit::Point, 12.0, &mut remainder),
            0
        );
        assert_eq!(
            wheel_event_steps(egui::MouseWheelUnit::Point, 12.0, &mut remainder),
            1
        );
        assert_eq!(remainder, 0.0);
    }

    #[test]
    fn paced_zoom_absorbs_trackpad_flick_bursts_while_keeping_notches_instant() {
        let mut tracker = PacedWheelTracker::default();
        let t0 = Instant::now();

        // A single brisk trackpad flick sending 10 rapid events of +20pt (= +200pt)
        // steps once instead of jumping straight to maximum zoom.
        let mut steps = 0;
        for i in 0..10 {
            steps += tracker.event_steps(
                egui::MouseWheelUnit::Point,
                20.0,
                t0 + Duration::from_millis(i * 8),
            );
        }
        assert_eq!(steps, 1);

        // Continuing to scroll after the cooldown cleanly advances the next step.
        let t_next = t0 + Duration::from_millis(200);
        assert_eq!(
            tracker.event_steps(egui::MouseWheelUnit::Point, 30.0, t_next),
            0
        );
        assert_eq!(
            tracker.event_steps(
                egui::MouseWheelUnit::Point,
                30.0,
                t_next + Duration::from_millis(8)
            ),
            1
        );

        // Reversing direction immediately drops the cooldown so zooming back out feels crisp.
        assert_eq!(
            tracker.event_steps(
                egui::MouseWheelUnit::Point,
                -54.0,
                t_next + Duration::from_millis(16)
            ),
            -1
        );

        // Notched mouse wheel events are never throttled.
        assert_eq!(
            tracker.event_steps(
                egui::MouseWheelUnit::Line,
                1.0,
                t_next + Duration::from_millis(20)
            ),
            1
        );
        assert_eq!(
            tracker.event_steps(
                egui::MouseWheelUnit::Line,
                1.0,
                t_next + Duration::from_millis(25)
            ),
            1
        );
    }
}
