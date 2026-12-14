//! Fenêtre Sons : le pool de sons du show (import, réglages, forme d'onde avec les points
//! d'entrée et de sortie, écoute) et la sortie audio.

use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{self, Color32, RichText, Sense, Stroke};
use folie_control::timecode::TimeSource;
use folie_show::media::Sound;

use super::FolieApp;
use crate::playback_sound::{ClipState, PEAK_BLOCK};
use crate::theme;

/// État de la fenêtre Sons (pas enregistré).
#[derive(Default)]
pub struct SoundsView {
    pub selected: Option<u32>,
    devices: Option<Vec<String>>,
    /// Crêtes affichées, qui retombent doucement.
    meter: [f32; 2],
    /// Sons en lecture à l'image précédente.
    playing: Vec<u32>,
    /// Position de chaque son en salle à l'image précédente (marqueurs franchis).
    last: std::collections::HashMap<u32, f64>,
    /// Partie de la forme d'onde affichée (zoom).
    pub zoom: Option<WaveZoom>,
}

/// Partie affichée de la forme d'onde d'un son : à partir de `from`, sur `span` secondes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaveZoom {
    pub sound: u32,
    pub from: f64,
    pub span: f64,
}

impl WaveZoom {
    /// Plus petite durée affichée.
    const MIN_SPAN: f64 = 0.02;

    fn whole(sound: u32, duration: f64) -> Self {
        Self { sound, from: 0.0, span: duration }
    }

    /// Zoom de `factor` (> 1 : on s'approche) autour du temps `at`, qui reste sous la souris.
    fn zoom(&mut self, factor: f64, at: f64, duration: f64) {
        let span = (self.span / factor).clamp(Self::MIN_SPAN.min(duration), duration);
        self.from = at - (at - self.from) * span / self.span;
        self.span = span;
        self.clamp(duration);
    }

    /// Montre la plage `from..to`, avec un peu de marge.
    fn frame(&mut self, from: f64, to: f64, duration: f64) {
        let margin = (to - from) * 0.05;
        self.span = (to - from + 2.0 * margin).clamp(Self::MIN_SPAN.min(duration), duration);
        self.from = from - margin;
        self.clamp(duration);
    }

    fn clamp(&mut self, duration: f64) {
        self.span = self.span.min(duration);
        self.from = self.from.clamp(0.0, (duration - self.span).max(0.0));
    }

    fn is_whole(&self, duration: f64) -> bool {
        self.span >= duration - 1e-9
    }
}

/// Durée lisible : « 2:31.4 ».
pub(super) fn duration_text(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, (tenths / 10) % 60, tenths % 10)
}

/// Paire de sorties lisible : 0 -> « 1-2 », 1 -> « 3-4 ».
fn pair_label(pair: u32) -> String {
    format!("{}-{}", pair * 2 + 1, pair * 2 + 2)
}

/// Choix d'une paire parmi les `channels` sorties d'une carte. Rend vrai si elle change.
fn pair_combo(ui: &mut egui::Ui, id: &str, pair: &mut u32, channels: usize, label: egui::Id) -> bool {
    let pairs = (channels / 2).max(1) as u32;
    let mut chosen = *pair;
    let text = if *pair < pairs { pair_label(*pair) } else { format!("{} (absente)", pair_label(*pair)) };
    egui::ComboBox::from_id_salt(id)
        .width(90.0)
        .selected_text(text)
        .show_ui(ui, |ui| {
            for p in 0..pairs {
                ui.selectable_value(&mut chosen, p, pair_label(p));
            }
        })
        .response
        .labelled_by(label);
    let changed = chosen != *pair;
    *pair = chosen;
    changed
}

/// Fichiers audio reconnus, pour le sélecteur et le glisser-déposer.
const AUDIO_EXTENSIONS: [&str; 9] = ["wav", "aif", "aiff", "flac", "mp3", "ogg", "m4a", "aac", "mp4"];

fn is_audio(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Fichiers audio parmi ceux déposés : un dossier donne ses sons (sous-dossiers compris),
/// par ordre alphabétique. Rend aussi le nombre de fichiers laissés de côté.
pub(crate) fn audio_files(dropped: &[PathBuf]) -> (Vec<PathBuf>, usize) {
    fn walk(path: &std::path::Path, found: &mut Vec<PathBuf>, ignored: &mut usize, depth: usize) {
        if path.is_dir() {
            let Ok(entries) = std::fs::read_dir(path) else { return };
            let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            children.sort();
            for child in children {
                // Fichiers cachés (.DS_Store…) et dossiers trop profonds : ignorés sans bruit.
                if child.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) || depth > 8 {
                    continue;
                }
                walk(&child, found, ignored, depth + 1);
            }
        } else if is_audio(path) {
            found.push(path.to_path_buf());
        } else {
            *ignored += 1;
        }
    }
    let (mut found, mut ignored) = (Vec::new(), 0);
    for path in dropped {
        walk(path, &mut found, &mut ignored, 0);
    }
    (found, ignored)
}

