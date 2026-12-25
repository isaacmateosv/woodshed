//! Woodshed desktop: learn a part from a recording, loop it slower, hear it brought forward,
//! then play along and get scored. Everything runs on this computer.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio_io;
mod calib;
mod camera;
mod draw;
mod engine;
mod glove;
mod hand;
mod licences;
mod live;
mod motion;
mod neck;
mod session;
mod stretch;
mod theme;
mod update;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Woodshed")
            .with_inner_size([1180.0, 820.0])
            .with_min_inner_size([760.0, 640.0])
            .with_drag_and_drop(true)
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon/256x256.png")).unwrap_or_default()),
        ..Default::default()
    };
    eframe::run_native("Woodshed", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
