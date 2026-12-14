//! Fenêtre Vidéos et sortie plein écran sur le vidéoprojecteur.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, RichText, ViewportBuilder, ViewportId};
use folie_control::timecode::TimeSource;
use folie_show::media::{Marker, PHOTO_EXTENSIONS, Video};

use super::FolieApp;
use super::sounds::duration_text;
use crate::theme;
use crate::video_output::ClipState;

/// Aperçu de la sortie dans la fenêtre Vidéos (16:9), au plus large.
const PREVIEW_WIDTH: f32 = 480.0;

impl FolieApp {
    /// Demandes `Video` passées à la sortie, fichiers lus, marqueurs franchis.
    pub(super) fn video_playback_tick(&mut self) {
        let requests = self.console.take_video_requests();
        let mut problems = self.video.handle(requests, &self.console.show.videos, &mut self.playback);
        problems.extend(self.video.sync(&self.console.show.videos, &mut self.playback));
        if let Some(problem) = problems.pop() {
            self.command_line.feedback = Some((false, problem));
        }
        // La projection des clips fait partir les cues des séquences qui les suivent.
        let positions = self.video.player.positions(Instant::now());
        for number in self.video.last.keys().filter(|n| !positions.contains_key(n)) {
            self.console.forget_time(TimeSource::Video(*number));
        }
        for (&number, &position) in &positions {
            for outcome in self.console.time_tick(TimeSource::Video(number), position) {
                self.command_line.feedback = Some((true, outcome.message));
            }
            let previous = self.video.last.get(&number).copied();
            for result in self.console.video_markers_tick(number, previous, position) {
                if self.command_line.report(result) {
                    self.mark_dirty();
                }
            }
        }
        self.video.last = positions;
    }