impl FolieApp {
    /// Lecture : demandes de la console passées à la carte son, fichiers chargés.
    pub(super) fn sound_playback_tick(&mut self, ctx: &egui::Context) {
        let requests = self.console.take_sound_requests();
        for problem in self.playback.handle(requests, &self.console.show.sounds) {
            self.command_line.feedback = Some((false, problem));
        }
        if self.playback.is_open() {
            self.playback.sync(&self.console.show.sounds);
            ctx.request_repaint_after(Duration::from_millis(40));
        }
        // La lecture des sons fait partir les cues des séquences qui les suivent.
        let positions = self.playback.positions();
        for number in std::mem::take(&mut self.sounds_view.playing) {
            if !positions.contains_key(&number) {
                self.console.forget_time(TimeSource::Sound(number));
            }
        }
        for (&number, &position) in &positions {
            for outcome in self.console.time_tick(TimeSource::Sound(number), position) {
                self.command_line.feedback = Some((true, outcome.message));
            }
            // Marqueurs franchis depuis l'image précédente : leurs commandes partent.
            let previous = self.sounds_view.last.get(&number).copied();
            for result in self.console.markers_tick(number, previous, position) {
                if self.command_line.report(result) {
                    self.mark_dirty();
                }
            }
        }
        self.sounds_view.playing = positions.keys().copied().collect();
        self.sounds_view.last = positions;
    }

    /// Une commande des boutons de la fenêtre, annoncée comme à la ligne de commande.
    fn run_line(&mut self, line: &str) {
        let result = self.console.execute(line);
        if self.command_line.report(result) {
            self.mark_dirty();
        }
    }

    /// Ajoute des fichiers au pool, aux premiers numéros libres. Rend le premier ajouté.
    pub(crate) fn import_sounds(&mut self, files: &[PathBuf]) -> Option<u32> {
        let mut first = None;
        for file in files {
            let number = (1..).find(|n| !self.console.show.sounds.contains_key(n)).unwrap_or(1);
            self.console.show.sounds.insert(number, Sound::from_file(file));
            first.get_or_insert(number);
        }
        if first.is_some() {
            self.mark_dirty();
            self.playback.open();
        }
        first
    }

    /// Déplace un son dans la liste : renuméroté, avec tout ce qui le désigne (cues,
    /// macros, séquences), et ce qui joue suit.
    pub(crate) fn move_sound(&mut self, number: u32, index: usize) {
        let map = self.console.move_sound(number, index);
        if map.is_empty() {
            return;
        }
        let renumber = |n: u32| map.get(&n).copied().unwrap_or(n);
        self.playback.renumber(&map);
        for n in &mut self.sounds_view.playing {
            *n = renumber(*n);
        }
        self.sounds_view.last = std::mem::take(&mut self.sounds_view.last).into_iter().map(|(n, t)| (renumber(n), t)).collect();
        self.sounds_view.selected = self.sounds_view.selected.map(renumber);
        if let Some(zoom) = &mut self.sounds_view.zoom {
            zoom.sound = renumber(zoom.sound);
        }
        let new = renumber(number);
        let message = if map.len() > 1 { format!("Son {number} devenu le son {new}, les suivants renumérotés") } else { format!("Son {number} devenu le son {new}") };
        self.command_line.feedback = Some((true, message));
        self.mark_dirty();
    }

