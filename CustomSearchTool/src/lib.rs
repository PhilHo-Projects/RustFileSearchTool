//! Fast indexed filename search and its native desktop interface.

mod app;
mod icon_bitmap;
mod platform;
pub mod search;
mod settings;

use eframe::egui;
use std::sync::Arc;

/// Starts the native desktop application.
pub fn run() -> eframe::Result<()> {
    let icon = egui::IconData {
        rgba: icon_bitmap::render_rgba(),
        width: icon_bitmap::ICON_SIZE,
        height: icon_bitmap::ICON_SIZE,
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([780.0, 480.0])
            .with_icon(Arc::new(icon)),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "Custom File Search Tool",
        options,
        Box::new(|creation_context| Ok(Box::new(app::SearchApp::new(creation_context)))),
    )
}
