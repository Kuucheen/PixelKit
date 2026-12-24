use super::{
    centered_setting_label, centered_setting_row, configure_style, copy_text, native_options,
    panel_frame, rgba_hex_input, spawn_action, zoom_window,
};
use crate::{
    APP_ID, APP_NAME, VERSION,
    color::{FORMAT_NAMES, Rgb, format_template},
    config::{
        ActivationAction, ClickAction, ColorNamePosition, EditorView, EditorViewSwitchPosition,
        History, LoupeStyle, MAGNIFIER_GRID_SIZES, MAX_MAGNIFIER_ZOOM_LEVEL,
        MAX_PICKER_MAX_ZOOM_LEVEL, MAX_ZOOM_DRAW_LINE_WIDTH, PenColor, RulerMode, Settings, Unit,
        ZOOM_DRAW_FACTORS, ZOOM_WINDOW_MAX_LEVELS,
    },
    screenshot_access::{self, ScreenshotAccess},
};
use eframe::egui::{self, RichText};
use std::{
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Picker,
    Magnifier,
    ZoomDraw,
    Scanner,
    Ruler,
    Shortcuts,
    About,
}

pub fn run_hub() -> anyhow::Result<()> {
    let options = native_options([940.0, 700.0]);
    super::map_eframe(eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| {
            configure_style(&cc.egui_ctx);
            Ok(Box::new(HubApp::new()))
        }),
    ))
}

struct HubApp {
    settings: Settings,
    history: History,
    page: Page,
    status: Option<(String, Instant)>,
    dirty: bool,
    last_save: Instant,
    access: AccessControl,
}

impl HubApp {
    fn new() -> Self {
        Self {
            settings: Settings::load_or_default(),
            history: History::load_or_default(),
            page: Page::Home,
            status: None,
            dirty: false,
            last_save: Instant::now(),
            access: AccessControl::default(),
        }
    }

    fn message(&mut self, message: impl Into<String>) {
        self.status = Some((message.into(), Instant::now()));
    }

    fn launch(&mut self, action: &str) {
        // A launched tool reads its own settings from disk. A fast click on
        // Launch can arrive before the normal 400 ms autosave interval.
        if let Err(error) = self.save_pending() {
            self.message(format!("Could not save settings: {error:#}"));
            return;
        }
        match spawn_action(action) {
            Ok(()) => self.message("Launched"),
            Err(error) => self.message(format!("Could not launch: {error}")),
        }
    }

    fn save_pending(&mut self) -> anyhow::Result<()> {
        if self.dirty {
            self.settings.normalize();
            self.settings.save()?;
            self.dirty = false;
            self.last_save = Instant::now();
        }
        Ok(())
    }