    pub(super) fn sounds_window(&mut self, ui: &mut egui::Ui) {
        // La sortie s'ouvre quand on vient régler les sons.
        if !self.playback.is_open() && self.playback.error.is_none() {
            self.playback.open();
        }
        if !self.playback.preview.device.is_empty() && self.playback.preview.error.is_none() {
            self.playback.open_preview();
        }
        // Fichiers ou dossiers glissés sur la fenêtre.
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            let (files, ignored) = audio_files(&dropped);
            let count = files.len();
            if let Some(first) = self.import_sounds(&files) {
                self.sounds_view.selected = Some(first);
            }
            let message = match (count, ignored) {
                (0, _) => (false, "Aucun son reconnu (WAV, AIFF, FLAC, MP3, OGG, M4A)".to_string()),
                (n, 0) => (true, format!("{n} son(s) ajouté(s)")),
                (n, i) => (true, format!("{n} son(s) ajouté(s), {i} fichier(s) ignoré(s)")),
            };
            self.command_line.feedback = Some(message);
        }
        let hovering = ui.input(|i| !i.raw.hovered_files.is_empty());
        let (positions, peaks) = self.playback.status();
        for (shown, peak) in self.sounds_view.meter.iter_mut().zip(peaks) {
            *shown = (*shown * 0.85).max(peak);
        }
        self.sound_output_bar(ui);
        ui.add_space(6.0);
        let numbers: Vec<u32> = self.console.show.sounds.keys().copied().collect();
        if self.sounds_view.selected.is_none_or(|n| !numbers.contains(&n)) {
            self.sounds_view.selected = numbers.first().copied();
        }
        if hovering {
            let rect = ui.available_rect_before_wrap();
            ui.painter().rect_filled(rect, theme::RADIUS, theme::INFO.gamma_multiply(0.18));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Déposez les sons ici (fichiers ou dossiers)",
                egui::FontId::proportional(16.0),
                theme::TEXT,
            );
        }
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(220.0);
                self.sound_list(ui, &positions);
            });
            ui.separator();
            ui.vertical(|ui| match self.sounds_view.selected {
                Some(number) => self.sound_editor(ui, number, positions.get(&number).copied()),
                None => {
                    ui.add_space(20.0);
                    ui.label(
                        RichText::new("Aucun son. Importez ou glissez ici des fichiers : WAV, AIFF, FLAC, MP3, OGG, M4A.")
                            .color(theme::MUTED),
                    );
                }
            });
        });
    }

    fn sound_output_bar(&mut self, ui: &mut egui::Ui) {
        let devices = self.sounds_view.devices.get_or_insert_with(folie_audio::player::output_devices).clone();
        ui.horizontal(|ui| {
            let label = ui.label("Salle");
            let current = if self.playback.device.is_empty() { "celle du système".to_string() } else { self.playback.device.clone() };
            let mut chosen = self.playback.device.clone();
            egui::ComboBox::from_id_salt("sound_output")
                .width(240.0)
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, String::new(), "celle du système");
                    for name in &devices {
                        ui.selectable_value(&mut chosen, name.clone(), name);
                    }
                })
                .response
                .labelled_by(label.id)
                .on_hover_text("Carte son, sortie intégrée, ou BlackHole pour passer par un autre logiciel");
            if chosen != self.playback.device {
                self.playback.set_device(chosen);
                self.file.storage.set_sound_output(&self.playback.device);
            }
            if ui.button("Tout arrêter").on_hover_text("Sound Off").clicked() {
                self.run_line("Sound Off");
            }
            meter(ui, self.sounds_view.meter);
            if let Some(name) = self.playback.device_name() {
                let text = format!("ouverte : {name} ({} sorties)", self.playback.channels());
                ui.label(RichText::new(text).size(11.0).color(theme::MUTED));
            }
        });
        ui.horizontal(|ui| {
            let label = ui.label("Pré-écoute");
            let current = if self.playback.preview.device.is_empty() { "aucune".to_string() } else { self.playback.preview.device.clone() };
            let mut chosen = self.playback.preview.device.clone();
            egui::ComboBox::from_id_salt("sound_preview_output")
                .width(240.0)
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, String::new(), "aucune");
                    for name in &devices {
                        ui.selectable_value(&mut chosen, name.clone(), name);
                    }
                })
                .response
                .labelled_by(label.id)
                .on_hover_text("Casque : « Écouter » y joue, la salle n'entend rien. Prise casque du Mac, autre carte son…");
            if chosen != self.playback.preview.device {
                self.playback.set_preview_device(chosen);
                self.file.storage.set_sound_preview_output(&self.playback.preview.device);
            }
            // Carte à plus de deux sorties : la paire du casque.
            let channels = self.playback.preview_channels();
            if channels > 2 || self.playback.preview.pair != 0 {
                let label = ui.label("sorties");
                let mut pair = self.playback.preview.pair;
                if pair_combo(ui, "sound_preview_pair", &mut pair, channels, label.id) {
                    self.playback.set_preview_pair(pair);
                    self.file.storage.set_sound_preview_pair(pair);
                }
            }
            let pair = self.playback.preview.pair;
            let salle_uses = |n: u32| self.console.show.sounds.values().any(|s| s.pair == n);
            match self.playback.preview_device_name() {
                Some(_) if self.playback.preview_shares_output() && (pair == 0 || salle_uses(pair)) => {
                    let text = format!("mêmes sorties ({}) que des sons de la salle : la salle entendra", pair_label(pair));
                    ui.label(RichText::new(text).size(11.0).color(theme::EXECUTOR));
                }
                Some(_) if self.playback.preview_shares_output() => {
                    let text = format!("sur la carte de la salle, sorties {}", pair_label(pair));
                    ui.label(RichText::new(text).size(11.0).color(theme::MUTED));
                }
                Some(name) => {
                    ui.label(RichText::new(format!("ouverte : {name} ({channels} sorties)")).size(11.0).color(theme::MUTED));
                }
                None => {
                    ui.label(RichText::new("sans pré-écoute, « Écouter » joue en salle").size(11.0).color(theme::MUTED));
                }
            }
        });
        if let Some(e) = &self.playback.error {
            ui.colored_label(theme::DANGER, format!("Sortie audio : {e}"));
        }
        if let Some(e) = &self.playback.preview.error {
            ui.colored_label(theme::DANGER, format!("Pré-écoute : {e}"));
        }
    }

    fn sound_list(&mut self, ui: &mut egui::Ui, positions: &std::collections::HashMap<u32, f64>) {
        // Glisser un son à une autre place de la liste : (son déplacé, place visée).
        let mut moved: Option<(u32, usize)> = None;
        egui::ScrollArea::vertical().id_salt("sound_list").max_height(ui.available_height() - 70.0).show(ui, |ui| {
            let count = self.console.show.sounds.len();
            for (place, (number, sound)) in self.console.show.sounds.iter().enumerate() {
                let playing = positions.contains_key(number);
                let duration = match self.playback.clip(sound) {
                    Some(ClipState::Ready { clip, .. }) => duration_text(clip.duration()),
                    Some(ClipState::Loading) => "…".into(),
                    Some(ClipState::Failed(_)) => "illisible".into(),
                    None => String::new(),
                };
                let group = if sound.group == 0 { String::new() } else { format!("  G{}", sound.group) };
                let then = sound.then.map(|n| format!("  puis {n}")).unwrap_or_default();
                let text = RichText::new(format!("{number}  {}  {duration}{group}{then}", sound.name))
                    .color(if playing { theme::GO } else { theme::TEXT });
                let selected = self.sounds_view.selected == Some(*number);
                let row = ui.selectable_label(selected, text).interact(Sense::drag());
                let row = if playing { row.on_hover_text("En lecture") } else { row };
                if row.clicked() {
                    self.sounds_view.selected = Some(*number);
                }
                row.dnd_set_drag_payload(*number);
                if row.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                }
                // Au-dessus ou au-dessous de la ligne survolée, selon la moitié.
                let below = ui.input(|i| i.pointer.interact_pos()).is_some_and(|p| p.y > row.rect.center().y);
                if row.dnd_hover_payload::<u32>().is_some_and(|d| *d != *number) {
                    let y = if below { row.rect.bottom() } else { row.rect.top() };
                    ui.painter().hline(row.rect.x_range(), y, Stroke::new(2.0, theme::SELECTION));
                }
                if let Some(dragged) = row.dnd_release_payload::<u32>().filter(|d| **d != *number) {
                    let from = self.console.show.sounds.keys().position(|n| n == &*dragged).unwrap_or(0);
                    let target = place + usize::from(below);
                    let index = if from < target { target - 1 } else { target };
                    moved = Some((*dragged, index.min(count - 1)));
                }
            }
        });
        if let Some((number, index)) = moved {
            self.move_sound(number, index);
        }
        ui.add_space(4.0);
        let help = "Ou glissez des fichiers (ou un dossier) sur cette fenêtre. Ils seront copiés à côté du show à l'enregistrement";
        if ui.button("Importer des sons…").on_hover_text(help).clicked()
            && let Some(files) = rfd::FileDialog::new().add_filter("Son", &AUDIO_EXTENSIONS).pick_files()
            && let Some(first) = self.import_sounds(&files)
        {
            self.sounds_view.selected = Some(first);
        }
        if let Some(number) = self.sounds_view.selected {
            let remove = egui::Button::new(RichText::new("Supprimer").color(Color32::from_rgb(255, 138, 132)));
            if ui.add(remove).on_hover_text(format!("Retire le son {number} du show")).clicked() {
                let _ = self.console.execute(&format!("Sound {number} Off"));
                self.console.show.sounds.remove(&number);
                self.sounds_view.selected = None;
                self.mark_dirty();
            }
        }
    }

    fn sound_editor(&mut self, ui: &mut egui::Ui, number: u32, position: Option<f64>) {
        let Some(sound) = self.console.show.sounds.get(&number).cloned() else { return };
        let mut edited = sound.clone();
        // Clic sur la forme d'onde : pré-écoute depuis ce point.
        let mut listen_from = None;
        let state = self.playback.clip(&sound);
        let duration = match state {
            Some(ClipState::Ready { clip, .. }) => Some(clip.duration()),
            _ => None,
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Son {number}")).strong());
            let label = ui.label("Nom");
            ui.add(egui::TextEdit::singleline(&mut edited.name).desired_width(220.0)).labelled_by(label.id);
        });
        let file = sound.file.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        ui.label(RichText::new(file).size(11.5).color(theme::MUTED)).on_hover_text(sound.file.display().to_string());
        ui.add_space(4.0);
        match state {
            Some(ClipState::Ready { clip, peaks }) => {
                let duration = clip.duration().max(1e-6);
                let zoom = match self.sounds_view.zoom {
                    Some(z) if z.sound == number => z,
                    _ => WaveZoom::whole(number, duration),
                };
                let mut zoom = zoom;
                zoom.clamp(duration);
                ui.horizontal(|ui| {
                    let whole = zoom.is_whole(duration);
                    let center = zoom.from + zoom.span / 2.0;
                    if ui.add_enabled(zoom.span > WaveZoom::MIN_SPAN, egui::Button::new("Zoom avant").small()).on_hover_text(format!("Ou {} + molette, ou pincer, sur la forme d'onde", theme::CMD)).clicked() {
                        zoom.zoom(2.0, center, duration);
                    }
                    if ui.add_enabled(!whole, egui::Button::new("Zoom arrière").small()).clicked() {
                        zoom.zoom(0.5, center, duration);
                    }
                    if ui.add_enabled(!whole, egui::Button::new("Tout").small()).on_hover_text("Tout le fichier").clicked() {
                        zoom = WaveZoom::whole(number, duration);
                    }
                    if ui.add(egui::Button::new("Entrée-sortie").small()).on_hover_text("Cadrer la partie jouée").clicked() {
                        zoom.frame(edited.start, edited.end.unwrap_or(duration), duration);
                    }
                    if !zoom.is_whole(duration) {
                        let text = format!("{} à {}", duration_text(zoom.from), duration_text(zoom.from + zoom.span));
                        ui.label(RichText::new(text).size(11.0).monospace().color(theme::MUTED));
                    }
                });
                let previewing = self.playback.preview_position().filter(|(n, _)| *n == number).map(|(_, t)| t);
                let heads = Heads { show: position, preview: previewing, click_to_listen: self.playback.has_preview() };
                if let Some(t) = waveform(ui, clip, peaks, &mut zoom, &mut edited, heads) {
                    listen_from = Some(t);
                }
                self.sounds_view.zoom = Some(zoom);
            }
            Some(ClipState::Failed(e)) => {
                ui.colored_label(theme::DANGER, format!("Fichier illisible : {e}"));
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Chargement du fichier…");
                });
            }
        }
        ui.add_space(4.0);
        let end_max = duration.unwrap_or(36_000.0);
        egui::Grid::new("sound_settings").num_columns(4).spacing([12.0, 6.0]).show(ui, |ui| {
            let label = ui.label("Entrée");
            ui.add(egui::DragValue::new(&mut edited.start).range(0.0..=end_max).speed(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id);
            let label = ui.label("Sortie");
            let mut end = edited.end.unwrap_or(end_max);
            let response = ui
                .add(egui::DragValue::new(&mut end).range(0.0..=end_max).speed(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id)
                .on_hover_text("Fin de la lecture (par défaut, la fin du fichier)");
            if response.changed() {
                edited.end = (duration.is_none_or(|d| end < d - 0.005)).then_some(end);
            }
            ui.end_row();
            let label = ui.label("Volume");
            ui.horizontal(|ui| {
                let response = ui
                    .add(egui::Slider::new(&mut edited.gain_db, -60.0..=12.0).suffix(" dB").max_decimals(1))
                    .labelled_by(label.id)
                    .on_hover_text(format!("{}-clic ou double-clic : retour à 0 dB", theme::ALT));
                // Retour à 0 dB comme sur un fader de console : double-clic ou Option-clic,
                // et un cran à 0 dB quand on glisse.
                // Le curseur d'egui ne capte que le glissé : le double-clic se lit sur le pointeur.
                let (alt, double) = ui.input(|i| (i.modifiers.alt, i.pointer.button_double_clicked(egui::PointerButton::Primary)));
                let reset = (double && response.hovered()) || (alt && (response.changed() || response.dragged()));
                let detent = response.dragged() && edited.gain_db.abs() < 0.75;
                if reset || detent {
                    edited.gain_db = 0.0;
                }
                if ui.add_enabled(edited.gain_db != 0.0, egui::Button::new("0 dB").small()).on_hover_text("Volume d'origine du fichier").clicked() {
                    edited.gain_db = 0.0;
                }
            });
            ui.checkbox(&mut edited.looped, "En boucle");
            ui.label("");
            ui.end_row();
            let label = ui.label("Fondu d'entrée");
            ui.add(egui::DragValue::new(&mut edited.fade_in).range(0.0..=60.0).speed(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id);
            let label = ui.label("Fondu de sortie");
            ui.add(egui::DragValue::new(&mut edited.fade_out).range(0.0..=60.0).speed(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id)
                .on_hover_text("Avant le point de sortie");
            ui.end_row();
            let label = ui.label("Groupe");
            ui.add(
                egui::DragValue::new(&mut edited.group)
                    .range(0..=99)
                    .speed(0.1)
                    .custom_formatter(|g, _| if g < 0.5 { "aucun".into() } else { format!("{g:.0}") })
                    .custom_parser(|t| match t.trim() {
                        "" | "aucun" | "-" => Some(0.0),
                        t => t.parse::<u32>().ok().map(f64::from),
                    }),
            )
            .labelled_by(label.id)
            .on_hover_text("Comme sur un sampleur : un son qui part coupe net ceux de son groupe");
            let others = self.console.show.sounds.iter().filter(|(n, s)| **n != number && edited.group != 0 && s.group == edited.group).count();
            if others > 0 {
                ui.label(RichText::new(format!("coupe {others} autre(s) son(s)")).size(11.0).color(theme::MUTED));
            }
            ui.end_row();
            // Enchaînement : le son qui part à la fin de celui-ci.
            let label = ui.label("Puis");
            let names: Vec<(u32, String)> = self.console.show.sounds.iter().map(|(n, s)| (*n, s.name.clone())).collect();
            let name_of = |n: u32| {
                let name = names.iter().find(|(m, _)| *m == n).map_or("absent", |(_, name)| name.as_str());
                if n == number { format!("{n}  {name} (lui-même)") } else { format!("{n}  {name}") }
            };
            egui::ComboBox::from_id_salt("sound_then")
                .width(160.0)
                .selected_text(edited.then.map_or("rien".to_string(), name_of))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut edited.then, None, "rien");
                    for (n, _) in &names {
                        ui.selectable_value(&mut edited.then, Some(*n), name_of(*n));
                    }
                })
                .response
                .labelled_by(label.id)
                .on_hover_text("Part quand ce son arrive à sa sortie ; pas s'il est arrêté");
            if edited.then.is_some() {
                use folie_show::media::Transition;
                let seconds = match edited.transition {
                    Transition::End => 2.0,
                    Transition::Pause(s) | Transition::Crossfade(s) => s,
                };
                let mode = |t: &Transition| match t {
                    Transition::End => "à la fin",
                    Transition::Pause(_) => "après une pause",
                    Transition::Crossfade(_) => "en fondu croisé",
                };
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("sound_transition")
                        .width(130.0)
                        .selected_text(mode(&edited.transition))
                        .show_ui(ui, |ui| {
                            for t in [Transition::End, Transition::Pause(seconds), Transition::Crossfade(seconds)] {
                                let selected = std::mem::discriminant(&t) == std::mem::discriminant(&edited.transition);
                                if ui.selectable_label(selected, mode(&t)).clicked() {
                                    edited.transition = t;
                                }
                            }
                        })
                        .response
                        .on_hover_text("Enchaînement");
                    if let Transition::Pause(s) | Transition::Crossfade(s) = &mut edited.transition {
                        ui.add(egui::DragValue::new(s).range(0.0..=60.0).speed(0.05).suffix(" s").max_decimals(2))
                            .on_hover_text("Durée de la pause ou du fondu croisé");
                    }
                });
                if edited.looped {
                    ui.label(RichText::new("en boucle : il ne finit pas, rien ne suit").size(11.0).color(theme::EXECUTOR));
                }
            }
            ui.end_row();
            // Carte à plus de deux sorties : où part ce son.
            let channels = self.playback.channels();
            if channels > 2 || edited.pair != 0 {
                let label = ui.label("Sorties");
                pair_combo(ui, "sound_pair", &mut edited.pair, channels, label.id);
                let shared = self.playback.preview_shares_output() && self.playback.preview.pair == edited.pair;
                if shared {
                    ui.label(RichText::new("ce sont aussi celles de la pré-écoute").size(11.0).color(theme::EXECUTOR));
                }
                ui.end_row();
            }
        });
        if edited.end.is_some_and(|e| e <= edited.start) {
            edited.end = None;
        }
        self.markers_list(ui, number, &mut edited, duration, position, &mut listen_from);
        ui.add_space(6.0);
        let preview = self.playback.has_preview();
        let previewing = self.playback.preview_position().filter(|(n, _)| *n == number).map(|(_, t)| t);
        ui.horizontal(|ui| {
            let playing = position.is_some();
            if preview {
                // Avec une pré-écoute, « Écouter » reste dans le casque ; la salle a son bouton.
                if ui.button(RichText::new("Écouter").strong()).on_hover_text("Dans la pré-écoute : la salle n'entend rien").clicked() {
                    listen_from = Some(-1.0);
                }
                if ui.button("En salle").on_hover_text(format!("Sound {number}")).clicked() {
                    self.run_line(&format!("Sound {number}"));
                }
            } else if ui.button(RichText::new("Écouter").strong()).on_hover_text(format!("Sound {number}, en salle")).clicked() {
                self.run_line(&format!("Sound {number}"));
            }
            let stop = egui::Button::new("Arrêter");
            if ui.add_enabled(playing || previewing.is_some(), stop).on_hover_text(format!("Pré-écoute, et en salle : Sound {number} Off Fade 1")).clicked() {
                if previewing.is_some() {
                    self.playback.stop_preview();
                }
                if playing {
                    self.run_line(&format!("Sound {number} Off Fade 1"));
                }
            }
            if let Some(t) = position {
                ui.label(RichText::new(duration_text(t)).monospace().color(theme::GO)).on_hover_text("En salle");
            }
            if let Some(t) = previewing {
                ui.label(RichText::new(format!("casque {}", duration_text(t))).monospace().color(theme::EXECUTOR));
            }
            ui.label(
                RichText::new(format!("Dans une cue : clic droit, Au départ : Sound {number}"))
                    .size(11.0)
                    .color(theme::MUTED),
            );
        });
        if let Some(from) = listen_from {
            let from = (from >= 0.0).then_some(from);
            if let Some(problem) = self.playback.preview_sound(number, from, &self.console.show.sounds) {
                self.command_line.feedback = Some((false, problem));
            }
        }
        if edited != sound {
            if edited.gain_db != sound.gain_db {
                self.playback.set_gain(number, edited.gain_db);
                self.playback.set_preview_gain(number, edited.gain_db);
            }
            let chain_changed = (edited.then, edited.transition) != (sound.then, sound.transition);
            self.console.show.sounds.insert(number, edited);
            if chain_changed {
                self.playback.requeue(number, &self.console.show.sounds);
            }
            self.mark_dirty();
        }
    }
}

