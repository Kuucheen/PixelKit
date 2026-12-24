use crate::color::{FORMAT_NAMES, Rgb, default_format};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub const STANDARD_PICKER_MAX_ZOOM_LEVEL: u8 = 5;
pub const MIN_ZOOM_WINDOW_MAX_LEVEL: u8 = 2;
pub const STANDARD_ZOOM_WINDOW_MAX_LEVEL: u8 = 4;
pub const MAX_ZOOM_WINDOW_MAX_LEVEL: u8 = 6;
pub const ZOOM_WINDOW_MAX_LEVELS: [u8; 5] = [2, 3, 4, 5, 6];
pub const MAX_PICKER_MAX_ZOOM_LEVEL: u8 = 255;
pub const MAX_MAGNIFIER_ZOOM_LEVEL: u8 = 255;
pub const MAGNIFIER_GRID_SIZES: [u8; 9] = [5, 7, 9, 11, 13, 15, 17, 19, 21];
pub const DEFAULT_SCANNER_HIGHLIGHT_COLOR: &str = "#16CFC0FF";
/// Zoom & Draw factors. Whole numbers only, so nearest-neighbor sampling draws
/// every captured pixel at the same size.
pub const ZOOM_DRAW_FACTORS: [u8; 10] = [1, 2, 3, 4, 5, 6, 8, 10, 12, 16];
pub const MAX_ZOOM_DRAW_LINE_WIDTH: u8 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ActivationAction {
    Editor,
    #[default]
    Picker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ClickAction {
    #[default]
    PickThenEditor,
    PickAndClose,
    Close,
}

impl ClickAction {
    pub const ALL: [Self; 3] = [Self::PickThenEditor, Self::PickAndClose, Self::Close];
    pub const fn label(self) -> &'static str {
        match self {
            Self::PickThenEditor => "Pick color, then open editor",
            Self::PickAndClose => "Pick color and close",
            Self::Close => "Close without picking",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EditorView {
    Compact,
    #[default]
    Full,
}

impl EditorView {
    pub const ALL: [Self; 2] = [Self::Compact, Self::Full];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Compact => "Compact",
            Self::Full => "Full editor",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EditorViewSwitchPosition {
    #[default]
    Centered,
    TopLeft,
}

impl EditorViewSwitchPosition {
    pub const ALL: [Self; 2] = [Self::Centered, Self::TopLeft];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Centered => "Keep window centered",
            Self::TopLeft => "Keep top-left corner",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RulerMode {
    #[default]
    Bounds,
    Spacing,
    Horizontal,
    Vertical,
}

impl RulerMode {
    pub const ALL: [Self; 4] = [
        Self::Bounds,
        Self::Spacing,
        Self::Horizontal,
        Self::Vertical,
    ];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Bounds => "Bounds",
            Self::Spacing => "Spacing",
            Self::Horizontal => "Horizontal spacing",
            Self::Vertical => "Vertical spacing",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    #[default]
    Pixels,
    Inches,
    Centimetres,
    Millimetres,
}

impl Unit {
    pub const ALL: [Self; 4] = [
        Self::Pixels,
        Self::Inches,
        Self::Centimetres,
        Self::Millimetres,
    ];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pixels => "Pixels",
            Self::Inches => "Inches",
            Self::Centimetres => "Centimetres",
            Self::Millimetres => "Millimetres",
        }
    }
    pub const fn abbreviation(self) -> &'static str {
        match self {
            Self::Pixels => "px",
            Self::Inches => "in",
            Self::Centimetres => "cm",
            Self::Millimetres => "mm",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FormatSetting {
    pub name: String,
    pub enabled: bool,
    pub template: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PickerSettings {
    pub shortcut: String,
    pub activation_action: ActivationAction,
    pub loupe_style: LoupeStyle,
    pub copied_format: String,
    pub primary_click: ClickAction,
    pub middle_click: ClickAction,
    pub secondary_click: ClickAction,
    pub change_cursor: bool,
    pub show_copied_value: bool,
    pub show_color_name: bool,
    pub color_name_position: ColorNamePosition,
    pub zoom_window_max_level: u8,
    pub use_standard_zoom_range: bool,
    pub maximum_zoom_level: u8,
    pub history_limit: usize,
    pub default_editor_view: EditorView,
    pub editor_view_switch_position: EditorViewSwitchPosition,
    pub single_editor_instance: bool,
    pub formats: Vec<FormatSetting>,
    /// Let the portal show its target selector. This may add an extra prompt,
    /// but is useful on multi-monitor Wayland sessions.
    pub interactive_portal: bool,
}

impl Default for PickerSettings {
    fn default() -> Self {
        Self {
            shortcut: "Super+Shift+C".into(),
            activation_action: ActivationAction::Picker,
            loupe_style: LoupeStyle::ZoomWindow,
            copied_format: "HEX".into(),
            primary_click: ClickAction::PickThenEditor,
            middle_click: ClickAction::PickAndClose,
            secondary_click: ClickAction::Close,
            change_cursor: false,
            show_copied_value: true,
            show_color_name: false,
            color_name_position: ColorNamePosition::BelowCopiedValue,
            zoom_window_max_level: STANDARD_ZOOM_WINDOW_MAX_LEVEL,
            use_standard_zoom_range: true,
            maximum_zoom_level: STANDARD_PICKER_MAX_ZOOM_LEVEL,
            history_limit: 20,
            default_editor_view: EditorView::Compact,
            editor_view_switch_position: EditorViewSwitchPosition::Centered,
            single_editor_instance: true,
            formats: FORMAT_NAMES
                .iter()
                .map(|name| FormatSetting {
                    name: (*name).into(),
                    enabled: matches!(*name, "HEX" | "RGB" | "HSL"),
                    template: default_format(name).into(),
                })
                .collect(),
            interactive_portal: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ColorNamePosition {
    AboveCopiedValue,
    #[default]
    BelowCopiedValue,
}

impl ColorNamePosition {
    pub const ALL: [Self; 2] = [Self::AboveCopiedValue, Self::BelowCopiedValue];

    pub const fn label(self) -> &'static str {
        match self {
            Self::AboveCopiedValue => "Above copied value",
            Self::BelowCopiedValue => "Below copied value",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LoupeStyle {
    #[serde(
        alias = "power_toys_zoom",
        alias = "powertoys_zoom",
        alias = "power_toys",
        alias = "powertoys"
    )]
    ZoomWindow,
    #[serde(alias = "picker_tooltip")]
    Tooltip,
    #[default]
    Centered,
}

impl LoupeStyle {
    pub const ALL: [Self; 3] = [Self::ZoomWindow, Self::Tooltip, Self::Centered];

    pub const fn label(self) -> &'static str {
        match self {
            Self::ZoomWindow => "Zoom window",
            Self::Tooltip => "Tooltip",
            Self::Centered => "Centered on pointer",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MagnifierSettings {
    pub shortcut: String,
    pub style: LoupeStyle,
    pub zoom_window_max_level: u8,
    pub initial_zoom_level: u8,
    pub maximum_zoom_level: u8,
    pub grid_size: u8,
    pub change_cursor: bool,
    /// Let the portal show its target selector. This may add an extra prompt,
    /// but is useful on multi-monitor Wayland sessions.
    pub interactive_portal: bool,
}

impl Default for MagnifierSettings {
    fn default() -> Self {
        Self {
            shortcut: "Super+Shift+Z".into(),
            style: LoupeStyle::Centered,
            zoom_window_max_level: STANDARD_ZOOM_WINDOW_MAX_LEVEL,
            initial_zoom_level: 2,
            maximum_zoom_level: STANDARD_PICKER_MAX_ZOOM_LEVEL,
            grid_size: 13,
            change_cursor: false,
            interactive_portal: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PenColor {
    #[default]
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    White,
    Black,
}

impl PenColor {
    pub const ALL: [Self; 7] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Blue,
        Self::White,
        Self::Black,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Red => "Red",
            Self::Orange => "Orange",
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::White => "White",
            Self::Black => "Black",
        }
    }

    pub const fn rgb(self) -> Rgb {
        match self {
            Self::Red => Rgb::new(255, 59, 48),
            Self::Orange => Rgb::new(255, 149, 0),
            Self::Yellow => Rgb::new(255, 214, 10),
            Self::Green => Rgb::new(40, 205, 65),
            Self::Blue => Rgb::new(10, 132, 255),
            Self::White => Rgb::new(255, 255, 255),
            Self::Black => Rgb::new(0, 0, 0),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ZoomDrawSettings {
    pub shortcut: String,
    /// One of [`ZOOM_DRAW_FACTORS`].
    pub initial_zoom: u8,
    pub pen_color: PenColor,
    /// In logical points at the zoom the line is drawn at.
    pub line_width: u8,
    /// Let the portal show its target selector. This may add an extra prompt,
    /// but is useful on multi-monitor Wayland sessions.
    pub interactive_portal: bool,
}

impl Default for ZoomDrawSettings {
    fn default() -> Self {
        Self {
            shortcut: "Super+Shift+D".into(),
            initial_zoom: 2,
            pen_color: PenColor::Red,
            line_width: 5,
            interactive_portal: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScannerSettings {
    pub shortcut: String,
    /// RGBA in CSS notation. Alpha is honored by detection outlines, fills,
    /// and number badges.
    pub highlight_color: String,
    /// Let the portal show its target selector. This may add an extra prompt,
    /// but is useful on multi-monitor Wayland sessions.
    pub interactive_portal: bool,
}

impl Default for ScannerSettings {
    fn default() -> Self {
        Self {
            shortcut: "Super+Shift+Q".into(),
            highlight_color: DEFAULT_SCANNER_HIGHLIGHT_COLOR.into(),
            interactive_portal: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RulerSettings {
    pub shortcut: String,
    pub default_mode: RulerMode,
    pub continuous_capture: bool,
    pub draw_feet_on_cross: bool,
    pub per_color_channel_edge_detection: bool,
    pub pixel_tolerance: u8,
    /// RGBA in CSS notation. Alpha is honored by the overlay.
    pub cross_color: String,
    pub units: Unit,
    /// Used when monitor physical dimensions are unavailable through a portal.
    pub fallback_dpi: f32,
    pub interactive_portal: bool,
}

impl Default for RulerSettings {
    fn default() -> Self {
        Self {
            shortcut: "Super+Shift+M".into(),
            default_mode: RulerMode::Bounds,
            continuous_capture: false,
            draw_feet_on_cross: true,
            per_color_channel_edge_detection: false,
            pixel_tolerance: 30,
            cross_color: "#FF4500FF".into(),
            units: Unit::Pixels,
            fallback_dpi: 96.0,
            interactive_portal: false,
        }
    }
}

/// Settings shared by every tool that captures the screen.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    /// Hide the pointer while a silent Wayland screenshot is taken.
    pub hide_cursor: bool,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self { hide_cursor: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    pub capture: CaptureSettings,
    pub picker: PickerSettings,
    pub magnifier: MagnifierSettings,
    pub zoom_draw: ZoomDrawSettings,
    pub scanner: ScannerSettings,
    pub ruler: RulerSettings,
}

impl Settings {
    pub fn load() -> Result<Self> {
        let path = settings_path()?;
        if !path.exists() {
            let settings = Self::default();
            settings.save()?;
            return Ok(settings);
        }
        let bytes =
            fs::read(&path).with_context(|| format!("failed to read {}", path.display()))?;
        let mut settings: Self = serde_json::from_slice(&bytes)
            .with_context(|| format!("invalid settings in {}", path.display()))?;
        settings.normalize();
        Ok(settings)
    }

    pub fn load_or_default() -> Self {
        Self::load().unwrap_or_else(|error| {
            eprintln!("PixelKit: {error:#}");
            Self::default()
        })
    }

    pub fn save(&self) -> Result<()> {
        atomic_json_write(&settings_path()?, self)
    }

    pub fn normalize(&mut self) {
        self.picker.history_limit = self.picker.history_limit.clamp(1, 10_000);
        self.picker.zoom_window_max_level = self
            .picker
            .zoom_window_max_level
            .clamp(MIN_ZOOM_WINDOW_MAX_LEVEL, MAX_ZOOM_WINDOW_MAX_LEVEL);
        self.picker.maximum_zoom_level = self
            .picker
            .maximum_zoom_level
            .clamp(1, MAX_PICKER_MAX_ZOOM_LEVEL);
        self.magnifier.zoom_window_max_level = self
            .magnifier
            .zoom_window_max_level
            .clamp(MIN_ZOOM_WINDOW_MAX_LEVEL, MAX_ZOOM_WINDOW_MAX_LEVEL);
        self.magnifier.maximum_zoom_level = self
            .magnifier
            .maximum_zoom_level
            .clamp(1, MAX_MAGNIFIER_ZOOM_LEVEL);
        self.magnifier.initial_zoom_level = self
            .magnifier
            .initial_zoom_level
            .clamp(1, self.magnifier.maximum_zoom_level);
        if !MAGNIFIER_GRID_SIZES.contains(&self.magnifier.grid_size) {
            self.magnifier.grid_size = MagnifierSettings::default().grid_size;
        }
        if !ZOOM_DRAW_FACTORS.contains(&self.zoom_draw.initial_zoom) {
            self.zoom_draw.initial_zoom = ZoomDrawSettings::default().initial_zoom;
        }
        self.zoom_draw.line_width = self.zoom_draw.line_width.clamp(1, MAX_ZOOM_DRAW_LINE_WIDTH);
        self.ruler.fallback_dpi = self.ruler.fallback_dpi.clamp(20.0, 1000.0);
        for name in FORMAT_NAMES {
            if !self.picker.formats.iter().any(|item| item.name == name) {
                self.picker.formats.push(FormatSetting {
                    name: name.into(),
                    enabled: false,
                    template: default_format(name).into(),
                });
            }
        }
        if !self
            .picker
            .formats
            .iter()
            .any(|item| item.name == self.picker.copied_format)
        {
            self.picker.copied_format = "HEX".into();
        }
    }

    pub fn selected_format(&self) -> &str {
        self.picker
            .formats
            .iter()
            .find(|item| item.name == self.picker.copied_format)
            .map(|item| item.template.as_str())
            .unwrap_or_else(|| default_format("HEX"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct History {
    pub colors: Vec<Rgb>,
}

impl History {
    pub fn load() -> Result<Self> {
        let path = history_path()?;
        if !path.exists() {
            return Ok(Self::default());
        }
        serde_json::from_slice(&fs::read(&path)?)
            .with_context(|| format!("invalid color history in {}", path.display()))
    }

    pub fn load_or_default() -> Self {
        Self::load().unwrap_or_default()
    }

    pub fn push(&mut self, color: Rgb, limit: usize) -> Result<()> {
        self.colors.retain(|item| *item != color);
        self.colors.insert(0, color);
        self.colors.truncate(limit.max(1));
        self.save()
    }

    pub fn save(&self) -> Result<()> {
        atomic_json_write(&history_path()?, self)
    }
}

pub fn config_dir() -> Result<PathBuf> {
    xdg_dir("XDG_CONFIG_HOME", ".config").map(|path| path.join("pixelkit"))
}
pub fn data_dir() -> Result<PathBuf> {
    xdg_dir("XDG_DATA_HOME", ".local/share").map(|path| path.join("pixelkit"))
}
pub fn settings_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("settings.json"))
}
pub fn history_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("history.json"))
}

fn xdg_dir(variable: &str, fallback: &str) -> Result<PathBuf> {
    if let Some(value) = env::var_os(variable).filter(|value| !value.is_empty()) {
        return Ok(value.into());
    }
    let home = env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(fallback))
}

fn atomic_json_write(path: &Path, value: &impl Serialize) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(value)?;
    fs::write(&temporary, bytes)
        .with_context(|| format!("failed to write {}", temporary.display()))?;
    fs::rename(&temporary, path)
        .with_context(|| format!("failed to replace {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_settings_hide_the_cursor_and_the_choice_survives_a_round_trip() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.capture.hide_cursor);
        settings.capture.hide_cursor = false;
        let json = serde_json::to_string(&settings).unwrap();
        let restored: Settings = serde_json::from_str(&json).unwrap();
        assert!(!restored.capture.hide_cursor);
    }

    #[test]
    fn defaults_expose_all_power_toys_formats() {
        let settings = Settings::default();
        assert_eq!(settings.picker.formats.len(), FORMAT_NAMES.len());
        assert_eq!(
            settings
                .picker
                .formats
                .iter()
                .filter(|format| format.enabled)
                .count(),
            3
        );
        assert_eq!(settings.ruler.pixel_tolerance, 30);
        assert_eq!(settings.magnifier.initial_zoom_level, 2);
        assert_eq!(settings.picker.loupe_style, LoupeStyle::ZoomWindow);
        assert_eq!(settings.magnifier.style, LoupeStyle::Centered);
        assert_eq!(
            settings.magnifier.zoom_window_max_level,
            STANDARD_ZOOM_WINDOW_MAX_LEVEL
        );
        assert_eq!(
            settings.magnifier.maximum_zoom_level,
            STANDARD_PICKER_MAX_ZOOM_LEVEL
        );
        assert_eq!(settings.magnifier.grid_size, 13);
        assert_eq!(settings.picker.default_editor_view, EditorView::Compact);
        assert_eq!(
            settings.picker.zoom_window_max_level,
            STANDARD_ZOOM_WINDOW_MAX_LEVEL
        );
        assert!(settings.picker.use_standard_zoom_range);
        assert_eq!(
            settings.picker.maximum_zoom_level,
            STANDARD_PICKER_MAX_ZOOM_LEVEL
        );
        assert_eq!(
            settings.picker.editor_view_switch_position,
            EditorViewSwitchPosition::Centered
        );
        assert!(settings.picker.show_copied_value);
        assert!(!settings.picker.show_color_name);
        assert_eq!(
            settings.picker.color_name_position,
            ColorNamePosition::BelowCopiedValue
        );
        assert!(settings.picker.single_editor_instance);
        assert_eq!(settings.scanner.shortcut, "Super+Shift+Q");
        assert_eq!(
            settings.scanner.highlight_color,
            DEFAULT_SCANNER_HIGHLIGHT_COLOR
        );
    }

    #[test]
    fn old_partial_json_receives_defaults() {
        let settings: Settings =
            serde_json::from_str(r#"{"picker":{"copied_format":"RGB"}}"#).unwrap();
        assert_eq!(settings.picker.copied_format, "RGB");
        assert_eq!(settings.picker.loupe_style, LoupeStyle::ZoomWindow);
        assert_eq!(settings.picker.default_editor_view, EditorView::Compact);
        assert_eq!(
            settings.picker.zoom_window_max_level,
            STANDARD_ZOOM_WINDOW_MAX_LEVEL
        );
        assert!(settings.picker.use_standard_zoom_range);
        assert_eq!(
            settings.picker.maximum_zoom_level,
            STANDARD_PICKER_MAX_ZOOM_LEVEL
        );
        assert_eq!(
            settings.picker.editor_view_switch_position,
            EditorViewSwitchPosition::Centered
        );
        assert!(settings.picker.show_copied_value);
        assert!(!settings.picker.show_color_name);
        assert_eq!(
            settings.picker.color_name_position,
            ColorNamePosition::BelowCopiedValue
        );
        assert!(settings.picker.single_editor_instance);
        assert_eq!(settings.magnifier.shortcut, "Super+Shift+Z");
        assert_eq!(settings.scanner.shortcut, "Super+Shift+Q");
        assert_eq!(
            settings.scanner.highlight_color,
            DEFAULT_SCANNER_HIGHLIGHT_COLOR
        );
        assert_eq!(settings.ruler.cross_color, "#FF4500FF");
    }

    #[test]
    fn old_scanner_settings_receive_the_default_highlight_color() {
        let settings: Settings =
            serde_json::from_str(r#"{"scanner":{"shortcut":"Ctrl+Alt+Q"}}"#).unwrap();
        assert_eq!(settings.scanner.shortcut, "Ctrl+Alt+Q");
        assert_eq!(
            settings.scanner.highlight_color,
            DEFAULT_SCANNER_HIGHLIGHT_COLOR
        );
    }

    #[test]
    fn editor_preferences_serialize_stably() {
        let settings: Settings = serde_json::from_str(
            r#"{"picker":{"default_editor_view":"full","editor_view_switch_position":"top_left","single_editor_instance":false}}"#,
        )
        .unwrap();
        assert_eq!(settings.picker.default_editor_view, EditorView::Full);
        assert_eq!(
            settings.picker.editor_view_switch_position,
            EditorViewSwitchPosition::TopLeft
        );
        assert!(!settings.picker.single_editor_instance);

        let json = serde_json::to_value(settings).unwrap();
        assert_eq!(json["picker"]["default_editor_view"], "full");
        assert_eq!(json["picker"]["editor_view_switch_position"], "top_left");
        assert_eq!(json["picker"]["single_editor_instance"], false);
    }

    #[test]
    fn compact_editor_preference_deserializes() {
        let settings: Settings =
            serde_json::from_str(r#"{"picker":{"default_editor_view":"compact"}}"#).unwrap();
        assert_eq!(settings.picker.default_editor_view, EditorView::Compact);
    }

    #[test]
    fn custom_picker_zoom_limit_is_normalized() {
        let mut settings: Settings = serde_json::from_str(
            r#"{"picker":{"zoom_window_max_level":99,"use_standard_zoom_range":false,"maximum_zoom_level":255}}"#,
        )
        .unwrap();
        settings.normalize();
        assert_eq!(
            settings.picker.zoom_window_max_level,
            MAX_ZOOM_WINDOW_MAX_LEVEL
        );
        assert!(!settings.picker.use_standard_zoom_range);
        assert_eq!(
            settings.picker.maximum_zoom_level,
            MAX_PICKER_MAX_ZOOM_LEVEL
        );
    }

    #[test]
    fn picker_loupe_style_serializes_stably() {
        let settings: Settings =
            serde_json::from_str(r#"{"picker":{"loupe_style":"centered"}}"#).unwrap();
        assert_eq!(settings.picker.loupe_style, LoupeStyle::Centered);

        let json = serde_json::to_value(settings).unwrap();
        assert_eq!(json["picker"]["loupe_style"], "centered");

        let zoom_window: Settings =
            serde_json::from_str(r#"{"picker":{"loupe_style":"zoom_window"}}"#).unwrap();
        assert_eq!(zoom_window.picker.loupe_style, LoupeStyle::ZoomWindow);

        let json = serde_json::to_value(zoom_window).unwrap();
        assert_eq!(json["picker"]["loupe_style"], "zoom_window");

        let legacy_zoom: Settings =
            serde_json::from_str(r#"{"picker":{"loupe_style":"power_toys_zoom"}}"#).unwrap();
        assert_eq!(legacy_zoom.picker.loupe_style, LoupeStyle::ZoomWindow);

        let alias: Settings =
            serde_json::from_str(r#"{"picker":{"loupe_style":"picker_tooltip"}}"#).unwrap();
        assert_eq!(alias.picker.loupe_style, LoupeStyle::Tooltip);
    }

    #[test]
    fn picker_loupe_details_serialize_stably() {
        let settings: Settings = serde_json::from_str(
            r#"{"picker":{"show_copied_value":false,"show_color_name":true,"color_name_position":"above_copied_value"}}"#,
        )
        .unwrap();
        assert!(!settings.picker.show_copied_value);
        assert!(settings.picker.show_color_name);
        assert_eq!(
            settings.picker.color_name_position,
            ColorNamePosition::AboveCopiedValue
        );

        let json = serde_json::to_value(settings).unwrap();
        assert_eq!(json["picker"]["show_copied_value"], false);
        assert_eq!(json["picker"]["show_color_name"], true);
        assert_eq!(json["picker"]["color_name_position"], "above_copied_value");
    }

    #[test]
    fn magnifier_settings_are_version_tolerant_and_normalized() {
        let mut settings: Settings = serde_json::from_str(
            r#"{"magnifier":{"style":"picker_tooltip","zoom_window_max_level":99,"initial_zoom_level":200,"maximum_zoom_level":12,"grid_size":8}}"#,
        )
        .unwrap();
        settings.normalize();
        assert_eq!(settings.magnifier.initial_zoom_level, 12);
        assert_eq!(settings.magnifier.style, LoupeStyle::Tooltip);
        assert_eq!(
            settings.magnifier.zoom_window_max_level,
            MAX_ZOOM_WINDOW_MAX_LEVEL
        );
        assert_eq!(settings.magnifier.maximum_zoom_level, 12);
        assert_eq!(settings.magnifier.grid_size, 13);

        let json = serde_json::to_value(settings).unwrap();
        assert_eq!(json["magnifier"]["initial_zoom_level"], 12);
        assert_eq!(json["magnifier"]["style"], "tooltip");
        assert_eq!(
            json["magnifier"]["zoom_window_max_level"],
            MAX_ZOOM_WINDOW_MAX_LEVEL
        );
        assert_eq!(json["magnifier"]["maximum_zoom_level"], 12);
        assert_eq!(json["magnifier"]["grid_size"], 13);

        let zoom_window: Settings =
            serde_json::from_str(r#"{"magnifier":{"style":"zoom_window"}}"#).unwrap();
        assert_eq!(zoom_window.magnifier.style, LoupeStyle::ZoomWindow);
        assert_eq!(
            zoom_window.magnifier.zoom_window_max_level,
            STANDARD_ZOOM_WINDOW_MAX_LEVEL
        );
    }

    #[test]
    fn zoom_draw_settings_are_version_tolerant_and_normalized() {
        let old: Settings =
            serde_json::from_str(r#"{"magnifier":{"shortcut":"Ctrl+Alt+Z"}}"#).unwrap();
        assert_eq!(old.zoom_draw.shortcut, "Super+Shift+D");
        assert_eq!(old.zoom_draw.initial_zoom, 2);

        let mut settings: Settings = serde_json::from_str(
            r#"{"zoom_draw":{"initial_zoom":7,"pen_color":"yellow","line_width":0}}"#,
        )
        .unwrap();
        settings.normalize();
        assert_eq!(settings.zoom_draw.initial_zoom, 2);
        assert_eq!(settings.zoom_draw.pen_color, PenColor::Yellow);
        assert_eq!(settings.zoom_draw.line_width, 1);

        let json = serde_json::to_value(settings).unwrap();
        assert_eq!(json["zoom_draw"]["pen_color"], "yellow");
    }
}
