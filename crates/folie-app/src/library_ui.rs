//! Import d'une fiche dans la bibliothèque de l'utilisateur : aperçu de ce que Folie
//! en comprend, constructeur et modèle à confirmer, puis rangement.

use std::path::Path;

use eframe::egui::{self, Key, RichText};
use folie_fixture::library::{self, Entry, slug};
use folie_fixture::{FixtureType, Library, Origin, gdtf, ofl, qxf};

use crate::theme;

/// Fiche choisie, en attente de confirmation.
pub struct ImportDialog {
    json: String,
    preview: FixtureType,
    manufacturer: String,
    model: String,
    replace: bool,
    error: Option<String>,
    /// Remarques sur la conversion (GDTF).
    notes: Vec<String>,
}

/// Ce que la boîte a donné à cette image.
pub enum ImportOutcome {
    Open,
    Cancelled,
    /// Clé de la fiche rangée.
    Imported(String),
}

impl ImportDialog {
    /// Fiche OFL (`.json`), GDTF (`.gdtf`) ou QLC+ (`.qxf`), convertie au passage.
    pub fn from_file(path: &Path, library: &Library) -> Result<Self, String> {
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("qxf")) {
            let xml = std::fs::read_to_string(path).map_err(|e| format!("{} : {e}", path.display()))?;
            let converted = qxf::convert(&xml)?;
            let mut dialog = Self::from_json(converted.ofl_json, None, library)?.with_manufacturer(&converted.manufacturer);
            dialog.notes = converted.warnings;
            dialog.notes.insert(0, "Convertie depuis QLC+".into());
            return Ok(dialog);
        }
        let gdtf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gdtf"));
        if gdtf {
            let bytes = std::fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
            let converted = gdtf::convert_archive(&bytes)?;
            let mut dialog = Self::from_json(converted.ofl_json, None, library)?.with_manufacturer(&converted.manufacturer);
            dialog.notes = converted.warnings;
            dialog.notes.insert(0, "Convertie depuis GDTF".into());
            return Ok(dialog);
        }
        let json = std::fs::read_to_string(path).map_err(|e| format!("{} : {e}", path.display()))?;
        let folder = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        Self::from_json(json, folder.as_deref(), library)
    }

    /// `folder` : dossier du fichier ; dans une copie de la bibliothèque OFL, c'est le constructeur.
    pub fn from_json(json: String, folder: Option<&str>, library: &Library) -> Result<Self, String> {
        let preview = ofl::parse(&json, "import/apercu", "").map_err(|e| format!("Fiche illisible : {e}"))?;
        let manufacturer = folder
            .map(slug)
            .and_then(|key| library.entries().iter().find(|f| f.key.starts_with(&format!("{key}/"))))
            .map(|f| f.manufacturer.clone())
            .unwrap_or_default();
        let model = preview.name.clone();
        Ok(Self { json, preview, manufacturer, model, replace: false, error: None, notes: Vec::new() })
    }

    /// Constructeur connu d'avance (fiche venue de la recherche en ligne).
    pub fn with_manufacturer(mut self, name: &str) -> Self {
        if !name.is_empty() {
            self.manufacturer = name.to_string();
        }
        self
    }

    pub fn key(&self) -> String {
        format!("{}/{}", slug(&self.manufacturer), slug(&self.model))
    }


    /// Range la fiche ; l'erreur reste affichée dans la boîte.
    pub fn confirm(&mut self, user_dir: &Path) -> Option<String> {
        match library::install(user_dir, &self.manufacturer, &self.model, &self.json, self.replace) {
            Ok(key) => Some(key),
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, library: &Library, user_dir: &Path) -> ImportOutcome {
        let mut outcome = ImportOutcome::Open;
        let key = self.key();
        let existing = library.get(&key).map(|_| library.is_user(&key));
        let ready = !slug(&self.manufacturer).is_empty() && !slug(&self.model).is_empty();
        // Une fiche de même clé n'est remplacée que si on l'a demandé.
        let allowed = ready && (existing.is_none() || self.replace);
        let response = egui::Modal::new(egui::Id::unique("import_fixture")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.heading("Importer une fiche");
            ui.add_space(4.0);
            ui.label(RichText::new(&self.preview.name).strong());
            for mode in &self.preview.modes {
                let heads = if mode.heads.len() > 1 { format!(", {} cellules", mode.heads.len()) } else { String::new() };
                ui.label(
                    RichText::new(format!("{} : {}{heads}", mode.name, channels(mode.footprint))).color(theme::MUTED),
                );
            }
            if !self.notes.is_empty() {
                ui.label(RichText::new(self.notes.join(" ; ")).size(11.5).color(theme::MUTED));
            }
            if !self.preview.warnings.is_empty() {
                ui.label(
                    RichText::new(format!("Ignoré : {}", self.preview.warnings.join(" ; ")))
                        .size(11.5)
                        .color(theme::MUTED),
                );
            }
            ui.add_space(8.0);
            egui::Grid::new("import_form").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                let label = ui.label("Constructeur");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.manufacturer).desired_width(220.0).hint_text("Robe"))
                        .labelled_by(label.id);
                    let known = library.manufacturers();
                    egui::ComboBox::from_id_salt("import_known_manufacturer")
                        .selected_text("Connus")
                        .width(90.0)
                        .show_ui(ui, |ui| {
                            for name in known {
                                if ui.selectable_label(self.manufacturer == name, &name).clicked() {
                                    self.manufacturer = name;
                                }
                            }
                        })
                        .response
                        .on_hover_text("Constructeurs déjà dans la bibliothèque");
                });
                ui.end_row();
                let label = ui.label("Modèle");
                let edit = ui
                    .add(egui::TextEdit::singleline(&mut self.model).desired_width(220.0))
                    .labelled_by(label.id);
                if edit.lost_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter))
                    && allowed
                    && let Some(key) = self.confirm(user_dir)
                {
                    outcome = ImportOutcome::Imported(key);
                }
                ui.end_row();
            });
            ui.label(RichText::new(format!("Rangée sous {key}")).monospace().size(11.5).color(theme::MUTED));
            if let Some(user) = existing {
                let which = if user { "votre fiche" } else { "la fiche livrée avec Folie" };
                ui.checkbox(&mut self.replace, format!("Remplacer {which} de même nom"));
            }
            if let Some(error) = &self.error {
                ui.colored_label(theme::DANGER, error);
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(allowed, egui::Button::new(RichText::new("Importer").strong())).clicked()
                    && let Some(key) = self.confirm(user_dir)
                {
                    outcome = ImportOutcome::Imported(key);
                }
                if ui.button("Annuler").clicked() {
                    outcome = ImportOutcome::Cancelled;
                }
            });
        });
        if response.should_close() && matches!(outcome, ImportOutcome::Open) {
            outcome = ImportOutcome::Cancelled;
        }
        outcome
    }
}