impl FolieApp {
    /// Marqueurs du son : temps, nom, commande ; ajouter, écouter d'un peu avant, retirer.
    fn markers_list(
        &mut self,
        ui: &mut egui::Ui,
        number: u32,
        sound: &mut Sound,
        duration: Option<f64>,
        position: Option<f64>,
        listen_from: &mut Option<f64>,
    ) {
        let preview = self.playback.has_preview();
        let previewing = self.playback.preview_position().filter(|(n, _)| *n == number).map(|(_, t)| t);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            theme::section(ui, "Marqueurs");
            let help = "Au temps de la lecture (pré-écoute ou salle), sinon à l'entrée. Ou double-clic sur la forme d'onde";
            if ui.small_button("Ajouter un marqueur").on_hover_text(help).clicked() {
                add_marker(sound, previewing.or(position).unwrap_or(sound.start));
            }
        });
        if sound.markers.is_empty() {
            let text = "Un marqueur fait partir une commande (Go Executor 2, Macro 3, Sound 4…) quand la lecture en salle le passe.";
            ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
            return;
        }
        let mut remove = None;
        for (i, marker) in sound.markers.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [70.0, 20.0],
                    egui::DragValue::new(&mut marker.time)
                        .range(0.0..=duration.unwrap_or(36_000.0))
                        .speed(0.01)
                        .suffix(" s")
                        .max_decimals(2),
                )
                .on_hover_text("Temps dans le fichier");
                ui.add_sized([120.0, 20.0], egui::TextEdit::singleline(&mut marker.name).hint_text("nom"));
                let problem = folie_control::osc_out::check_commands(&marker.command).err();
                let edit = egui::TextEdit::singleline(&mut marker.command)
                    .font(egui::FontId::monospace(12.5))
                    .hint_text("Go Executor 2; Macro 3");
                let response = ui.add_sized([280.0, 20.0], edit);
                if let Some(problem) = &problem {
                    ui.painter().rect_stroke(response.rect, 3.0, Stroke::new(1.0, theme::DANGER), egui::StrokeKind::Outside);
                    response.on_hover_text(problem.as_str());
                } else {
                    response.on_hover_text("Commandes qui partent quand la lecture en salle passe ce temps ; plusieurs : séparées par « ; »");
                }
                if preview && ui.small_button("Écouter").on_hover_text("Pré-écoute 2 s avant le marqueur").clicked() {
                    *listen_from = Some((marker.time - 2.0).max(0.0));
                }
                if ui.small_button("×").on_hover_text("Retirer le marqueur").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            sound.markers.remove(i);
        }
    }
}