    fn autosave(&mut self, ctx: &egui::Context) {
        if self.dirty {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
        if self.last_save.elapsed() >= Duration::from_millis(400)
            && let Err(error) = self.save_pending()
        {
            self.message(format!("Could not save settings: {error:#}"));
        }
    }

    fn navigation(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.heading(RichText::new("PixelKit").size(24.0));
        ui.label(RichText::new("Precision tools for Linux").weak());
        ui.add_space(18.0);
        for (page, label) in [
            (Page::Home, "Overview"),
            (Page::Picker, "Color Picker"),
            (Page::Magnifier, "Magnifier"),
            (Page::ZoomDraw, "Zoom & Draw"),
            (Page::Scanner, "QR & Barcode Scanner"),
            (Page::Ruler, "Screen Ruler"),
            (Page::Shortcuts, "Background shortcuts"),
            (Page::About, "About & compatibility"),
        ] {
            if ui.selectable_label(self.page == page, label).clicked() {
                self.page = page;
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.label(RichText::new(format!("Version {VERSION}")).weak().small());
        });
    }

    fn home(&mut self, ui: &mut egui::Ui) {
        ui.heading("Overview");
        ui.label("Pick exact pixels, magnify details, zoom in and draw while presenting, scan on-screen codes, edit and export colors, or measure UI geometry.");
        ui.add_space(12.0);
        ui.columns(2, |columns| {
            panel_frame().show(&mut columns[0], |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.heading("Color Picker");
                    ui.label("Magnified sampling, keyboard precision, 16 formats, custom templates, color names, and persistent history.");
                    ui.add_space(12.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), ui.spacing().interact_size.y],
                            egui::Button::new("Pick a color"),
                        )
                        .clicked()
                    {
                        self.launch("color-picker");
                    }
                    if ui
                        .add_sized(
                            [ui.available_width(), ui.spacing().interact_size.y],
                            egui::Button::new("Open color editor"),
                        )
                        .clicked()
                    {
                        self.launch("color-editor");
                    }
                });
            });
            panel_frame().show(&mut columns[1], |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.heading("Magnifier");
                    ui.label("A zoom window, centered grid, or tooltip with independent zoom, capture, and shortcut settings.");
                    ui.add_space(12.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), ui.spacing().interact_size.y],
                            egui::Button::new("Magnify the screen"),
                        )
                        .clicked()
                    {
                        self.launch("magnifier");
                    }
                });
            });
        });
        ui.add_space(12.0);
        ui.columns(2, |columns| {
            panel_frame().show(&mut columns[0], |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.heading("QR & Barcode Scanner");
                    ui.label("Find multiple QR codes and barcodes in one full-resolution capture, then inspect, copy, or open their contents.");
                    ui.add_space(12.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), ui.spacing().interact_size.y],
                            egui::Button::new("Scan the screen"),
                        )
                        .clicked()
                    {
                        self.launch("code-scanner");
                    }
                });
            });
            panel_frame().show(&mut columns[1], |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.heading("Screen Ruler");
                    ui.label("Bounds, cross-spacing, horizontal, and vertical modes with tolerance controls and physical units.");
                    ui.add_space(12.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), ui.spacing().interact_size.y],
                            egui::Button::new("Measure the screen"),
                        )
                        .clicked()
                    {
                        self.launch("screen-ruler");
                    }
                });
            });
        });
        ui.add_space(12.0);
        ui.columns(2, |columns| {
            panel_frame().show(&mut columns[0], |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.heading("Zoom & Draw");
                    ui.label("Freeze the screen, zoom in, and draw on it with a pen, arrows, and boxes while you explain something.");
                    ui.add_space(12.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), ui.spacing().interact_size.y],
                            egui::Button::new("Zoom and draw"),
                        )
                        .clicked()
                    {
                        self.launch("zoom-draw");
                    }
                });
            });
        });
        ui.add_space(18.0);
        ui.heading("Recent colors");
        if self.history.colors.is_empty() {
            ui.label(RichText::new("Your picked colors will appear here.").weak());
        } else {
            ui.horizontal_wrapped(|ui| {
                for color in self.history.colors.iter().take(12).copied() {
                    let response = ui.add(
                        egui::Button::new(format!("#{}", color.hex())).fill(super::color32(color)),
                    );
                    if response.clicked() {
                        copy_text(ui.ctx(), format!("#{}", color.hex()));
                    }
                    response.on_hover_text(format!("{} — click to copy", color.name()));
                }
            });
        }
    }

    fn magnifier(&mut self, ui: &mut egui::Ui) {
        ui.heading("Magnifier");
        ui.label("Configure the standalone screen magnifier.");
        ui.separator();
        egui::Grid::new("magnifier_settings")
            .num_columns(2)
            .spacing([18.0, 12.0])
            .show(ui, |ui| {
                ui.label("Display style");
                egui::ComboBox::from_id_salt("magnifier_style")
                    .selected_text(self.settings.magnifier.style.label())
                    .show_ui(ui, |ui| {
                        for style in LoupeStyle::ALL {
                            self.dirty |= ui
                                .selectable_value(
                                    &mut self.settings.magnifier.style,
                                    style,
                                    style.label(),
                                )
                                .changed();
                        }
                    })
                    .response
                    .on_hover_text(
                        "Zoom window opens a stationary zoomed area on scroll. Centered and Tooltip show a live magnified grid.",
                    );
                ui.end_row();

                if self.settings.magnifier.style == LoupeStyle::ZoomWindow {
                    ui.label("Maximum zoom");
                    egui::ComboBox::from_id_salt("magnifier_zoom_window_max_level")
                        .selected_text(zoom_window::zoom_window_level_label(
                            self.settings.magnifier.zoom_window_max_level,
                        ))
                        .show_ui(ui, |ui| {
                            for level in ZOOM_WINDOW_MAX_LEVELS {
                                self.dirty |= ui
                                    .selectable_value(
                                        &mut self.settings.magnifier.zoom_window_max_level,
                                        level,
                                        zoom_window::zoom_window_level_label(level),
                                    )
                                    .changed();
                            }
                        })
                        .response
                        .on_hover_text(
                            "Sets the highest magnification for the zoom window while keeping the image sharp (default 8×).",
                        );
                    ui.end_row();
                } else {
                    ui.label("Starting zoom level");
                    let maximum_zoom_level = self.settings.magnifier.maximum_zoom_level;
                    self.dirty |= ui
                        .add(
                            egui::DragValue::new(&mut self.settings.magnifier.initial_zoom_level)
                                .range(1..=maximum_zoom_level)
                                .speed(1.0),
                        )
                        .changed();
                    ui.end_row();

                    ui.label("Maximum zoom level");
                    let maximum_changed = ui
                        .add(
                            egui::DragValue::new(&mut self.settings.magnifier.maximum_zoom_level)
                                .range(1..=MAX_MAGNIFIER_ZOOM_LEVEL)
                                .speed(1.0),
                        )
                        .changed();
                    if maximum_changed {
                        self.settings.magnifier.initial_zoom_level = self
                            .settings
                            .magnifier
                            .initial_zoom_level
                            .min(self.settings.magnifier.maximum_zoom_level);
                        self.dirty = true;
                    }
                    ui.end_row();

                    ui.label("Grid size");
                    egui::ComboBox::from_id_salt("magnifier_grid_size")
                        .selected_text(format!(
                            "{}×{} pixels",
                            self.settings.magnifier.grid_size, self.settings.magnifier.grid_size
                        ))
                        .show_ui(ui, |ui| {
                            for size in MAGNIFIER_GRID_SIZES {
                                self.dirty |= ui
                                    .selectable_value(
                                        &mut self.settings.magnifier.grid_size,
                                        size,
                                        format!("{size}×{size} pixels"),
                                    )
                                    .changed();
                            }
                        });
                    ui.end_row();
                }
            });
        self.dirty |= ui
            .checkbox(
                &mut self.settings.magnifier.change_cursor,
                "Use a crosshair cursor",
            )
            .changed();
        self.dirty |= portal_setting(
            ui,
            &mut self.settings.magnifier.interactive_portal,
            &mut self.settings.capture.hide_cursor,
            &mut self.access,
        );
        ui.add_space(18.0);
        if ui.button("Launch Magnifier").clicked() {
            self.launch("magnifier");
        }
    }

    fn zoom_draw(&mut self, ui: &mut egui::Ui) {
        ui.heading("Zoom & Draw");
        ui.label("Freezes the screen so you can zoom in, move around, and draw on it while presenting or sharing your screen. Nothing is saved.");
        ui.separator();
        egui::Grid::new("zoom_draw_settings")
            .num_columns(2)
            .spacing([18.0, 12.0])
            .show(ui, |ui| {
                ui.label("Starting zoom");
                egui::ComboBox::from_id_salt("zoom_draw_initial_zoom")
                    .selected_text(format!("{}×", self.settings.zoom_draw.initial_zoom))
                    .show_ui(ui, |ui| {
                        for factor in ZOOM_DRAW_FACTORS {
                            self.dirty |= ui
                                .selectable_value(
                                    &mut self.settings.zoom_draw.initial_zoom,
                                    factor,
                                    format!("{factor}×"),
                                )
                                .changed();
                        }
                    })
                    .response
                    .on_hover_text("Zooms in around the pointer. 1× starts with the whole screen.");
                ui.end_row();

                ui.label("Drawing color");
                egui::ComboBox::from_id_salt("zoom_draw_pen_color")
                    .selected_text(self.settings.zoom_draw.pen_color.label())
                    .show_ui(ui, |ui| {
                        for color in PenColor::ALL {
                            self.dirty |= ui
                                .selectable_value(
                                    &mut self.settings.zoom_draw.pen_color,
                                    color,
                                    color.label(),
                                )
                                .changed();
                        }
                    });
                ui.end_row();

                ui.label("Line width");
                self.dirty |= ui
                    .add(
                        egui::DragValue::new(&mut self.settings.zoom_draw.line_width)
                            .range(1..=MAX_ZOOM_DRAW_LINE_WIDTH)
                            .speed(0.2),
                    )
                    .changed();
                ui.end_row();
            });
        self.dirty |= portal_setting(
            ui,
            &mut self.settings.zoom_draw.interactive_portal,
            &mut self.settings.capture.hide_cursor,
            &mut self.access,
        );
        ui.add_space(18.0);
        if ui.button("Launch Zoom & Draw").clicked() {
            self.launch("zoom-draw");
        }
    }

    fn picker(&mut self, ui: &mut egui::Ui) {
        ui.heading("Color Picker");
        ui.label("Configure how picking behaves and what appears in the magnified loupe.");
        ui.add_space(12.0);

        if ui.available_width() >= 680.0 {
            ui.columns(2, |columns| {
                let loupe = columns[1].scope(|ui| self.picker_loupe_panel(ui));
                self.picker_behavior_panel(&mut columns[0], Some(loupe.response.rect.height()));
            });
        } else {
            self.picker_behavior_panel(ui, None);
            ui.add_space(12.0);
            self.picker_loupe_panel(ui);
        }

        ui.add_space(12.0);
        self.picker_editor_panel(ui);
        ui.add_space(16.0);
        egui::CollapsingHeader::new(
            RichText::new("Formats and templates").size(18.0).strong(),
        )
        .default_open(false)
        .show(ui, |ui| {
            ui.label(RichText::new("Enable formats for the editor or customize their PowerToys-compatible templates. Changes preview against #336699.").weak());
            ui.add_space(8.0);
            let preview = Rgb::new(51, 102, 153);
            for name in FORMAT_NAMES {
                if let Some(format) = self
                    .settings
                    .picker
                    .formats
                    .iter_mut()
                    .find(|format| format.name == name)
                {
                    ui.horizontal(|ui| {
                        self.dirty |= ui.checkbox(&mut format.enabled, &format.name).changed();
                        self.dirty |= ui
                            .add_sized(
                                [330.0, 24.0],
                                egui::TextEdit::singleline(&mut format.template),
                            )
                            .changed();
                        ui.label(
                            RichText::new(format_template(preview, &format.template))
                                .monospace()
                                .weak(),
                        );
                    });
                }
            }
        });
    }

    fn scanner(&mut self, ui: &mut egui::Ui) {
        ui.heading("QR & Barcode Scanner");
        ui.label(
            "Configure the capture used to find multiple codes across the screen automatically.",
        );
        ui.add_space(12.0);
        panel_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.heading("Capture and results");
            ui.label(
                RichText::new(
                    "Detection runs locally against the original full-resolution pixels. Clicking a highlight shows its decoded content; HTTP(S) links can be opened explicitly.",
                )
                .weak(),
            );
            ui.add_space(10.0);
            egui::Grid::new("scanner_results")
                .num_columns(2)
                .spacing([18.0, 12.0])
                .show(ui, |ui| {
                    ui.label("Detection highlight");
                    self.dirty |= rgba_hex_input(
                        ui,
                        &mut self.settings.scanner.highlight_color,
                    )
                    .on_hover_text(
                        "Choose the color and opacity of detected outlines and number badges.",
                    )
                    .changed();
                    ui.end_row();
                });
            ui.add_space(6.0);
            self.dirty |= portal_setting(ui, &mut self.settings.scanner.interactive_portal, &mut self.settings.capture.hide_cursor, &mut self.access);
            ui.add_space(8.0);
            ui.label(
                "Recognizes QR and Micro QR, Data Matrix, Aztec, PDF417, Code 39/93/128, EAN, UPC, ITF, Codabar, GS1 DataBar, Telepen, and MaxiCode.",
            );
        });
        ui.add_space(18.0);
        if ui.button("Launch QR & Barcode Scanner").clicked() {
            self.launch("code-scanner");
        }
    }

    fn picker_behavior_panel(&mut self, ui: &mut egui::Ui, min_outer_height: Option<f32>) {
        let frame = panel_frame();
        let vertical_margin = frame.total_margin().sum().y;
        frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if let Some(min_outer_height) = min_outer_height {
                ui.set_min_height((min_outer_height - vertical_margin).max(0.0));
            }
            ui.heading("Picking");
            ui.label(RichText::new("Choose what starts, closes, or follows a pick.").weak());
            ui.add_space(8.0);
            egui::Grid::new("picker_behavior")
                .num_columns(2)
                .spacing([18.0, 12.0])
                .show(ui, |ui| {
                    ui.label("Activation action");
                    egui::ComboBox::from_id_salt("activation_action")
                        .selected_text(match self.settings.picker.activation_action {
                            ActivationAction::Picker => "Open picker",
                            ActivationAction::Editor => "Open editor",
                        })
                        .show_ui(ui, |ui| {
                            self.dirty |= ui
                                .selectable_value(
                                    &mut self.settings.picker.activation_action,
                                    ActivationAction::Picker,
                                    "Open picker",
                                )
                                .changed();
                            self.dirty |= ui
                                .selectable_value(
                                    &mut self.settings.picker.activation_action,
                                    ActivationAction::Editor,
                                    "Open editor",
                                )
                                .changed();
                        });
                    ui.end_row();
                    ui.label("Primary click");
                    click_combo(
                        ui,
                        "primary",
                        &mut self.settings.picker.primary_click,
                        &mut self.dirty,
                    );
                    ui.end_row();
                    ui.label("Middle click");
                    click_combo(
                        ui,
                        "middle",
                        &mut self.settings.picker.middle_click,
                        &mut self.dirty,
                    );
                    ui.end_row();
                    ui.label("Secondary click");
                    click_combo(
                        ui,
                        "secondary",
                        &mut self.settings.picker.secondary_click,
                        &mut self.dirty,
                    );
                    ui.end_row();
                    ui.label("History limit");
                    self.dirty |= ui
                        .add(
                            egui::DragValue::new(&mut self.settings.picker.history_limit)
                                .range(1..=10_000),
                        )
                        .changed();
                    ui.end_row();
                });
            ui.add_space(6.0);
            self.dirty |= ui
                .checkbox(
                    &mut self.settings.picker.change_cursor,
                    "Use a crosshair cursor",
                )
                .changed();
            self.dirty |= portal_setting(
                ui,
                &mut self.settings.picker.interactive_portal,
                &mut self.settings.capture.hide_cursor,
                &mut self.access,
            );
        });
    }

    fn picker_loupe_panel(&mut self, ui: &mut egui::Ui) {
        panel_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.heading("Loupe");
            ui.label(RichText::new("Control the magnified view and its color details.").weak());
            ui.add_space(8.0);
            egui::Grid::new("picker_loupe_display")
                .num_columns(2)
                .spacing([18.0, 12.0])
                .show(ui, |ui| {
                    ui.label("Display style");
                    egui::ComboBox::from_id_salt("picker_loupe_style")
                        .selected_text(self.settings.picker.loupe_style.label())
                        .show_ui(ui, |ui| {
                            for style in LoupeStyle::ALL {
                                self.dirty |= ui
                                    .selectable_value(
                                        &mut self.settings.picker.loupe_style,
                                        style,
                                        style.label(),
                                    )
                                    .changed();
                            }
                        })
                        .response
                        .on_hover_text(
                            "Zoom window opens a stationary zoomed area on scroll so you can select individual pixels. Tooltip and Centered show a live 13×13 loupe.",
                        );
                    ui.end_row();
                    ui.label("Copied format");
                    egui::ComboBox::from_id_salt("copied_format")
                        .selected_text(&self.settings.picker.copied_format)
                        .show_ui(ui, |ui| {
                            for format in &self.settings.picker.formats {
                                self.dirty |= ui
                                    .selectable_value(
                                        &mut self.settings.picker.copied_format,
                                        format.name.clone(),
                                        &format.name,
                                    )
                                    .changed();
                            }
                        });
                    ui.end_row();
                });

            ui.add_space(8.0);
            ui.strong("Details");
            self.dirty |= ui
                .checkbox(
                    &mut self.settings.picker.show_copied_value,
                    "Show the copied value",
                )
                .on_hover_text("This only controls the loupe; picking still copies the value.")
                .changed();
            self.dirty |= ui
                .checkbox(
                    &mut self.settings.picker.show_color_name,
                    "Show the nearest color name",
                )
                .on_hover_text("Uses the same color name shown in the compact editor.")
                .changed();

            let show_color_name = self.settings.picker.show_color_name;
            let position = ui.add_enabled_ui(show_color_name, |ui| {
                dependent_setting_row(
                    ui,
                    "Color name position",
                    |ui| {
                        egui::ComboBox::from_id_salt("color_name_position")
                            .selected_text(self.settings.picker.color_name_position.label())
                            .show_ui(ui, |ui| {
                                for position in ColorNamePosition::ALL {
                                    self.dirty |= ui
                                        .selectable_value(
                                            &mut self.settings.picker.color_name_position,
                                            position,
                                            position.label(),
                                        )
                                        .changed();
                                }
                            })
                            .response
                    },
                );
            });
            position
                .response
                .on_disabled_hover_text("Turn on “Show the nearest color name” first.");

            ui.add_space(8.0);
            ui.strong("Magnification");
            if self.settings.picker.loupe_style == LoupeStyle::ZoomWindow {
                egui::Grid::new("picker_zoom_window_magnification")
                    .num_columns(2)
                    .spacing([18.0, 12.0])
                    .show(ui, |ui| {
                        ui.label("Maximum zoom");
                        egui::ComboBox::from_id_salt("zoom_window_max_level")
                            .selected_text(zoom_window::zoom_window_level_label(
                                self.settings.picker.zoom_window_max_level,
                            ))
                            .show_ui(ui, |ui| {
                                for level in ZOOM_WINDOW_MAX_LEVELS {
                                    self.dirty |= ui
                                        .selectable_value(
                                            &mut self.settings.picker.zoom_window_max_level,
                                            level,
                                            zoom_window::zoom_window_level_label(level),
                                        )
                                        .changed();
                                }
                            })
                            .response
                            .on_hover_text(
                                "Sets the highest magnification for the zoom window while keeping the image sharp (default 8×).",
                            );
                        ui.end_row();
                    });
            } else {
                centered_setting_row(ui, |ui| {
                    ui.label("Zoom range");
                    self.dirty |= ui
                        .checkbox(
                            &mut self.settings.picker.use_standard_zoom_range,
                            "Use standard range",
                        )
                        .on_hover_text("Limits the loupe to the standard five zoom levels.")
                        .changed();
                });
                let custom_zoom_range = !self.settings.picker.use_standard_zoom_range;
                let maximum = ui.add_enabled_ui(custom_zoom_range, |ui| {
                    dependent_setting_row(ui, "Maximum level", |ui| {
                        let response = ui.add(
                            egui::DragValue::new(&mut self.settings.picker.maximum_zoom_level)
                                .range(1..=MAX_PICKER_MAX_ZOOM_LEVEL)
                                .speed(1.0),
                        );
                        self.dirty |= response.changed();
                        response
                    });
                });
                maximum
                    .response
                    .on_disabled_hover_text("Turn off the standard zoom range to customize this.");
            }
        });
    }

    fn picker_editor_panel(&mut self, ui: &mut egui::Ui) {
        panel_frame().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.heading("Color editor");
            ui.label(RichText::new("Configure the editor opened before or after picking.").weak());
            ui.add_space(8.0);
            egui::Grid::new("picker_editor")
                .num_columns(2)
                .spacing([18.0, 12.0])
                .show(ui, |ui| {
                    ui.label("Default view");
                    egui::ComboBox::from_id_salt("default_editor_view")
                        .selected_text(self.settings.picker.default_editor_view.label())
                        .show_ui(ui, |ui| {
                            for view in EditorView::ALL {
                                self.dirty |= ui
                                    .selectable_value(
                                        &mut self.settings.picker.default_editor_view,
                                        view,
                                        view.label(),
                                    )
                                    .changed();
                            }
                        });
                    ui.end_row();
                    ui.label("View switch position");
                    egui::ComboBox::from_id_salt("editor_view_switch_position")
                        .selected_text(self.settings.picker.editor_view_switch_position.label())
                        .show_ui(ui, |ui| {
                            for position in EditorViewSwitchPosition::ALL {
                                self.dirty |= ui
                                    .selectable_value(
                                        &mut self.settings.picker.editor_view_switch_position,
                                        position,
                                        position.label(),
                                    )
                                    .changed();
                            }
                        });
                    ui.end_row();
                });
            ui.add_space(6.0);
            self.dirty |= ui
                .checkbox(
                    &mut self.settings.picker.single_editor_instance,
                    "Keep only one color editor open",
                )
                .on_hover_text("Opening a new editor closes the existing editor first.")
                .changed();
        });
    }

    fn ruler(&mut self, ui: &mut egui::Ui) {
        ui.heading("Screen Ruler");
        ui.label("Configure edge detection, measurement display, and the default toolbar mode.");
        ui.separator();
        egui::Grid::new("ruler_settings")
            .num_columns(2)
            .spacing([18.0, 12.0])
            .show(ui, |ui| {
                ui.label("Default mode");
                egui::ComboBox::from_id_salt("default_mode")
                    .selected_text(self.settings.ruler.default_mode.label())
                    .show_ui(ui, |ui| {
                        for mode in RulerMode::ALL {
                            self.dirty |= ui
                                .selectable_value(
                                    &mut self.settings.ruler.default_mode,
                                    mode,
                                    mode.label(),
                                )
                                .changed();
                        }
                    });
                ui.end_row();
                ui.label("Units");
                egui::ComboBox::from_id_salt("units")
                    .selected_text(self.settings.ruler.units.label())
                    .show_ui(ui, |ui| {
                        for unit in Unit::ALL {
                            self.dirty |= ui
                                .selectable_value(
                                    &mut self.settings.ruler.units,
                                    unit,
                                    unit.label(),
                                )
                                .changed();
                        }
                    });
                ui.end_row();
                ui.label("Edge tolerance");
                ui.horizontal(|ui| {
                    self.dirty |= ui
                        .add_sized(
                            [170.0, ui.spacing().interact_size.y],
                            egui::Slider::new(&mut self.settings.ruler.pixel_tolerance, 0..=255)
                                .show_value(false),
                        )
                        .changed();
                    self.dirty |= ui
                        .add_sized(
                            [58.0, ui.spacing().interact_size.y],
                            egui::DragValue::new(&mut self.settings.ruler.pixel_tolerance)
                                .range(0..=255)
                                .speed(1.0)
                                .max_decimals(0)
                                .update_while_editing(true),
                        )
                        .on_hover_text("Click to type an exact value from 0 to 255")
                        .changed();
                });
                ui.end_row();
                ui.label("Crosshair color");
                self.dirty |= rgba_hex_input(ui, &mut self.settings.ruler.cross_color).changed();
                ui.end_row();
                ui.label("Fallback display DPI");
                self.dirty |= ui
                    .add(
                        egui::DragValue::new(&mut self.settings.ruler.fallback_dpi)
                            .range(20.0..=1000.0)
                            .speed(1.0),
                    )
                    .changed();
                ui.end_row();
            });
        self.dirty |= ui
            .checkbox(
                &mut self.settings.ruler.per_color_channel_edge_detection,
                "Apply tolerance independently to every RGB channel",
            )
            .changed();
        self.dirty |= ui
            .checkbox(
                &mut self.settings.ruler.draw_feet_on_cross,
                "Draw end caps on spacing lines",
            )
            .changed();
        self.dirty |= ui
            .checkbox(
                &mut self.settings.ruler.continuous_capture,
                "Continuous capture (X11; Wayland uses manual Recapture)",
            )
            .changed();
        self.dirty |= portal_setting(
            ui,
            &mut self.settings.ruler.interactive_portal,
            &mut self.settings.capture.hide_cursor,
            &mut self.access,
        );
        ui.add_space(18.0);
        if ui.button("Launch Screen Ruler").clicked() {
            self.launch("screen-ruler");
        }
    }

    fn shortcuts(&mut self, ui: &mut egui::Ui) {
        ui.heading("Background shortcuts");
        ui.label("The small background service registers shortcuts through X11 grabs or the freedesktop GlobalShortcuts portal.");
        ui.add_space(12.0);
        egui::Grid::new("shortcuts")
            .num_columns(2)
            .spacing([18.0, 12.0])
            .show(ui, |ui| {
                ui.label("Color Picker");
                self.dirty |= ui
                    .text_edit_singleline(&mut self.settings.picker.shortcut)
                    .changed();
                ui.end_row();
                ui.label("Magnifier");
                self.dirty |= ui
                    .text_edit_singleline(&mut self.settings.magnifier.shortcut)
                    .changed();
                ui.end_row();
                ui.label("Zoom & Draw");
                self.dirty |= ui
                    .text_edit_singleline(&mut self.settings.zoom_draw.shortcut)
                    .changed();
                ui.end_row();
                ui.label("QR & Barcode Scanner");
                self.dirty |= ui
                    .text_edit_singleline(&mut self.settings.scanner.shortcut)
                    .changed();
                ui.end_row();
                ui.label("Screen Ruler");
                self.dirty |= ui
                    .text_edit_singleline(&mut self.settings.ruler.shortcut)
                    .changed();
                ui.end_row();
            });
        ui.label(RichText::new("Examples: Super+Shift+C, Ctrl+Alt+M. Restart the service after changing these values.").weak());
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if ui.button("Configure desktop bindings").clicked() {
                self.launch("configure-shortcuts");
            }
            if ui.button("Start for this session").clicked() {
                self.launch("daemon");
            }
            if ui.button("Start automatically at login").clicked() {
                match user_systemctl(&["reenable", "pixelkit.service"])
                    .and_then(|()| user_systemctl(&["restart", "pixelkit.service"]))
                {
                    Ok(()) => self.message("Background shortcuts enabled for future logins"),
                    Err(error) => self.message(error),
                }
            }
            if ui.button("Restart service").clicked() {
                match user_systemctl(&["restart", "pixelkit.service"]) {
                    Ok(()) => self.message("Service restarted"),
                    Err(error) => self.message(error),
                }
            }
        });
        ui.add_space(16.0);
        panel_frame().show(ui, |ui| {
            ui.strong("Wayland permission note");
            ui.label("Your desktop may display a one-time shortcut binding dialog. The compositor owns the final key choice, which avoids unsafe global input hooks.");
        });
    }

    fn about(&mut self, ui: &mut egui::Ui) {
        ui.heading("About & compatibility");
        ui.label(format!("{APP_NAME} {VERSION} is an independent Linux precision-tool suite inspired by PowerToys Color Picker and Screen Ruler."));
        ui.add_space(14.0);
        panel_frame().show(ui, |ui| {
            ui.strong("X11");
            ui.label("Uses direct root-window capture for immediate, full-desktop sampling and native global key grabs.");
            ui.add_space(8.0);
            ui.strong("Wayland and Flatpak");
            ui.label("Uses screenshot and global-shortcut portals. The security model may add a compositor permission/target dialog; PixelKit never bypasses it.");
            ui.add_space(8.0);
            ui.strong("Privacy");
            ui.label("Screenshots and decoded codes are processed locally in memory. PixelKit has no telemetry; a decoded HTTP(S) link is only handed to the desktop after you choose Open link.");
        });
    }
}

