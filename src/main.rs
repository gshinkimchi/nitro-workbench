#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod analysis_view;
mod app;
mod assistant;
mod assistant_view;
mod course;
mod engine;
mod legacy;
mod parameter_scan;
mod plot_export;
mod project_files;
mod project_search;
mod projects;
mod run_report;
mod scripting;
mod visual;

use std::path::PathBuf;

use eframe::egui;

fn main() -> eframe::Result {
    let initial_model = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 840.0])
            .with_min_inner_size([760.0, 660.0])
            .with_title("Nitro Workbench"),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "Nitro Workbench",
        options,
        Box::new(|context| Ok(Box::new(app::Workbench::new(context, initial_model)))),
    )
}