/// Vu-mètre de sortie, gauche et droite.
fn meter(ui: &mut egui::Ui, peaks: [f32; 2]) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(120.0, 14.0), Sense::hover());
    let painter = ui.painter();
    for (i, peak) in peaks.iter().enumerate() {
        let row = egui::Rect::from_min_size(rect.min + egui::vec2(0.0, i as f32 * 7.0), egui::vec2(rect.width(), 5.0));
        painter.rect_filled(row, 2.0, theme::BG);
        let width = row.width() * peak.clamp(0.0, 1.0);
        let color = if *peak >= 0.99 { theme::DANGER } else { theme::GO };
        painter.rect_filled(egui::Rect::from_min_size(row.min, egui::vec2(width, row.height())), 2.0, color);
    }
    response.widget_info(|| egui::WidgetInfo::slider(false, f64::from(peaks[0].max(peaks[1])) * 100.0, "Niveau de sortie"));
}

/// Crête de la tranche `from..to` (en images) : par les crêtes gardées si la tranche
/// est large, dans le fichier lui-même sinon.
fn peak_between(clip: &folie_audio::player::Clip, blocks: &[f32], from: usize, to: usize) -> f32 {
    let to = to.min(clip.frames()).max(from + 1);
    if to - from > 2 * PEAK_BLOCK && !blocks.is_empty() {
        let last = blocks.len() - 1;
        blocks[(from / PEAK_BLOCK).min(last)..=((to - 1) / PEAK_BLOCK).min(last)].iter().fold(0.0f32, |m, p| m.max(*p))
    } else {
        let samples = &clip.samples;
        samples.get(from * 2..(to * 2).min(samples.len())).map_or(0.0, |s| s.iter().fold(0.0f32, |m, v| m.max(v.abs())))
    }
}