/// Tracks the desktop's screenshot permission without blocking the window.
#[derive(Default)]
struct AccessControl {
    state: Option<ScreenshotAccess>,
    task: Option<AccessTask>,
    error: Option<String>,
    was_focused: bool,
}

struct AccessTask {
    receiver: Receiver<anyhow::Result<ScreenshotAccess>>,
    started: Instant,
    /// The user is answering the desktop's dialog, not just a status lookup.
    asking: bool,
}

impl AccessControl {
    fn start(&mut self, ctx: &egui::Context, asking: bool) {
        if self.task.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = thread::Builder::new()
            .name("pixelkit-screenshot-access".into())
            .spawn(move || {
                let result = if asking {
                    screenshot_access::request()
                } else {
                    Ok(screenshot_access::query())
                };
                let _ = sender.send(result);
                ctx.request_repaint();
            });
        match worker {
            Ok(_) => {
                if asking {
                    self.error = None;
                }
                self.task = Some(AccessTask {
                    receiver,
                    started: Instant::now(),
                    asking,
                });
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn update(&mut self, ctx: &egui::Context) {
        const TIMEOUT: Duration = Duration::from_secs(90);

        if !crate::capture::is_wayland_session() {
            return;
        }
        if let Some(task) = &self.task {
            let finished = match task.receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err(anyhow::anyhow!("the request stopped unexpectedly")))
                }
                Err(TryRecvError::Empty) if task.started.elapsed() >= TIMEOUT => {
                    Some(Err(anyhow::anyhow!("the desktop did not answer in time")))
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(TIMEOUT.saturating_sub(task.started.elapsed()));
                    None
                }
            };
            if let Some(result) = finished {
                self.task = None;
                match result {
                    Ok(state) => self.state = Some(state),
                    Err(error) => {
                        self.state = Some(ScreenshotAccess::Unknown);
                        self.error = Some(format!("{error:#}"));
                    }
                }
            }
        }
        // A tool launched from here, or the desktop's privacy settings, may
        // have changed the decision while another window had focus.
        let focused = ctx.input(|input| input.focused);
        if self.state.is_none() || (focused && !self.was_focused) {
            self.start(ctx, false);
        }
        self.was_focused = focused;
    }

