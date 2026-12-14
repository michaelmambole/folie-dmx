// Sous Windows, pas de console noire derrière l'application (en version compilée pour de bon).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod brand;
mod cmdline;
mod color_picker;
mod effects_ui;
mod faders;
mod fixture_sheet;
mod fixture_editor;
mod fixtures;
mod gobo_ui;
mod icons;
mod library_ui;
mod monitor;
mod ofl_online;
mod network;
mod playback_ui;
mod playback_sound;
mod pools;
mod screens;
mod storage;
mod stage_ui;
mod theme;
mod timing_ui;
mod tracking_ui;
// Branché sur la sortie plein écran à l'étape suivante ; essayé par `examples/video.rs`.
#[allow(dead_code)]
mod video_screen;
mod workspace;

fn main() -> eframe::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let storage = storage::Storage::for_user();
    // La fenêtre principale reprend sa place de la dernière fois.
    let main = storage.workspace().map(|w| w.main).unwrap_or_default();
    let main = screens::rescue(main, &screens::displays(), 0);
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("Folie-DMX")
        // Sous Linux (Wayland), relie la fenêtre au fichier folie-dmx.desktop : icône et nom.
        .with_app_id("folie-dmx")
        .with_inner_size(main.size().unwrap_or(eframe::egui::vec2(1100.0, 760.0)))
        .with_min_inner_size([700.0, 480.0])
        .with_fullscreen(main.fullscreen)
        .with_icon(std::sync::Arc::new(brand::icon(512)));
    if let Some(position) = main.position() {
        viewport = viewport.with_position(position);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("Folie-DMX", options, Box::new(|cc| Ok(Box::new(app::FolieApp::new(cc, storage)))))
}