/// Ce que la souris a pris sur la forme d'onde.
#[derive(Clone, Copy)]
enum Grab {
    Start,
    End,
    Marker(usize),
    Pan,
}

/// Ajoute un marqueur à ce temps, à sa place dans la liste.
fn add_marker(sound: &mut Sound, time: f64) {
    let name = format!("Marqueur {}", sound.markers.len() + 1);
    sound.markers.push(folie_show::media::Marker { time, name, command: String::new() });
    sound.markers.sort_by(|a, b| a.time.total_cmp(&b.time));
}

/// Têtes de lecture de la forme d'onde : en salle, dans la pré-écoute.
struct Heads {
    show: Option<f64>,
    preview: Option<f64>,
    /// Un clic fait écouter depuis ce point (seulement s'il y a une pré-écoute).
    click_to_listen: bool,
}

/// Forme d'onde : la partie jouée en clair, les points d'entrée et de sortie à la souris,
/// la tête de lecture. Zoom : Cmd + molette ou pincer, autour de la souris ; défilement par
/// la molette horizontale, ou en glissant ailleurs que sur une poignée.
fn waveform(
    ui: &mut egui::Ui,
    clip: &folie_audio::player::Clip,
    blocks: &[f32],
    zoom: &mut WaveZoom,
    sound: &mut Sound,
    heads: Heads,
) -> Option<f64> {
    let duration = clip.duration().max(1e-6);
    let width = ui.available_width().clamp(200.0, 900.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 90.0), Sense::click_and_drag());
    let t_of_x = |zoom: &WaveZoom, x: f32| zoom.from + ((x - rect.left()) / rect.width()) as f64 * zoom.span;

    // Zoom et défilement, souris au-dessus.
    if response.hovered() {
        let (factor, scroll, pointer) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta.x, i.pointer.hover_pos()));
        if factor != 1.0
            && let Some(pos) = pointer
        {
            let at = t_of_x(zoom, pos.x);
            zoom.zoom(f64::from(factor), at, duration);
        }
        if scroll != 0.0 {
            zoom.from -= f64::from(scroll / rect.width()) * zoom.span;
            zoom.clamp(duration);
        }
    }
    let x_at = |zoom: &WaveZoom, t: f64| rect.left() + ((t - zoom.from) / zoom.span) as f32 * rect.width();
    let end = sound.end.unwrap_or(duration);

    // Arrondi au centième, ou à l'image près quand on est très près.
    let step = if zoom.span < 2.0 { 1.0 / clip.rate.max(1) as f64 } else { 0.01 };
    let snap = |zoom: &WaveZoom, x: f32| ((t_of_x(zoom, x).clamp(0.0, duration) / step).round() * step).min(duration);

    // Glisser : un marqueur tout proche, sinon la poignée (entrée ou sortie) la plus
    // proche suit la souris. Zoomé, on ne prend une poignée que tout près ; ailleurs, on
    // fait défiler.
    let grab_id = response.id.with("grab");
    if response.drag_started()
        && let Some(pos) = response.interact_pointer_pos()
    {
        let marker = sound
            .markers
            .iter()
            .enumerate()
            .map(|(i, m)| (i, (pos.x - x_at(zoom, m.time)).abs()))
            .filter(|(_, d)| *d <= 8.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| Grab::Marker(i));
        let (to_start, to_end) = ((pos.x - x_at(zoom, sound.start)).abs(), (pos.x - x_at(zoom, end)).abs());
        let handle = if zoom.is_whole(duration) || to_start.min(to_end) <= 12.0 {
            if to_start <= to_end { Grab::Start } else { Grab::End }
        } else {
            Grab::Pan
        };
        ui.data_mut(|d| d.insert_temp(grab_id, marker.unwrap_or(handle)));
    }
    if response.dragged()
        && let Some(pos) = response.interact_pointer_pos()
    {
        match ui.data(|d| d.get_temp::<Grab>(grab_id)).unwrap_or(Grab::Pan) {
            Grab::Start => sound.start = snap(zoom, pos.x).min(end - 0.01).max(0.0),
            Grab::End => {
                let t = snap(zoom, pos.x).max(sound.start + 0.01);
                sound.end = (t < duration - 0.005).then_some(t);
            }
            Grab::Marker(i) => {
                if let Some(marker) = sound.markers.get_mut(i) {
                    marker.time = snap(zoom, pos.x);
                }
            }
            Grab::Pan => {
                zoom.from -= f64::from(response.drag_delta().x / rect.width()) * zoom.span;
                zoom.clamp(duration);
            }
        }
    }
    if response.drag_stopped() {
        sound.markers.sort_by(|a, b| a.time.total_cmp(&b.time));
    }
    // Double-clic : un marqueur à cet endroit.
    if response.double_clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        add_marker(sound, snap(zoom, pos.x));
    }

    let x_of = |t: f64| x_at(zoom, t);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, theme::BG);
    let middle = rect.center().y;
    let half = rect.height() / 2.0 - 4.0;
    // Une colonne par point d'écran.
    let columns = (rect.width().round() as usize).max(1);
    let rate = clip.rate.max(1) as f64;
    for c in 0..columns {
        let t0 = zoom.from + c as f64 / columns as f64 * zoom.span;
        let t1 = zoom.from + (c + 1) as f64 / columns as f64 * zoom.span;
        let peak = peak_between(clip, blocks, (t0 * rate) as usize, (t1 * rate).ceil() as usize);
        let t = (t0 + t1) / 2.0;
        let inside = t >= sound.start && t <= end;
        let color = if inside { theme::INFO } else { theme::INFO.gamma_multiply(0.25) };
        let x = rect.left() + (c as f32 + 0.5) / columns as f32 * rect.width();
        let h = (peak.clamp(0.0, 1.0) * half).max(0.5);
        painter.line_segment([egui::pos2(x, middle - h), egui::pos2(x, middle + h)], Stroke::new(rect.width() / columns as f32 + 0.3, color));
    }
    for (t, label) in [(sound.start, "entrée"), (end, "sortie")] {
        let x = x_of(t);
        painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], Stroke::new(2.0, theme::SELECTION));
        painter.text(egui::pos2(x + 3.0, rect.top() + 2.0), egui::Align2::LEFT_TOP, label, egui::FontId::proportional(10.5), theme::SELECTION);
    }
    // Marqueurs : trait violet et nom en bas.
    for marker in &sound.markers {
        let x = x_of(marker.time);
        if x < rect.left() || x > rect.right() {
            continue;
        }
        painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], Stroke::new(1.5, theme::EFFECT));
        let name = if marker.name.is_empty() { "marqueur" } else { marker.name.as_str() };
        painter.text(egui::pos2(x + 3.0, rect.bottom() - 3.0), egui::Align2::LEFT_BOTTOM, name, egui::FontId::proportional(10.5), theme::EFFECT);
    }
    for (t, color) in [(heads.show, theme::GO), (heads.preview, theme::EXECUTOR)] {
        if let Some(t) = t {
            let x = x_of(t);
            painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], Stroke::new(1.5, color));
        }
    }
    // Zoomé : où l'on est dans le fichier, en bas.
    if !zoom.is_whole(duration) {
        let bar = egui::Rect::from_min_size(egui::pos2(rect.left(), rect.bottom() - 3.0), egui::vec2(rect.width(), 3.0));
        let left = bar.left() + (zoom.from / duration) as f32 * bar.width();
        let w = ((zoom.span / duration) as f32 * bar.width()).max(4.0);
        painter.rect_filled(egui::Rect::from_min_size(egui::pos2(left, bar.top()), egui::vec2(w, bar.height())), 1.5, theme::MUTED);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Forme d'onde : glisser les points d'entrée et de sortie"));
    let response = if heads.click_to_listen { response.on_hover_text("Clic : écouter d'ici dans la pré-écoute") } else { response };
    if heads.click_to_listen
        && response.clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        return Some(t_of_x(zoom, pos.x).clamp(0.0, duration));
    }
    None
}