    fn show(&mut self, ui: &mut egui::Ui) {
        ui.weak(match self.state {
            Some(ScreenshotAccess::Allowed) => {
                "Screenshot access is allowed. PixelKit captures the full desktop without asking."
            }
            Some(ScreenshotAccess::Denied) => {
                "Your desktop remembers that screenshots were denied, so its chooser opens every time."
            }
            _ => {
                "PixelKit requests the full desktop. Until you allow screenshot access, your desktop may open its chooser every time."
            }
        });
        if self.state == Some(ScreenshotAccess::Allowed) {
            return;
        }
        let asking = self.task.as_ref().is_some_and(|task| task.asking);
        let label = if asking {
            "Waiting for your desktop…"
        } else {
            "Allow screenshot access…"
        };
        // A running status lookup finishes within moments, so only a pending
        // dialog disables the button.
        if ui
            .add_enabled(!asking, egui::Button::new(label))
            .on_hover_text("Your desktop asks you to confirm. PixelKit cannot grant this itself.")
            .clicked()
        {
            self.task = None;
            self.start(ui.ctx(), true);
        }
        if let Some(error) = &self.error {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("Could not request access: {error}"),
            );
            ui.weak("If screenshots were denied before, clear that decision in a terminal and try again:");
            ui.monospace(format!(
                "flatpak permission-remove screenshot screenshot {APP_ID}"
            ));
        }
    }
}

