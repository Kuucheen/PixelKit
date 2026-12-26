//! Shared PixelKit capture, code, color, configuration, and measurement logic.

pub mod capture;
pub mod code_detection;
pub mod color;
pub mod config;
mod cursor_guard;
pub mod daemon;
pub mod measurement;
mod process;
pub mod screenshot_access;
pub mod ui;

pub const APP_ID: &str = "io.github.Kuucheen.PixelKit";
pub const APP_NAME: &str = "PixelKit";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
