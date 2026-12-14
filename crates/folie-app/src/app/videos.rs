//! Fenêtre Vidéos et sortie plein écran sur le vidéoprojecteur.

use std::time::Instant;

use eframe::egui::{self, RichText, ViewportBuilder, ViewportId};

use super::FolieApp;
use crate::theme;

/// Aperçu de la sortie dans la fenêtre Vidéos (16:9), au plus large.
const PREVIEW_WIDTH: f32 = 480.0;

impl FolieApp {
    /// Avance les clips et montre la sortie sur l'écran choisi : une fenêtre sans bord, en
    /// plein écran, noire quand rien ne joue. Échap dans la sortie la coupe.
    pub(super) fn show_video_output(&mut self, ctx: &egui::Context) {
        self.video.tick(Instant::now());
        if self.video.moving() {
            ctx.request_repaint();
        }
        let Some(display) = self.video.target() else { return };
        let label = format!("{} — {} × {}", display.name, display.pixels.0, display.pixels.1);
        if ctx.embed_viewports() {
            // Tests : la sortie dans une fenêtre interne, réduite.
            egui::Window::new("Sortie vidéo").resizable(false).default_pos(egui::pos2(20.0, 560.0)).show(ctx, |ui| {
                let (area, _) = ui.allocate_exact_size(egui::vec2(480.0, 270.0), egui::Sense::hover());
                let painter = ui.painter().clone();
                self.video.paint(ctx, &painter, area, &label);
            });
            return;
        }
        // Un autre écran : une autre fenêtre, créée là-bas.
        let id = ViewportId::from_hash_of(("folie-video-output", &display.name));
        let builder = ViewportBuilder::default()
            .with_title("Sortie vidéo — Folie-DMX")
            .with_decorations(false)
            .with_position(display.rect.min)
            .with_inner_size(display.rect.size())
            .with_fullscreen(true);
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            let ctx = ui.ctx().clone();
            if ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                self.set_video_display(String::new());
                return;
            }
            self.global_shortcuts(&ctx);
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
                let area = ui.max_rect();
                let painter = ui.painter().clone();
                self.video.paint(&ctx, &painter, area, &label);
            });
        });
    }

    pub(super) fn set_video_display(&mut self, display: String) {
        self.video.display = display;
        self.file.storage.set_video_display(&self.video.display);
    }

    pub(super) fn videos_window(&mut self, ui: &mut egui::Ui) {
        let displays = self.video.displays().to_vec();
        ui.horizontal(|ui| {
            let label = ui.label("Écran");
            let describe = |d: &crate::screens::Display| {
                format!("{} — {} × {}{}", d.name, d.pixels.0, d.pixels.1, if d.primary { " (principal)" } else { "" })
            };
            let current = match displays.iter().find(|d| d.name == self.video.display) {
                Some(d) => describe(d),
                None if self.video.display.is_empty() => "aucun".to_string(),
                None => format!("{} (débranché)", self.video.display),
            };
            let mut chosen = self.video.display.clone();
            egui::ComboBox::from_id_salt("video_display")
                .width(300.0)
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, String::new(), "aucun");
                    for display in &displays {
                        ui.selectable_value(&mut chosen, display.name.clone(), describe(display));
                    }
                })
                .response
                .labelled_by(label.id)
                .on_hover_text("Le vidéoprojecteur, branché en HDMI : Folie y ouvre une sortie plein écran");
            if chosen != self.video.display {
                self.set_video_display(chosen);
            }
            ui.toggle_value(&mut self.video.pattern, "Mire")
                .on_hover_text("Quadrillage et barres de couleur pour régler le projecteur (mise au point, cadrage)");
            if ui.button("Tout arrêter").on_hover_text("Coupe les clips, net").clicked() {
                self.video.player.stop_all(0.0, Instant::now());
            }
        });

        let note = |ui: &mut egui::Ui, text: &str, color| {
            ui.label(RichText::new(text).size(12.0).color(color));
        };
        if !folie_video::available() {
            note(ui, folie_video::MISSING, theme::DANGER);
        }
        match displays.iter().find(|d| d.name == self.video.display) {
            None if self.video.display.is_empty() => {
                note(ui, "Pas de sortie : choisissez l'écran du vidéoprojecteur.", theme::MUTED);
            }
            None => note(ui, "Écran débranché : rien ne sort. La sortie revient quand il est rebranché.", theme::EXECUTOR),
            Some(d) if d.primary => note(
                ui,
                "C'est l'écran principal : la sortie recouvre Folie. Échap sur la sortie la coupe.",
                theme::EXECUTOR,
            ),
            Some(_) => note(ui, "Sortie en plein écran ; Échap sur la sortie la coupe.", theme::MUTED),
        }

        ui.add_space(6.0);
        let width = ui.available_width().min(PREVIEW_WIDTH);
        let (area, _) = ui.allocate_exact_size(egui::vec2(width, width * 9.0 / 16.0), egui::Sense::hover());
        let label = if self.video.display.is_empty() { "aperçu".to_string() } else { self.video.display.clone() };
        let painter = ui.painter().clone();
        let ctx = ui.ctx().clone();
        self.video.paint(&ctx, &painter, area, &label);
        let state = if self.video.pattern {
            "Aperçu : la mire"
        } else if self.video.showing() {
            "Aperçu de la sortie"
        } else {
            "Aperçu : noir, aucun clip en cours"
        };
        note(ui, state, theme::MUTED);
    }
}