fn portal_setting(
    ui: &mut egui::Ui,
    interactive: &mut bool,
    hide_cursor: &mut bool,
    access: &mut AccessControl,
) -> bool {
    let mut changed = ui
        .checkbox(
            interactive,
            "Always ask which screen or area to capture on Wayland",
        )
        .changed();
    if crate::capture::is_wayland_session() {
        if *interactive {
            ui.weak(
                "Confirm the screenshot in the desktop dialog first, then use the tool in PixelKit.",
            );
        } else {
            changed |= ui
                .checkbox(hide_cursor, "Hide the cursor in screenshots (all tools)")
                .on_hover_text(
                    "Some desktops, such as KDE Plasma, draw the mouse cursor into the screenshot. \
                     PixelKit hides it for a moment while the screenshot is taken.",
                )
                .changed();
            access.show(ui);
        }
    }
    changed
}

fn click_combo(ui: &mut egui::Ui, id: &str, value: &mut ClickAction, dirty: &mut bool) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.label())
        .show_ui(ui, |ui| {
            for action in ClickAction::ALL {
                *dirty |= ui.selectable_value(value, action, action.label()).changed();
            }
        });
}

fn user_systemctl(arguments: &[&str]) -> Result<(), String> {
    let output = Command::new("systemctl")
        .arg("--user")
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("systemctl is unavailable: {error}"))?;
    if output.status.success() {
        return Ok(());
    }

    let detail = String::from_utf8_lossy(&output.stderr);
    let detail = detail.trim();
    Err(if detail.is_empty() {
        format!("systemctl failed with {}", output.status)
    } else {
        format!("systemctl failed: {detail}")
    })
}