    /// Avance les clips et montre la sortie sur l'écran choisi : une fenêtre sans bord, en
    /// plein écran, noire quand rien ne joue. Échap dans la sortie la coupe.
    pub(super) fn show_video_output(&mut self, ctx: &egui::Context) {
        self.video.tick(Instant::now(), &self.playback);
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

    /// Ajoute des clips au pool, aux premiers numéros libres. Rend le premier ajouté.
    pub(crate) fn import_videos(&mut self, files: &[PathBuf]) -> Option<u32> {
        let mut first = None;
        for file in files {
            let number = (1..).find(|n| !self.console.show.videos.contains_key(n)).unwrap_or(1);
            self.console.show.videos.insert(number, Video::from_file(file));
            first.get_or_insert(number);
        }
        if first.is_some() {
            self.mark_dirty();
        }
        first
    }

    pub(super) fn videos_window(&mut self, ui: &mut egui::Ui) {
        // Fichiers glissés sur la fenêtre.
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            let files: Vec<PathBuf> = dropped.iter().filter(|p| is_media(p)).cloned().collect();
            let ignored = dropped.len() - files.len();
            if let Some(first) = self.import_videos(&files) {
                self.video.selected = Some(first);
            }
            self.command_line.feedback = Some(match (files.len(), ignored) {
                (0, _) => (false, format!("Aucun clip ni photo reconnu ({})", known_extensions())),
                (n, 0) => (true, format!("{n} fichier(s) ajouté(s)")),
                (n, i) => (true, format!("{n} fichier(s) ajouté(s), {i} ignoré(s)")),
            });
        }
        self.video_output_bar(ui);
        ui.add_space(6.0);
        let numbers: Vec<u32> = self.console.show.videos.keys().copied().collect();
        if self.video.selected.is_none_or(|n| !numbers.contains(&n)) {
            self.video.selected = numbers.first().copied();
        }
        let positions = self.video.player.positions(Instant::now());
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(220.0);
                self.video_list(ui, &positions);
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width((ui.available_width() - PREVIEW_WIDTH - 16.0).max(360.0));
                match self.video.selected {
                    Some(number) => self.video_editor(ui, number, positions.get(&number).copied()),
                    None => {
                        ui.add_space(20.0);
                        let text = format!("Aucun clip. Importez ou glissez ici des vidéos ou des photos : {}.", known_extensions());
                        ui.label(RichText::new(text).color(theme::MUTED));
                    }
                }
            });
            ui.separator();
            ui.vertical(|ui| self.video_preview(ui));
        });
    }

    fn video_output_bar(&mut self, ui: &mut egui::Ui) {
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
            if ui.button("Tout arrêter").on_hover_text("Video Off : coupe les clips, net").clicked() {
                self.run_video_line("Video Off");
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
    }

    fn video_preview(&mut self, ui: &mut egui::Ui) {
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
        ui.label(RichText::new(state).size(12.0).color(theme::MUTED));
    }

    /// Une commande des boutons de la fenêtre, annoncée comme à la ligne de commande.
    fn run_video_line(&mut self, line: &str) {
        let result = self.console.execute(line);
        if self.command_line.report(result) {
            self.mark_dirty();
        }
    }

    fn video_list(&mut self, ui: &mut egui::Ui, positions: &HashMap<u32, f64>) {
        egui::ScrollArea::vertical().id_salt("video_list").max_height(ui.available_height() - 70.0).show(ui, |ui| {
            for (number, video) in &self.console.show.videos {
                let playing = positions.contains_key(number);
                let duration = match self.video.clip(video) {
                    Some(ClipState::Ready(info)) if info.still => match video.end {
                        Some(end) => format!("photo {}", duration_text(end)),
                        None => "photo".into(),
                    },
                    Some(ClipState::Ready(info)) => duration_text(info.duration),
                    Some(ClipState::Probing) => "…".into(),
                    Some(ClipState::Failed(_)) => "illisible".into(),
                    None => String::new(),
                };
                let looped = if video.looped { "  boucle" } else { "" };
                let text = RichText::new(format!("{number}  {}  {duration}{looped}", video.name))
                    .color(if playing { theme::GO } else { theme::TEXT });
                let selected = self.video.selected == Some(*number);
                let row = ui.selectable_label(selected, text);
                let row = if playing { row.on_hover_text("Projeté") } else { row };
                if row.clicked() {
                    self.video.selected = Some(*number);
                }
            }
        });
        ui.add_space(4.0);
        let help = "Vidéos ou photos ; ou glissez des fichiers sur cette fenêtre. Ils seront copiés à côté du show à l'enregistrement";
        let all: Vec<&str> = VIDEO_EXTENSIONS.iter().chain(&PHOTO_EXTENSIONS).copied().collect();
        if ui.button("Importer…").on_hover_text(help).clicked()
            && let Some(files) = rfd::FileDialog::new()
                .add_filter("Vidéos et photos", &all)
                .add_filter("Vidéos", &VIDEO_EXTENSIONS)
                .add_filter("Photos", &PHOTO_EXTENSIONS)
                .pick_files()
            && let Some(first) = self.import_videos(&files)
        {
            self.video.selected = Some(first);
        }
        if let Some(number) = self.video.selected {
            let remove = egui::Button::new(RichText::new("Supprimer").color(egui::Color32::from_rgb(255, 138, 132)));
            if ui.add(remove).on_hover_text(format!("Retire le clip {number} du show")).clicked() {
                let _ = self.console.execute(&format!("Video {number} Off"));
                self.console.show.videos.remove(&number);
                // Les séquences qui suivaient ce clip reviennent au timecode MIDI.
                for sequence in self.console.show.sequences.values_mut().filter(|s| s.follows_video == Some(number)) {
                    sequence.follows_video = None;
                }
                self.video.selected = None;
                self.mark_dirty();
            }
        }
    }

    fn video_editor(&mut self, ui: &mut egui::Ui, number: u32, position: Option<f64>) {
        let Some(video) = self.console.show.videos.get(&number).cloned() else { return };
        let mut edited = video.clone();
        let state = self.video.clip(&video).cloned();
        let info = match &state {
            Some(ClipState::Ready(info)) => Some(info.clone()),
            _ => None,
        };
        let photo = info.as_ref().map_or(video.is_photo(), |i| i.still);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Clip {number}")).strong());
            let label = ui.label("Nom");
            ui.add(egui::TextEdit::singleline(&mut edited.name).desired_width(220.0)).labelled_by(label.id);
        });
        let file = video.file.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        ui.label(RichText::new(file).size(11.5).color(theme::MUTED)).on_hover_text(video.file.display().to_string());
        match &state {
            Some(ClipState::Ready(info)) if info.still => {
                let text = format!("Photo, {} × {}, {}", info.width, info.height, info.codec);
                ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
            }
            Some(ClipState::Ready(info)) => {
                let sound = if !info.has_audio {
                    ", sans son"
                } else if self.video.sound_loading(&video, &self.playback) {
                    ", son en préparation…"
                } else {
                    ", avec son"
                };
                let text = format!(
                    "{} × {}, {:.2} im/s, {}, {}{sound}",
                    info.width,
                    info.height,
                    info.fps,
                    info.codec,
                    duration_text(info.duration)
                );
                ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
            }
            Some(ClipState::Failed(e)) => {
                ui.colored_label(theme::DANGER, format!("Fichier illisible : {e}"));
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Lecture du fichier…");
                });
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let playing = position.is_some();
            if ui.button(if playing { "Relancer" } else { "Lancer" }).on_hover_text(format!("Video {number}")).clicked() {
                self.run_video_line(&format!("Video {number}"));
            }
            if ui.add_enabled(playing, egui::Button::new("Arrêter")).on_hover_text(format!("Video {number} Off, avec son fondu de sortie")).clicked() {
                self.run_video_line(&format!("Video {number} Off Fade {}", video.fade_out));
            }
            if let Some(position) = position {
                ui.label(RichText::new(duration_text(position)).monospace().color(theme::GO));
            }
        });
        ui.add_space(4.0);
        if photo {
            self.photo_settings(ui, &mut edited);
            if edited != video {
                self.console.show.videos.insert(number, edited);
                self.mark_dirty();
            }
            return;
        }
        let end_max = info.as_ref().map_or(36_000.0, |i| i.duration);
        egui::Grid::new("video_settings").num_columns(4).spacing([12.0, 6.0]).show(ui, |ui| {
            let label = ui.label("Entrée");
            ui.add(egui::DragValue::new(&mut edited.start).range(0.0..=end_max).speed(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id);
            let label = ui.label("Sortie");
            let mut end = edited.end.unwrap_or(end_max);
            let response = ui
                .add(egui::DragValue::new(&mut end).range(0.0..=end_max).speed(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id)
                .on_hover_text("Fin de la projection (par défaut, la fin du fichier)");
            if response.changed() {
                edited.end = (info.as_ref().is_none_or(|i| end < i.duration - 0.005)).then_some(end);
            }
            ui.end_row();
            let label = ui.label("Fondu d'entrée");
            ui.add(egui::DragValue::new(&mut edited.fade_in).range(0.0..=60.0).speed(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id)
                .on_hover_text("Depuis le noir ; le clip d'avant descend pendant ce temps (fondu enchaîné)");
            let label = ui.label("Fondu de sortie");
            ui.add(egui::DragValue::new(&mut edited.fade_out).range(0.0..=60.0).speed(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id)
                .on_hover_text("Vers le noir, avant la sortie");
            ui.end_row();
            let label = ui.label("Volume");
            ui.add_enabled(
                info.as_ref().is_none_or(|i| i.has_audio),
                egui::Slider::new(&mut edited.gain_db, -60.0..=12.0).suffix(" dB").max_decimals(1),
            )
            .labelled_by(label.id)
            .on_hover_text("Son du clip, par la carte son de la salle (fenêtre Sons)");
            ui.checkbox(&mut edited.looped, "Boucle").on_hover_text("Rejoue de l'entrée à la sortie jusqu'à Video Off");
            ui.end_row();
        });
        self.video_markers(ui, &mut edited, info.as_ref().map(|i| i.duration), position);
        if edited != video {
            self.console.show.videos.insert(number, edited);
            self.mark_dirty();
        }
    }

    /// Réglages d'une photo : combien de temps elle reste, ses fondus.
    fn photo_settings(&mut self, ui: &mut egui::Ui, video: &mut Video) {
        egui::Grid::new("photo_settings").num_columns(4).spacing([12.0, 6.0]).show(ui, |ui| {
            let label = ui.label("Durée");
            let mut hold = video.end.unwrap_or(0.0);
            let response = ui
                .add(
                    egui::DragValue::new(&mut hold)
                        .range(0.0..=36_000.0)
                        .speed(0.1)
                        .max_decimals(1)
                        .custom_formatter(|v, _| if v <= 0.0 { "jusqu'à l'arrêt".into() } else { format!("{v:.1} s") }),
                )
                .labelled_by(label.id)
                .on_hover_text("0 : la photo reste jusqu'à Video Off ou au clip suivant");
            if response.changed() {
                video.end = (hold > 0.0).then_some(hold);
            }
            ui.end_row();
            let label = ui.label("Fondu d'entrée");
            ui.add(egui::DragValue::new(&mut video.fade_in).range(0.0..=60.0).speed(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id)
                .on_hover_text("Depuis le noir ; le clip d'avant descend pendant ce temps (fondu enchaîné)");
            let label = ui.label("Fondu de sortie");
            ui.add(egui::DragValue::new(&mut video.fade_out).range(0.0..=60.0).speed(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id)
                .on_hover_text("Vers le noir : à la fin de la durée, ou avec le bouton Arrêter");
            ui.end_row();
        });
        ui.add_space(6.0);
        let text = "Une photo reste à l'écran jusqu'à Video Off, au clip suivant, ou la fin de sa durée.";
        ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
    }

    fn video_markers(&mut self, ui: &mut egui::Ui, video: &mut Video, duration: Option<f64>, position: Option<f64>) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            theme::section(ui, "Marqueurs");
            if ui.small_button("Ajouter un marqueur").on_hover_text("Au temps de la projection, sinon à l'entrée").clicked() {
                let name = format!("Marqueur {}", video.markers.len() + 1);
                video.markers.push(Marker { time: position.unwrap_or(video.start), name, command: String::new() });
                video.markers.sort_by(|a, b| a.time.total_cmp(&b.time));
            }
        });
        if video.markers.is_empty() {
            let text = "Un marqueur fait partir une commande (Go Executor 2, Macro 3, Video 4…) quand la projection le passe.";
            ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
            return;
        }
        let mut remove = None;
        for (i, marker) in video.markers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [70.0, 20.0],
                    egui::DragValue::new(&mut marker.time).range(0.0..=duration.unwrap_or(36_000.0)).speed(0.01).suffix(" s").max_decimals(2),
                )
                .on_hover_text("Temps dans le fichier");
                ui.add_sized([110.0, 20.0], egui::TextEdit::singleline(&mut marker.name).hint_text("nom"));
                let problem = folie_control::osc_out::check_commands(&marker.command).err();
                let edit = egui::TextEdit::singleline(&mut marker.command).font(egui::FontId::monospace(12.5)).hint_text("Go Executor 2; Macro 3");
                let response = ui.add_sized([220.0, 20.0], edit);
                if let Some(problem) = &problem {
                    ui.painter().rect_stroke(response.rect, 3.0, egui::Stroke::new(1.0, theme::DANGER), egui::StrokeKind::Outside);
                    response.on_hover_text(problem.as_str());
                } else {
                    response.on_hover_text("Commandes qui partent quand la projection passe ce temps ; plusieurs : séparées par « ; »");
                }
                if ui.small_button("×").on_hover_text("Retirer le marqueur").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            video.markers.remove(i);
        }
    }
}

/// Extensions des clips reconnus à l'import.
pub(crate) const VIDEO_EXTENSIONS: [&str; 9] = ["mp4", "mov", "m4v", "mkv", "webm", "avi", "mpg", "mpeg", "mxf"];

/// Un clip ou une photo, d'après l'extension.
fn is_media(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO_EXTENSIONS.iter().chain(&PHOTO_EXTENSIONS).any(|known| *known == e.to_lowercase()))
}

fn known_extensions() -> String {
    VIDEO_EXTENSIONS.iter().chain(&PHOTO_EXTENSIONS).copied().collect::<Vec<_>>().join(", ").to_uppercase()
}
