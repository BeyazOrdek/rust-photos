#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod loader;
mod media;
mod video;

use eframe::egui;

fn load_window_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    let initial_path = app::initial_file_from_args();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Rusty Photos")
        .with_inner_size([1160.0, 740.0])
        .with_min_inner_size([520.0, 360.0])
        .with_drag_and_drop(true);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Rusty Photos",
        options,
        Box::new(move |cc| Ok(Box::new(app::RustyPhotosApp::new(cc, initial_path)))),
    )
}