/// Nom d'une fiche dans les listes : « Martin Rush MH 6 Wash », « … (ma fiche) ».
pub fn type_label(entry: &Entry) -> String {
    match entry.origin {
        Origin::User => format!("{} (ma fiche)", entry.display_name()),
        _ => entry.display_name(),
    }
}

/// « 1 canal », « 12 canaux ».
pub fn channels(count: u16) -> String {
    if count > 1 { format!("{count} canaux") } else { format!("{count} canal") }
}

/// Nombres de canaux des modes : « 4, 8 ou 12 canaux ».
pub fn channel_counts(entry: &Entry) -> String {
    let mut counts: Vec<u16> = entry.modes.iter().map(|m| m.channels).collect();
    counts.sort_unstable();
    counts.dedup();
    let text: Vec<String> = counts.iter().map(u16::to_string).collect();
    let text = match text.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} ou {last}", rest.join(", ")),
    };
    let plural = if counts.last().is_some_and(|&n| n > 1) { "canaux" } else { "canal" };
    format!("{text} {plural}")
}

/// Choix d'une fiche dans la bibliothèque : liste déroulante avec un champ de recherche
/// (constructeur, modèle, nombre de canaux). Seules les lignes visibles sont dessinées,
/// la bibliothèque compte des centaines de fiches. Renvoie la réponse de la liste et
/// `true` si le choix a changé.
pub fn type_picker(
    ui: &mut egui::Ui,
    id_salt: &str,
    library: &Library,
    selected: &mut String,
    width: f32,
) -> (egui::Response, bool) {
    let current = library.entry(selected).map(|e| type_label(e)).unwrap_or_else(|| "Choisir…".into());
    let query_id = ui.make_persistent_id((id_salt, "recherche"));
    let mut changed = false;
    let combo = egui::ComboBox::from_id_salt(id_salt)
        .width(width)
        .selected_text(current)
        .height(440.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ui.set_min_width(width.max(320.0));
            let mut query: String = ui.data(|d| d.get_temp(query_id)).unwrap_or_default();
            let edit = ui
                .horizontal(|ui| {
                    let label = ui.label("Chercher");
                    ui.add(
                        egui::TextEdit::singleline(&mut query)
                            .id_salt((id_salt, "champ"))
                            .desired_width(f32::INFINITY)
                            .hint_text("constructeur, modèle, nombre de canaux"),
                    )
                    .labelled_by(label.id)
                })
                .inner;
            if ui.memory(|m| m.focused().is_none()) {
                edit.request_focus();
            }
            let results = library.search(&query);
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if enter && let Some(&first) = results.first() {
                *selected = library.entries()[first].key.clone();
                changed = true;
                ui.close();
            }
            let count = match results.len() {
                0 => "Aucune fiche".to_string(),
                1 => "1 fiche".to_string(),
                n => format!("{n} fiches"),
            };
            ui.label(RichText::new(count).size(11.5).color(theme::MUTED));
            ui.separator();
            let row_height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical().max_height(340.0).auto_shrink([false, true]).show_rows(
                ui,
                row_height,
                results.len(),
                |ui, rows| {
                    for &i in &results[rows] {
                        let entry = &library.entries()[i];
                        ui.horizontal(|ui| {
                            let counts = channel_counts(entry);
                            let response = ui
                                .selectable_label(*selected == entry.key, type_label(entry))
                                .on_hover_text(modes_text(entry));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(counts).size(11.0).color(theme::MUTED));
                            });
                            if response.clicked() {
                                *selected = entry.key.clone();
                                changed = true;
                                ui.close();
                            }
                        });
                    }
                },
            );
            // Choix fait : la prochaine ouverture repart de la liste entière.
            if changed {
                query.clear();
            }
            ui.data_mut(|d| d.insert_temp(query_id, query));
        });
    (combo.response, changed)
}

fn modes_text(entry: &Entry) -> String {
    let modes: Vec<String> = entry.modes.iter().map(|m| format!("{} : {} canaux", m.name, m.channels)).collect();
    let origin = match entry.origin {
        Origin::Qlc => "Q Light Controller Plus (convertie)",
        Origin::Ofl => "Open Fixture Library",
        Origin::Folie => "Fiche de Folie",
        Origin::User => "Votre bibliothèque",
    };
    format!("{}\n{}\n{origin}", entry.display_name(), modes.join("\n"))
}

/// Choix du fichier à importer.
pub fn pick_file() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Fiche de projecteur (OFL, GDTF, QLC+)", &["json", "gdtf", "qxf"])
        .add_filter("Open Fixture Library", &["json"])
        .add_filter("GDTF", &["gdtf"])
        .add_filter("QLC+", &["qxf"])
        .pick_file()
}
