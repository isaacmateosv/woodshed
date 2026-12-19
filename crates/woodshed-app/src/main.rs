//! Woodshed desktop: learn a part from a recording, loop it slower, hear it brought forward,
//! then play along and get scored. Everything runs on this computer.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio_io;
mod draw;
mod engine;
mod live;
mod session;
mod stretch;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Woodshed")
            .with_inner_size([1180.0, 820.0])
            .with_min_inner_size([760.0, 560.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("Woodshed", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
