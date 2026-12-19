//! Desktop entry point for Roblox Account Manager (`egui`/`eframe` + `glow`).

#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use ram_app::RamApp;
use ram_app::logging::init_tracing;
use ram_app::platform::{default_data_dir, default_dpapi_protector, default_vault_path};

fn main() -> eframe::Result {
    init_tracing();

    let data_dir = default_data_dir();
    let vault_path = default_vault_path(&data_dir);
    let dpapi = default_dpapi_protector();

    tracing::info!("Starting Roblox Account Manager UI");

    let native_options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title("Roblox Account Manager")
            .with_decorations(false)
            .with_inner_size([920.0, 620.0])
            .with_min_inner_size([640.0, 520.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Roblox Account Manager",
        native_options,
        Box::new(move |cc| Ok(Box::new(RamApp::new(cc, data_dir, vault_path, dpapi, None)))),
    )
}