fn dependent_setting_row(
    ui: &mut egui::Ui,
    label: &str,
    add_control: impl FnOnce(&mut egui::Ui) -> egui::Response,
) -> egui::InnerResponse<egui::Response> {
    let indent = ui.spacing().indent;
    let row = ui.horizontal(|ui| {
        ui.add_space(indent);
        centered_setting_label(ui, label);
        add_control(ui)
    });

    let control_rect = row.inner.rect;
    if ui.is_rect_visible(control_rect) {
        let guide_x = row.response.rect.left() + indent * 0.5;
        ui.painter().line_segment(
            [
                egui::pos2(guide_x, control_rect.top()),
                egui::pos2(guide_x, control_rect.bottom()),
            ],
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
    }

    row
}

impl eframe::App for HubApp {
    /// Also runs while the window is hidden or minimized, unlike `ui`, so a
    /// change made just before minimizing is still saved.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.autosave(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        self.access.update(ctx);
        egui::Panel::left("navigation")
            .resizable(false)
            .exact_size(190.0)
            .show(ui, |ui| self.navigation(ui));
        if let Some((message, at)) = &self.status
            && at.elapsed() < Duration::from_secs(5)
        {
            egui::Panel::bottom("status").show(ui, |ui| {
                ui.label(message);
            });
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match self.page {
                    Page::Home => self.home(ui),
                    Page::Picker => self.picker(ui),
                    Page::Magnifier => self.magnifier(ui),
                    Page::ZoomDraw => self.zoom_draw(ui),
                    Page::Scanner => self.scanner(ui),
                    Page::Ruler => self.ruler(ui),
                    Page::Shortcuts => self.shortcuts(ui),
                    Page::About => self.about(ui),
                });
        });
        self.autosave(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Err(error) = self.save_pending() {
            eprintln!("PixelKit: could not save settings on exit: {error:#}");
        }
    }
}
