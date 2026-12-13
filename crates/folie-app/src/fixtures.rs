use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, Color32, Rect, RichText, Sense, pos2, vec2};
use folie_control::{CommandError, Console, Outcome, ProgTime, SelectMode};
use folie_engine::Snapshot;
use folie_fixture::archive;
use folie_fixture::{
    Attribute, Capability, CapabilityKind, FeatureGroup, FixtureId, Library, Orientation, ParamKey, Parameter,
    Patch, PatchedFixture, Target,
};

use crate::app::DisplayMode;
use crate::gobo_ui;
use crate::library_ui::{self, ImportDialog, ImportOutcome};
use crate::ofl_online::{self, OflSite, OnlineSearch, SearchOutcome};
use crate::theme::{self, Source};

const NAME_WIDTH: f32 = 140.0;
/// Type proposé à l'ouverture du Patch.
const DEFAULT_TYPE: &str = "generique/gradateur-8-bits";
const MENU_WIDTH: f32 = 210.0;

pub(crate) struct AddForm {
    /// Clé de la fiche choisie ; vide ou inconnue : la première de la bibliothèque.
    pub(crate) fixture_type: String,
    mode: usize,
    pub(crate) quantity: u32,
    pub(crate) first_id: u32,
    pub(crate) auto_address: bool,
    /// Univers en base 0.
    pub(crate) universe: usize,
    pub(crate) address: u16,
}

pub struct FixturesView {
    last_clicked: Option<Target>,
    pub(crate) form: AddForm,
    /// Formulaire d'ajout déplié.
    form_open: bool,
    /// Dernier résultat d'une opération de patch : (succès, message).
    message: Option<(bool, String)>,
    /// Couleur visée dans le sélecteur (teinte, saturation, luminosité).
    picker: [f32; 3],
    /// Cadres du Programmer repliés (Position, Couleur…), pour la session.
    collapsed: BTreeSet<FeatureGroup>,
    /// Fiche en cours d'import.
    pub(crate) import: Option<ImportDialog>,
    /// Fiche tout juste importée : la bibliothèque est à recharger.
    imported: Option<String>,
    /// Recherche dans Open Fixture Library en cours.
    pub(crate) online: Option<OnlineSearch>,
    /// Le site OFL (un faux site dans les tests).
    pub(crate) ofl_source: Arc<dyn ofl_online::Source>,
    /// Ouvrir l'éditeur de fiches : sur une fiche (sa clé), ou sur une fiche nouvelle.
    edit_request: Option<Option<String>>,
    /// Téléchargement d'Open Fixture Library en cours.
    pub(crate) library_update: Option<Receiver<Result<archive::Report, String>>>,
    /// La bibliothèque a changé sur le disque : à relire.
    reload_library: bool,
    /// Frise des temps du Programmer.
    timing: crate::timing_ui::TimingView,
}

impl FixturesView {
    pub fn new() -> Self {
        Self {
            last_clicked: None,
            form: AddForm {
                fixture_type: String::new(),
                mode: 0,
                quantity: 1,
                first_id: 1,
                auto_address: true,
                universe: 0,
                address: 1,
            },
            form_open: true,
            message: None,
            picker: [0.0, 0.0, 1.0],
            collapsed: BTreeSet::new(),
            import: None,
            imported: None,
            online: None,
            ofl_source: Arc::new(OflSite::new()),
            edit_request: None,
            library_update: None,
            reload_library: false,
            timing: Default::default(),
        }
    }

    /// Préparation du patch : ajout, tableau des fixtures, changement d'adresse et
    /// suppression. Renvoie `true` si le patch a changé.
    pub fn patch_panel(
        &mut self,
        ui: &mut egui::Ui,
        library: &Library,
        user_dir: Option<&Path>,
        console: &mut Console,
    ) -> bool {
        let mut changed = false;
        if let Some(search) = self.online.as_mut() {
            match search.show(ui.ctx()) {
                SearchOutcome::Open => {}
                SearchOutcome::Cancelled => self.online = None,
                SearchOutcome::Chosen(json, manufacturer) => {
                    self.online = None;
                    match ImportDialog::from_json(json, None, library) {
                        Ok(dialog) => self.import = Some(dialog.with_manufacturer(&manufacturer)),
                        Err(e) => self.message = Some((false, e)),
                    }
                }
            }
        }
        if let (Some(dialog), Some(dir)) = (self.import.as_mut(), user_dir) {
            match dialog.show(ui.ctx(), library, dir) {
                ImportOutcome::Open => {}
                ImportOutcome::Cancelled => self.import = None,
                ImportOutcome::Imported(key) => {
                    self.import = None;
                    self.message = Some((true, format!("Fiche {key} rangée dans votre bibliothèque")));
                    self.imported = Some(key);
                }
            }
        }
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            if theme::collapsible_section(ui, "Ajouter des fixtures", self.form_open) {
                self.form_open = !self.form_open;
            }
            if self.form_open
                && let Some(ids) = self.add_form(ui, library, &mut console.show.patch)
            {
                console.select(ids.into_iter().map(Target::whole), SelectMode::Replace);
                changed = true;
            }
            if self.form_open {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let unavailable = "Bibliothèque personnelle indisponible";
                    let online = ui
                        .add_enabled(user_dir.is_some(), egui::Button::new("Rechercher en ligne…"))
                        .on_hover_text("Cherche un appareil dans Open Fixture Library et importe sa fiche")
                        .on_disabled_hover_text(unavailable);
                    if online.clicked() {
                        self.online = Some(OnlineSearch::new(self.ofl_source.clone()));
                    }
                    let import = ui
                        .add_enabled(user_dir.is_some(), egui::Button::new("Importer un fichier…"))
                        .on_hover_text("Ajoute une fiche Open Fixture Library (.json), GDTF (.gdtf) ou QLC+ (.qxf) à votre bibliothèque")
                        .on_disabled_hover_text(unavailable);
                    if import.clicked()
                        && let Some(path) = library_ui::pick_file()
                    {
                        self.begin_import(&path, library);
                    }
                });
                self.library_row(ui, library, user_dir);
                ui.horizontal(|ui| {
                    let current = library.entry(&self.form.fixture_type).map(|f| f.key.clone());
                    let edit = ui
                        .add_enabled(current.is_some(), egui::Button::new("Modifier la fiche…"))
                        .on_hover_text("Ouvre la fiche du type choisi dans l'éditeur de fiches");
                    if edit.clicked() {
                        self.edit_request = Some(current);
                    }
                    if ui.button("Nouvelle fiche…").on_hover_text("Crée une fiche dans l'éditeur de fiches").clicked() {
                        self.edit_request = Some(None);
                    }
                });
            }
        });
        ui.add_space(6.0);
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            universe_map(ui, console);
        });
        ui.add_space(6.0);

        // Fixtures entières sélectionnées, dans l'ordre de sélection.
        let mut selected: Vec<FixtureId> = Vec::new();
        for target in console.selection() {
            if !selected.contains(&target.fixture) {
                selected.push(target.fixture);
            }
        }
        let mut readdress = None;
        ui.horizontal(|ui| {
            theme::section(ui, "Patch");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let delete = if selected.is_empty() {
                    egui::Button::new("Supprimer")
                } else {
                    let text = RichText::new(format!("Supprimer ({})", selected.len())).color(Color32::from_rgb(255, 138, 132));
                    egui::Button::new(text).stroke(egui::Stroke::new(1.0, theme::DANGER))
                };
                let help = "Retire les fixtures sélectionnées du patch";
                if ui.add_enabled(!selected.is_empty(), delete).on_hover_text(help).clicked() {
                    for id in &selected {
                        console.show.patch.remove(*id);
                    }
                    self.message = None;
                    changed = true;
                }
                let help = "Nouvelle adresse de départ pour la sélection (aussi : clic droit sur une ligne)";
                let button = ui.add_enabled(!selected.is_empty(), egui::Button::new("Changer l'adresse…")).on_hover_text(help);
                if let Some(&first) = selected.first()
                    && let Some(fixture) = console.show.patch.get(first)
                {
                    let popup = egui::Popup::menu(&button);
                    readdress = address_menu(ui, popup, None, selected.clone(), fixture);
                }
                // Montage : seulement pour les appareils qui ont un pan ou un tilt.
                let moving: Vec<FixtureId> = selected
                    .iter()
                    .copied()
                    .filter(|id| {
                        console.show.patch.get(*id).is_some_and(|f| {
                            f.mode().parameters.iter().any(|p| matches!(p.attribute, Attribute::Pan | Attribute::Tilt))
                        })
                    })
                    .collect();
                let help = "Pan et tilt inversés ou échangés, pour un asservi accroché tête en bas ou sur le côté";
                let button = ui
                    .add_enabled(!moving.is_empty(), egui::Button::new("Montage…"))
                    .on_hover_text(help)
                    .on_disabled_hover_text("Sélectionnez des projecteurs asservis (avec pan ou tilt)");
                if let Some(&first) = moving.first() {
                    let mut orientation = console.show.patch.orientation(first);
                    let before = orientation;
                    egui::Popup::menu(&button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                        theme::menu_fields(ui);
                        let title = match moving.as_slice() {
                            [one] => format!("Montage de la fixture {one}"),
                            _ => format!("Montage de {} asservis", moving.len()),
                        };
                        ui.label(RichText::new(title).family(theme::medium()));
                        ui.checkbox(&mut orientation.invert_pan, "Pan inversé");
                        ui.checkbox(&mut orientation.invert_tilt, "Tilt inversé");
                        ui.checkbox(&mut orientation.swap_pan_tilt, "Pan et tilt échangés")
                            .on_hover_text("Le pan pilote le moteur de tilt et inversement (appareil monté sur le côté)");
                        ui.label(
                            RichText::new("Corrigé à la sortie : presets et cues restent valables.").weak().small(),
                        );
                    });
                    if orientation != before {
                        match console.set_orientation(&moving, orientation) {
                            Ok(()) => {
                                self.message = Some((true, format!("Montage changé pour {} asservi(s)", moving.len())));
                                changed = true;
                            }
                            Err(e) => self.message = Some((false, e.to_string())),
                        }
                    }
                }
            });
        });
        if let Some((ok, text)) = &self.message {
            ui.colored_label(if *ok { theme::GO } else { theme::DANGER }, text);
        }
        ui.add_space(2.0);
        readdress = readdress.or(self.patch_table(ui, console, &selected));
        if let Some(request) = readdress {
            changed |= self.readdress(ui, console, request);
        }
        changed
    }

    /// Applique un changement d'adresse validé dans un menu. Renvoie `true` s'il a eu lieu.
    fn readdress(&mut self, ui: &egui::Ui, console: &mut Console, (menu_id, ids, universe, address): Readdress) -> bool {
        match console.readdress(&ids, universe, address) {
            Ok(()) => {
                let at = format!("{}.{address:03}", universe + 1);
                let text = match ids.as_slice() {
                    [id] => format!("Fixture {id} déplacée en {at}"),
                    _ => format!("{} fixtures déplacées à la suite à partir de {at}", ids.len()),
                };
                self.message = Some((true, text));
                ui.data_mut(|d| d.remove::<AddressField>(menu_id));
                egui::Popup::close_all(ui.ctx());
                true
            }
            Err(e) => {
                ui.data_mut(|d| d.get_temp_mut_or_default::<AddressField>(menu_id).error = Some(format!("Impossible : {e}")));
                false
            }
        }
    }

    /// Fiche tout juste importée, une seule fois : l'appelant recharge la bibliothèque
    /// puis la sélectionne avec [`Self::select_type`].
    pub fn take_imported(&mut self) -> Option<String> {
        self.imported.take()
    }

    /// La bibliothèque est à relire (mise à jour d'OFL terminée), une seule fois.
    pub fn take_reload_library(&mut self) -> bool {
        std::mem::take(&mut self.reload_library)
    }

    /// Taille de la bibliothèque et mise à jour d'Open Fixture Library.
    fn library_row(&mut self, ui: &mut egui::Ui, library: &Library, user_dir: Option<&Path>) {
        if let Some(rx) = &self.library_update {
            match rx.try_recv() {
                Ok(result) => {
                    self.library_update = None;
                    self.message = Some(match result {
                        Ok(report) => {
                            self.reload_library = true;
                            let skipped = match report.failed.len() {
                                0 => String::new(),
                                1 => " (1 illisible pour Folie, écartée)".into(),
                                n => format!(" ({n} illisibles pour Folie, écartées)"),
                            };
                            let plural = if report.included > 1 { "s" } else { "" };
                            (true, format!("Open Fixture Library à jour : {} fiche{plural}{skipped}", report.included))
                        }
                        Err(e) => (false, format!("Mise à jour impossible : {e}")),
                    });
                }
                Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(100)),
                Err(TryRecvError::Disconnected) => {
                    self.library_update = None;
                    self.message = Some((false, "Mise à jour interrompue".into()));
                }
            }
        }
        ui.horizontal(|ui| {
            let busy = self.library_update.is_some();
            let help = "Télécharge la dernière version d'Open Fixture Library (quelques Mo) dans votre \
                        bibliothèque. Vos fiches importées ou modifiées restent prioritaires.";
            let button = ui
                .add_enabled(user_dir.is_some() && !busy, egui::Button::new("Mettre à jour la bibliothèque"))
                .on_hover_text(help)
                .on_disabled_hover_text(if busy { "Téléchargement en cours" } else { "Bibliothèque personnelle indisponible" });
            if button.clicked()
                && let Some(dir) = user_dir
            {
                let (tx, rx) = channel();
                let (source, dir, ctx) = (self.ofl_source.clone(), dir.to_path_buf(), ui.ctx().clone());
                let date = jiff::Zoned::now().date().to_string();
                std::thread::spawn(move || {
                    let _ = tx.send(ofl_online::update_library(source.as_ref(), &dir, &date));
                    ctx.request_repaint();
                });
                self.library_update = Some(rx);
            }
            if busy {
                ui.spinner();
                ui.label(RichText::new("Téléchargement d'Open Fixture Library…").size(11.5).color(theme::MUTED));
            } else {
let ofl = library.ofl();
                let text = match ofl {
                    Some(o) => format!("{} fiches · OFL du {}", library.len(), french_date(&o.date)),
                    None => format!("{} fiches", library.len()),
                };
                let mut detail = vec![format!("{} fiches en tout", library.len())];
                if let Some(o) = ofl {
                    let origin = if o.downloaded { "téléchargée" } else { "livrée avec Folie" };
                    detail.push(format!("{} d'Open Fixture Library ({origin}, {})", o.fixtures, o.source));
                }
                let qlc = library.count(folie_fixture::Origin::Qlc);
                if qlc > 0 {
                    detail.push(format!("{qlc} de QLC+, converties (appareils absents d'OFL)"));
                }
                ui.add(egui::Label::new(RichText::new(text).size(11.5).color(theme::MUTED)).truncate())
                    .on_hover_text(detail.join("\n"));
            }
        });
    }

    /// Demande d'ouverture de l'éditeur de fiches, une seule fois.
    pub fn take_edit_request(&mut self) -> Option<Option<String>> {
        self.edit_request.take()
    }

    pub fn select_type(&mut self, library: &Library, key: &str) {
        if library.entry(key).is_some() {
            self.form.fixture_type = key.to_string();
            self.form.mode = 0;
            self.form_open = true;
        }
    }

    /// Ouvre la boîte d'import pour ce fichier (le bouton passe par le sélecteur de fichier).
    pub fn begin_import(&mut self, path: &Path, library: &Library) {
        match ImportDialog::from_file(path, library) {
            Ok(dialog) => self.import = Some(dialog),
            Err(e) => self.message = Some((false, e)),
        }
    }

    /// Renvoie les numéros des fixtures ajoutées, le cas échéant.
    fn add_form(&mut self, ui: &mut egui::Ui, library: &Library, patch: &mut Patch) -> Option<Vec<FixtureId>> {
        let Some(first) = library.entries().first() else {
            ui.label("Bibliothèque vide.");
            return None;
        };
        let form = &mut self.form;
        if library.entry(&form.fixture_type).is_none() {
            // Par défaut, le plus simple des appareils : un gradateur.
            let dimmer = library.entry(DEFAULT_TYPE).unwrap_or(first);
            form.fixture_type = dimmer.key.clone();
            form.mode = 0;
        }
        let fixture_type = match library.entry(&form.fixture_type).map(|e| e.fixture()) {
            Some(Ok(t)) => t.clone(),
            Some(Err(e)) => {
                ui.colored_label(theme::DANGER, format!("Fiche illisible : {e}"));
                let width = (ui.available_width() - 80.0).clamp(200.0, 420.0);
                library_ui::type_picker(ui, "add_type", library, &mut form.fixture_type, width);
                return None;
            }
            None => return None,
        };
        form.mode = form.mode.min(fixture_type.modes.len() - 1);

        if !fixture_type.warnings.is_empty() {
            ui.small(format!("Modes non disponibles : {}", fixture_type.warnings.join(" ; ")))
                .on_hover_text("Fonctions du fichier pas encore gérées par Folie-DMX");
        }
        let combo_width = (ui.available_width() - 80.0).clamp(200.0, 420.0);
        egui::Grid::new("add_form").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            let label = ui.label(RichText::new("Type").color(theme::MUTED));
            let (response, changed) =
                library_ui::type_picker(ui, "add_type", library, &mut form.fixture_type, combo_width);
            response.labelled_by(label.id);
            if changed {
                form.mode = 0;
            }
            ui.end_row();

            let label = ui.label(RichText::new("Mode").color(theme::MUTED));
            let mode_label = |m: &folie_fixture::Mode| format!("{} ({})", m.name, library_ui::channels(m.footprint));
            egui::ComboBox::from_id_salt("add_mode")
                .width(combo_width)
                .selected_text(mode_label(&fixture_type.modes[form.mode]))
                .show_ui(ui, |ui| {
                    for (i, m) in fixture_type.modes.iter().enumerate() {
                        ui.selectable_value(&mut form.mode, i, mode_label(m));
                    }
                })
                .response
                .labelled_by(label.id);
            ui.end_row();
        });
        ui.add_space(4.0);

        let footprint = fixture_type.modes[form.mode].footprint;
        ui.horizontal(|ui| {
            let muted = |text: &str| RichText::new(text).color(theme::MUTED);
            let label = ui.label(muted("Quantité"));
            ui.add(egui::DragValue::new(&mut form.quantity).range(1..=128)).labelled_by(label.id);
            ui.add_space(6.0);
            let label = ui.label(muted("Fixture n°"));
            ui.add(egui::DragValue::new(&mut form.first_id).range(1..=99_999)).labelled_by(label.id);
            ui.add_space(6.0);
            let label = ui.label(muted("Univers"));
            let mut universe = form.universe + 1;
            ui.add(egui::DragValue::new(&mut universe).range(1..=folie_engine::MAX_UNIVERSES)).labelled_by(label.id);
            form.universe = universe - 1;
            ui.add_space(6.0);
            let address_label = ui.label(muted("Adresse"));
            ui.checkbox(&mut form.auto_address, "auto");
            if form.auto_address {
                let needed = footprint.saturating_mul(form.quantity as u16);
                match patch.next_free_address(form.universe, needed) {
                    Some(address) => {
                        form.address = address;
                        ui.monospace(format!("{universe}.{address:03}"));
                    }
                    None => {
                        ui.colored_label(theme::DANGER, "pas assez de place");
                    }
                }
            } else {
                ui.label(format!("{universe}."));
                ui.add(egui::DragValue::new(&mut form.address).range(1..=512)).labelled_by(address_label.id);
            }
        });
        // Conflit signalé avant de patcher : numéro déjà pris, adresses occupées.
        let mut candidate = patch.clone();
        let preview = self.add_fixtures(&fixture_type, &mut candidate);
        let mut patch_clicked = false;
        ui.horizontal(|ui| {
            let total = footprint as u32 * self.form.quantity;
            match &preview {
                Ok(_) => {
                    let text = format!("{} × {footprint} = {}", self.form.quantity, library_ui::channels(total.min(u16::MAX as u32) as u16));
                    ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
                }
                Err(e) => {
                    ui.label(RichText::new(format!("Conflit : {e}")).size(11.5).color(theme::DANGER));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let button = theme::primary_button("Patcher").min_size(egui::vec2(110.0, 28.0));
                let help = match &preview {
                    Ok(_) => "Ajouter ces fixtures au patch",
                    Err(_) => "Conflit : changez le numéro, l'adresse ou la quantité",
                };
                patch_clicked = ui.add_enabled(preview.is_ok(), button).on_hover_text(help).clicked();
            });
        });

        if !patch_clicked {
            return None;
        }
        let ids = preview.ok()?;
        *patch = candidate;
        let plural = if ids.len() > 1 { "s" } else { "" };
        self.message = Some((true, format!("{} fixture{plural} patchée{plural}", ids.len())));
        self.form.first_id = patch.next_free_id().0;
        Some(ids)
    }

    /// Ajoute toutes les fixtures du formulaire, ou aucune en cas d'erreur.
    fn add_fixtures(
        &self,
        fixture_type: &Arc<folie_fixture::FixtureType>,
        patch: &mut Patch,
    ) -> Result<Vec<FixtureId>, String> {
        let form = &self.form;
        let footprint = fixture_type.modes[form.mode].footprint as u32;
        let mut candidate = patch.clone();
        let mut ids = Vec::new();
        for i in 0..form.quantity {
            let id = FixtureId(form.first_id + i);
            let address = form.address as u32 + i * footprint;
            let fixture = PatchedFixture {
                id,
                name: format!("{} {}", fixture_type.name, id),
                fixture_type: fixture_type.clone(),
                mode: form.mode,
                universe: form.universe,
                address: address.min(u16::MAX as u32) as u16,
            };
            candidate.add(fixture).map_err(|e| format!("Fixture {id} : {e}"))?;
            ids.push(id);
        }
        *patch = candidate;
        Ok(ids)
    }

    /// Tableau du patch : une ligne par fixture. Clic, Maj-clic, ⌘-clic : sélection ;
    /// clic droit : changer l'adresse. Renvoie le changement d'adresse validé, le cas échéant.
    fn patch_table(&mut self, ui: &mut egui::Ui, console: &mut Console, selected: &[FixtureId]) -> Option<Readdress> {
        let mut clicked = None;
        let mut readdress = None;
        let mut rows: Vec<Target> = Vec::new();
        let patch = &console.show.patch;
        // Le nom passe avant le type, qui se coupe le premier.
        let free = ui.available_width() - PATCH_FIXED;
        let name = (free * 0.5).max(130.0);
        let columns = (name, (free - name).max(80.0));
        patch_header(ui, columns);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if patch.fixtures().is_empty() {
                ui.add_space(6.0);
                ui.label(RichText::new("Aucune fixture patchée.").color(theme::MUTED));
            }
            for f in patch.fixtures() {
                let mounting = (console.show.patch.orientation(f.id), console.parked(f.id).is_some());
                let response = patch_row(ui, f, mounting, selected.contains(&f.id), columns);
                // Clic droit sur une fixture sélectionnée : toute la sélection, sinon elle seule.
                let ids = if selected.contains(&f.id) { selected.to_vec() } else { vec![f.id] };
                let popup = egui::Popup::context_menu(&response);
                if let Some(request) = address_menu(ui, popup, Some(f.id), ids, f) {
                    readdress = Some(request);
                }
                if response.clicked() {
                    clicked = Some(Target::whole(f.id));
                }
                rows.push(Target::whole(f.id));
            }
        });
        if let Some(target) = clicked {
            click_select(console, &rows, &mut self.last_clicked, target, ui.input(|i| i.modifiers));
        }
        readdress
    }

    /// Le Programmer : réglage des attributs de la sélection.
    pub fn attribute_panel(
        &mut self,
        ui: &mut egui::Ui,
        console: &mut Console,
        snapshot: &Snapshot,
        display: DisplayMode,
    ) -> Option<Result<Outcome, CommandError>> {
        let mut action = None;
        let Some(&reference) = console.selection().first() else {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("Aucune sélection").size(18.0).family(theme::medium()));
                ui.add_space(4.0);
                ui.label(RichText::new("Cliquez des fixtures dans la fenêtre Fixtures, ou tapez une commande :").color(theme::MUTED));
                ui.monospace("Fixture 1 Thru 4 At 50");
            });
            return None;
        };
        let fixture = console.show.patch.get(reference.fixture).cloned()?;
        blind_banner(ui, console);

        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                let count = console.selection().len();
                let title = match (count, reference.head) {
                    (1, None) => fixture.name.clone(),
                    (1, Some(_)) => format!("{} · {reference}", fixture.name),
                    (n, _) => format!("{n} sélectionnées"),
                };
                ui.label(RichText::new(title).size(18.0).family(theme::medium()));
                ui.label(RichText::new(fixture.fixture_type.display_name()).color(theme::MUTED));
                ui.add_space(12.0);
                let dark = Color32::from_rgb(10, 40, 30);
                let full = theme::icon_button(theme::icon(crate::icons::FULL).color(dark), RichText::new("Full").family(theme::medium()).color(dark)).fill(theme::GO);
                if ui.add(full).on_hover_text("Dimmer à 100 %, shutter ouvert").clicked() {
                    console.full();
                }
                let help = "Retire la sélection du programmer : elle revient aux executors ou à ses valeurs par défaut (R)";
                if ui.add(theme::icon_button(theme::icon(crate::icons::REMOVE), RichText::new("Retirer"))).on_hover_text(help).clicked() {
                    console.release_selection();
                }
                let help = "Marque la sélection « relâchée » : Store l'enregistre, et la séquence cesse de la tenir à cette cue (Maj-R)";
                if ui.add(theme::icon_button(theme::icon(crate::icons::RELEASE), RichText::new("Release"))).on_hover_text(help).clicked() {
                    // Seule erreur possible : aucune sélection, et ce panneau n'apparaît qu'avec une sélection.
                    let _ = console.release_in_programmer();
                }
                // Park : tout parqué, la touche libère ; sinon elle parque, à la valeur qui sort.
                ui.add_space(12.0);
                let parked = console.selection().iter().all(|t| {
                    console.parked(t.fixture).is_some_and(|p| console.show.patch.parameters_of(*t).iter().all(|(_, q)| p.contains_key(&q.name)))
                });
                let (text, help) = if parked {
                    ("Unpark", "Libère la sélection : elle suit de nouveau le programmer et les executors")
                } else {
                    ("Park", "Fige la sélection à ce qu'elle sort, quoi que fassent le programmer, les executors et le Grand Master")
                };
                let button = theme::icon_button(theme::icon(crate::icons::PARK).color(theme::PARKED), RichText::new(text).color(theme::PARKED))
                    .stroke(egui::Stroke::new(1.0, theme::PARKED.gamma_multiply(0.6)));
                if ui.add(button).on_hover_text(help).clicked() {
                    action = Some(if parked { console.unpark(false) } else { console.park() });
                }
            });
            ui.horizontal(|ui| {
                if let Some(outcome) = prog_time_bar(ui, console) {
                    action = Some(Ok(outcome));
                }
            });
            selection_chips(ui, console.selection());
            effect_chips(ui, console);
        });
        ui.add_space(6.0);
        theme::legend(ui);
        ui.add_space(4.0);

        // Une ligne par fonction : les 10 « Dimmer N » d'un Sunstrip entier n'en font qu'une.
        let mut rows: Vec<(usize, Parameter)> = Vec::new();
        for (index, parameter) in console.show.patch.parameters_of(reference) {
            if !rows.iter().any(|(_, p)| p.base_name == parameter.base_name) {
                rows.push((index, parameter.clone()));
            }
        }
        let mut groups: Vec<FeatureGroup> = rows.iter().map(|(_, p)| p.attribute.group()).collect();
        groups.sort();
        groups.dedup();

        // Paramètres animés par un effet du programmer : quel effet, et sa plage.
        let mut animated: BTreeMap<ParamKey, EffectMark> = BTreeMap::new();
        for effect in console.programmer_effects() {
            let instance = folie_control::effects::instance(effect, 0, &console.show.patch, &console.show.presets);
            let mut played = instance.lines.into_iter();
            for (line, played) in effect.lines.iter().zip(played.by_ref()) {
                for (key, _) in played.params {
                    let mark =
                        EffectMark { name: effect.name.clone(), low: line.low, high: line.high, relative: line.relative, steps: None };
                    animated.insert(key, mark);
                }
            }
            // Ligne des pas : la plage parcourue par chaque paramètre d'un pas à l'autre.
            for line in played {
                for ((key, _), values) in line.params.into_iter().zip(line.steps) {
                    let percents: Vec<f32> = values.iter().flatten().map(|v| *v as f32 / u16::MAX as f32 * 100.0).collect();
                    let low = percents.iter().copied().fold(f32::MAX, f32::min);
                    let high = percents.iter().copied().fold(f32::MIN, f32::max);
                    let mark = EffectMark { name: effect.name.clone(), low, high, relative: false, steps: Some(values.len()) };
                    animated.insert(key, mark);
                }
            }
        }

        let bar_width = (ui.available_width() - NAME_WIDTH - MENU_WIDTH - 60.0).clamp(140.0, 420.0);
        let families = groups.clone();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            theme::card(ui, |ui| {
                ui.set_min_width(ui.available_width());
                if let Some(result) = self.timing.show(ui, console, &families) {
                    action = Some(result);
                }
            });
            for group in groups {
                theme::card(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let open = !self.collapsed.contains(&group);
                    if theme::collapsible_section_icon(ui, Some((theme::family_icon(group), theme::family_color(group))), group.label(), open) && !self.collapsed.remove(&group) {
                        self.collapsed.insert(group);
                    }
                    if !open {
                        return;
                    }
                    if group == FeatureGroup::Color && has_color(&rows) {
                        let current = current_color(console, snapshot, &fixture, reference);
                        if let Some(rgb) = crate::color_picker::color_picker(ui, &mut self.picker, current) {
                            console.apply_color(rgb);
                        }
                        ui.add_space(8.0);
                    }
                    egui::Grid::new(("attributes", group)).num_columns(3).spacing([12.0, 6.0]).show(ui, |ui| {
                        for (index, parameter) in rows.iter().filter(|(_, p)| p.attribute.group() == group) {
                            let row = Row { index: *index, parameter, fixture: &fixture, reference, snapshot, display, bar_width };
                            row.show(ui, console, &animated);
                            ui.end_row();
                        }
                    });
                });
                ui.add_space(6.0);
            }
        });
        action
    }
}

/// En blind, un bandeau bleu sur toute la largeur : ce qu'on règle ne sort pas.
pub(crate) fn blind_banner(ui: &mut egui::Ui, console: &Console) {
    if !console.blind() {
        return;
    }
    egui::Frame::new()
        .fill(theme::INFO.gamma_multiply(0.22))
        .stroke(egui::Stroke::new(1.0, theme::INFO))
        .corner_radius(theme::RADIUS)
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("BLIND").family(theme::medium()).extra_letter_spacing(0.6).color(Color32::WHITE));
                let text = "Programmer blind : rien de ce que vous réglez ne sort, Store l'enregistre. La scène garde le programmer live.";
                ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme::TEXT)).wrap());
            });
        });
    ui.add_space(6.0);
}

/// Effets du programmer en pastilles violettes ; un clic arrête l'effet.
fn effect_chips(ui: &mut egui::Ui, console: &mut Console) {
    if console.programmer_effects().is_empty() {
        return;
    }
    let mut stop = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Effets").size(11.5).color(theme::MUTED));
        for (index, effect) in console.programmer_effects().iter().enumerate() {
            let text = RichText::new(format!("{}  ×", effect.name)).size(12.0).color(theme::TEXT);
            let chip = egui::Button::new(text)
                .fill(theme::EFFECT.gamma_multiply(0.12))
                .stroke(egui::Stroke::new(1.0, theme::EFFECT));
            if ui.add(chip).on_hover_text(format!("Arrêter « {} »", effect.name)).clicked() {
                stop = Some(index);
            }
        }
    });
    if let Some(index) = stop {
        console.remove_effect(index);
    }
}

/// Numéros des cibles sélectionnées, en pastilles jaunes ; au-delà de 16, un compteur.
pub(crate) fn selection_chips(ui: &mut egui::Ui, selection: &[Target]) {
    const SHOWN: usize = 16;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for target in selection.iter().take(SHOWN) {
            egui::Frame::new()
                .stroke(egui::Stroke::new(1.0, theme::SELECTION))
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(6, 1))
                .show(ui, |ui| ui.label(RichText::new(target.to_string()).monospace().size(12.0).color(theme::SELECTION)));
        }
        if selection.len() > SHOWN {
            ui.label(RichText::new(format!("+{}", selection.len() - SHOWN)).color(theme::MUTED));
        }
    });
}

/// La fixture sait-elle faire de la couleur (mélange ou roue) ?
fn has_color(rows: &[(usize, Parameter)]) -> bool {
    rows.iter().any(|(_, p)| matches!(p.attribute, folie_fixture::Attribute::ColorMix(_) | folie_fixture::Attribute::ColorMacro))
}

/// Couleur produite en ce moment par la cible de référence, d'après la sortie DMX.
fn current_color(console: &Console, snapshot: &Snapshot, fixture: &PatchedFixture, target: Target) -> Option<[u8; 3]> {
    let values = console
        .show
        .patch
        .parameters_of(target)
        .into_iter()
        .filter_map(|(i, p)| shown_value(console, snapshot, fixture, i, p).map(|v| (p.name.clone(), v)))
        .collect();
    console.target_color(target, &values)
}

/// Valeur à montrer pour un paramètre : en blind, celle du programmer blind, qui ne
/// sort pas ; sinon ce qui sort vraiment.
pub(crate) fn shown_value(
    console: &Console,
    snapshot: &Snapshot,
    fixture: &PatchedFixture,
    index: usize,
    parameter: &Parameter,
) -> Option<u16> {
    let key = ParamKey { fixture: fixture.id, parameter: index };
    match console.programmer().get(&key) {
        Some(value) if console.blind() => Some(*value),
        _ => live_value(snapshot, fixture, parameter),
    }
}

/// Valeur qui sort pour un paramètre, telle que la règle la pense : avant le montage des
/// lyres (un pan inversé se lit comme il a été demandé), Grand Master et park compris.
/// Tout à 0 pendant le Blackout.
pub(crate) fn live_value(snapshot: &Snapshot, fixture: &PatchedFixture, parameter: &Parameter) -> Option<u16> {
    // Le paramètre du patch lui-même, ou une copie : on le retrouve alors par son nom.
    let parameters = &fixture.mode().parameters;
    let index = parameters
        .iter()
        .position(|p| std::ptr::eq(p, parameter))
        .or_else(|| parameters.iter().position(|p| p.name == parameter.name))?;
    if snapshot.blackout {
        return Some(0);
    }
    let key = ParamKey { fixture: fixture.id, parameter: index };
    Some(snapshot.values.get(&key).copied().unwrap_or(parameter.default))
}

/// Sélection au clic dans une liste de lignes : Maj-clic prend la plage depuis le
/// dernier clic (dans le sens du geste), ⌘-clic ajoute ou retire, sinon remplace.
pub(crate) fn click_select(
    console: &mut Console,
    rows: &[Target],
    last_clicked: &mut Option<Target>,
    target: Target,
    modifiers: egui::Modifiers,
) {
    let position = |t: Target| rows.iter().position(|r| *r == t);
    if modifiers.shift
        && let Some(a) = last_clicked.and_then(position)
        && let Some(b) = position(target)
    {
        // Dans le sens du clic : Maj-clic vers le haut sélectionne à l'envers.
        let range: Vec<Target> = if a <= b { rows[a..=b].to_vec() } else { rows[b..=a].iter().rev().copied().collect() };
        console.select(range, SelectMode::Add);
    } else if modifiers.command {
        console.select([target], SelectMode::Toggle);
    } else {
        console.select([target], SelectMode::Replace);
    }
    *last_clicked = Some(target);
}

/// D'où vient la valeur d'un paramètre : park, effet, programmer (ou relâché), executor, défaut.
pub(crate) fn source_of(console: &Console, snapshot: &Snapshot, key: ParamKey, animated: bool) -> Source {
    if snapshot.parked.contains_key(&key) {
        Source::Parked
    } else if animated {
        Source::Effect
    } else if console.programmer().contains_key(&key) || console.released().contains(&key) {
        Source::Programmer
    } else if snapshot.stage.contains_key(&key) {
        Source::Executor
    } else {
        Source::Default
    }
}

/// Valeur lisible : degrés pour un angle, sinon % ou DMX selon l'affichage choisi.
pub(crate) fn value_text(parameter: &Parameter, value: u16, display: DisplayMode) -> String {
    if let Some(cap) = parameter.capability_at(value)
        && let Some((start, end)) = cap.angle
    {
        let t = (value - cap.range.start()) as f32 / (cap.range.end() - cap.range.start()).max(1) as f32;
        return format!("{:.0}°", start + (end - start) * t);
    }
    match display {
        DisplayMode::Percent => format!("{:.1} %", value as f32 / u16::MAX as f32 * 100.0),
        DisplayMode::Dmx if parameter.resolution_bits() > 8 => format!("{}/{}", value >> 8, value & 0xFF),
        DisplayMode::Dmx => (value >> 8).to_string(),
    }
}

/// Changement d'adresse validé dans un menu : (menu, fixtures, univers, adresse).
type Readdress = (egui::Id, Vec<FixtureId>, usize, u16);

/// Saisie en cours dans un menu « Adresse ».
#[derive(Clone, Default)]
struct AddressField {
    text: Option<String>,
    error: Option<String>,
}

/// Menu de changement d'adresse (clic droit sur une ligne, ou touche « Changer l'adresse… ») :
/// nouvelle adresse de départ, les fixtures à la suite dans l'ordre donné.
/// `fixture` est la première : son adresse actuelle est proposée. `salt` : la ligne du
/// clic droit, ou `None` pour la touche.
fn address_menu(
    ui: &mut egui::Ui,
    popup: egui::Popup<'_>,
    salt: Option<FixtureId>,
    ids: Vec<FixtureId>,
    fixture: &PatchedFixture,
) -> Option<Readdress> {
    let id = egui::Id::unique(("patch-address", salt));
    let mut result = None;
    // Le menu reste ouvert pendant la saisie, et en cas de conflit pour corriger.
    let open = popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        theme::menu_fields(ui);
        let mut field = ui.data_mut(|d| d.get_temp::<AddressField>(id)).unwrap_or_default();
        let current = format!("{}.{:03}", fixture.universe + 1, fixture.address);
        let first_time = field.text.is_none();
        let text = field.text.get_or_insert(current);
        let title = match ids.as_slice() {
            [one] => format!("Fixture {one}"),
            _ => format!("{} fixtures sélectionnées, à la suite", ids.len()),
        };
        ui.label(RichText::new(title).family(theme::medium()));
        ui.horizontal(|ui| {
            let label = ui.label("Adresse");
            let edit = ui.add(egui::TextEdit::singleline(text).desired_width(70.0)).labelled_by(label.id);
            if first_time {
                edit.request_focus();
            }
            if edit.changed() {
                field.error = None;
            }
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Changer l'adresse").clicked() || enter {
                match parse_address(text) {
                    Ok((universe, address)) => result = Some((id, ids.clone(), universe, address)),
                    Err(e) => field.error = Some(e),
                }
            }
        });
        ui.label(RichText::new("101 ou 1.101 (univers.adresse)").size(11.0).color(theme::MUTED));
        if let Some(error) = &field.error {
            ui.colored_label(theme::DANGER, error);
        }
        ui.data_mut(|d| d.insert_temp(id, field));
    });
    if open.is_none() {
        ui.data_mut(|d| d.remove::<AddressField>(id));
    }
    result
}

/// « 101 » ou « 1.101 » : univers en base 0 et adresse de départ.
fn parse_address(text: &str) -> Result<(usize, u16), String> {
    let invalid = || format!("Adresse invalide : « {} » (exemple : 101 ou 1.101)", text.trim());
    let (universe, address) = match text.trim().split_once('.') {
        Some((universe, address)) => (universe.trim().parse::<usize>().map_err(|_| invalid())?, address),
        None => (1, text),
    };
    let address = address.trim().parse::<u16>().ok().filter(|a| (1..=512).contains(a)).ok_or_else(invalid)?;
    if !(1..=folie_engine::MAX_UNIVERSES).contains(&universe) {
        return Err(format!("Univers {universe} : de 1 à {}", folie_engine::MAX_UNIVERSES));
    }
    Ok((universe - 1, address))
}

/// Colonnes du tableau du patch ; le nom et le type se partagent ce qui reste.
const PATCH_NUMBER: f32 = 52.0;
const PATCH_MODE: f32 = 104.0;
const PATCH_UNIVERSE: f32 = 44.0;
const PATCH_ADDRESS: f32 = 84.0;
const PATCH_CHANNELS: f32 = 40.0;
const PATCH_FIXED: f32 = PATCH_NUMBER + PATCH_MODE + PATCH_UNIVERSE + PATCH_ADDRESS + PATCH_CHANNELS + 16.0;

/// `(name, type)` : largeurs du nom et du type.
fn patch_header(ui: &mut egui::Ui, (name, type_width): (f32, f32)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    let painter = ui.painter();
    let columns = [
        ("N°", PATCH_NUMBER),
        ("Nom", name),
        ("Type", type_width),
        ("Mode", PATCH_MODE),
        ("Univ.", PATCH_UNIVERSE),
        ("Adresse", PATCH_ADDRESS),
        ("Ch", PATCH_CHANNELS),
    ];
    let mut x = rect.left() + 6.0;
    for (title, width) in columns {
        painter.text(pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(11.0), theme::MUTED);
        x += width;
    }
    painter.hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, theme::LINE));
}

/// Une ligne du tableau du patch, dessinée d'un bloc et cliquable en entier.
fn patch_row(
    ui: &mut egui::Ui,
    f: &PatchedFixture,
    (orientation, parked): (Orientation, bool),
    selected: bool,
    (name, type_width): (f32, f32),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let last = f.address + f.mode().footprint.max(1) - 1;
    let label = format!("{} · {} · {}.{:03}–{last:03}{}", f.id, f.name, f.universe + 1, f.address, if parked { " · park" } else { "" });
    response.widget_info(|| egui::WidgetInfo::selected(egui::accesskit::Role::Row, true, selected, &label));
    let painter = ui.painter_at(rect);
    let fill = if selected {
        theme::SELECTION.gamma_multiply(0.10)
    } else if response.hovered() {
        theme::SURFACE_1
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect.shrink2(vec2(0.0, 1.0)), 4.0, fill);
    painter.hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1.0, theme::SURFACE_2));
    let y = rect.center().y;
    let mono = egui::FontId::monospace(12.0);
    let body = egui::FontId::proportional(13.0);
    let small = egui::FontId::proportional(12.0);
    let (stroke, color) = if selected { (theme::SELECTION, theme::SELECTION) } else { (theme::LINE, theme::TEXT) };

    let mut x = rect.left() + 6.0;
    let number = Rect::from_min_size(pos2(x, y - 9.0), vec2(PATCH_NUMBER - 14.0, 18.0));
    painter.rect(number, 5.0, theme::SURFACE_2, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    painter.text(number.center(), egui::Align2::CENTER_CENTER, f.id.to_string(), mono.clone(), color);
    x += PATCH_NUMBER;
    let mut cell = |text: String, width: f32, font: egui::FontId, color: Color32| {
        let clip = Rect::from_min_size(pos2(x, rect.top()), vec2(width - 8.0, rect.height()));
        painter.with_clip_rect(clip).text(pos2(x, y), egui::Align2::LEFT_CENTER, text, font, color);
        x += width;
    };
    // Le montage et le park se lisent à côté du nom : « Lyre 1 · pan inv. · P/T éch. · park ».
    let mounting: Vec<&str> = [
        (orientation.invert_pan, "pan inv."),
        (orientation.invert_tilt, "tilt inv."),
        (orientation.swap_pan_tilt, "P/T éch."),
        (parked, "park"),
    ]
    .into_iter()
    .filter_map(|(on, tag)| on.then_some(tag))
    .collect();
    let shown = if mounting.is_empty() { f.name.clone() } else { format!("{} · {}", f.name, mounting.join(" · ")) };
    cell(shown, name, body, if selected { theme::SELECTION } else { theme::TEXT });
    cell(f.fixture_type.display_name(), type_width, small.clone(), theme::MUTED);
    cell(f.mode().name.clone(), PATCH_MODE, small, theme::MUTED);
    cell((f.universe + 1).to_string(), PATCH_UNIVERSE, mono.clone(), theme::TEXT);
    cell(format!("{:03}–{last:03}", f.address), PATCH_ADDRESS, mono.clone(), theme::TEXT);
    cell(f.mode().footprint.to_string(), PATCH_CHANNELS, mono, theme::MUTED);
    response.on_hover_text("Clic : sélectionner · clic droit : changer l'adresse")
}

/// Carte de chaque univers utilisé : chaque fixture occupe sa plage d'adresses, la
/// sélection en jaune. Clic : sélectionne la fixture (Cmd-clic : ajoute ou retire).
fn universe_map(ui: &mut egui::Ui, console: &mut Console) {
    let mut clicked = None;
    for universe in crate::app::used_universes(&console.show.patch) {
        if let Some(id) = one_universe_map(ui, console, universe) {
            clicked = Some(id);
        }
    }
    if let Some(id) = clicked {
        let mode = if ui.input(|i| i.modifiers.command) { SelectMode::Toggle } else { SelectMode::Replace };
        console.select([Target::whole(id)], mode);
    }
}

fn one_universe_map(ui: &mut egui::Ui, console: &Console, universe: usize) -> Option<FixtureId> {
    let patch = &console.show.patch;
    let fixtures: Vec<&PatchedFixture> = patch.fixtures().iter().filter(|f| f.universe == universe).collect();
    let used: u32 = fixtures.iter().map(|f| f.mode().footprint as u32).sum();
    let number = universe + 1;
    ui.horizontal(|ui| {
        theme::section(ui, &format!("Univers {number}"));
        let count = fixtures.len();
        let text = format!("{used} / 512 canaux · {count} fixture{}", if count > 1 { "s" } else { "" });
        ui.label(RichText::new(text).size(11.5).color(theme::MUTED));
    });
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
    let x = |channel: u32| rect.left() + rect.width() * channel as f32 / 512.0;
    let mut clicked = None;
    for f in fixtures {
        let start = f.address as u32 - 1;
        let end = start + f.mode().footprint as u32;
        let segment = egui::Rect::from_x_y_ranges(x(start)..=(x(end) - 1.0).max(x(start) + 1.0), rect.y_range());
        let response = ui.interact(segment, ui.scope_id().with(("universe", f.id)), Sense::click());
        let selected = console.selection().iter().any(|t| t.fixture == f.id);
        let color = if selected {
            theme::SELECTION
        } else if response.hovered() {
            theme::MUTED
        } else {
            theme::DEFAULT
        };
        ui.painter().rect_filled(segment, 2.0, color);
        let last = f.address + f.mode().footprint - 1;
        let text = format!("{} · {} : {number}.{:03}–{last:03}", f.id, f.name, f.address);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
        if response.on_hover_text(&text).clicked() {
            clicked = Some(f.id);
        }
    }
    clicked
}

/// Effet du programmer qui anime un paramètre, pour l'afficher dans sa ligne.
struct EffectMark {
    name: String,
    low: f32,
    high: f32,
    relative: bool,
    /// Effet à pas : leur nombre.
    steps: Option<usize>,
}

impl EffectMark {
    /// « Cercle · ±10 % », « Cercle · -5 à +10 % », « Vague · 0–100 % ».
    fn summary(&self) -> String {
        if let Some(steps) = self.steps {
            return format!("{} · {steps} pas", self.name);
        }
        let range = match self.relative {
            true if self.low == -self.high => format!("±{} %", self.high.abs()),
            true => format!("{:+} à {:+} %", self.low, self.high),
            false => format!("{}–{} %", self.low, self.high),
        };
        format!("{} · {range}", self.name)
    }
}

/// Une ligne de réglage d'attribut, pour la cible de référence de la sélection.
struct Row<'a> {
    index: usize,
    parameter: &'a Parameter,
    fixture: &'a PatchedFixture,
    reference: Target,
    snapshot: &'a Snapshot,
    display: DisplayMode,
    bar_width: f32,
}

impl Row<'_> {
    fn show(&self, ui: &mut egui::Ui, console: &mut Console, animated: &BTreeMap<ParamKey, EffectMark>) {
        let parameter = self.parameter;
        let key = ParamKey { fixture: self.reference.fixture, parameter: self.index };
        let effect = animated.get(&key);
        let source = source_of(console, self.snapshot, key, effect.is_some());
        // Ce qui sort vraiment (effets compris) ; à défaut, la valeur du programmer.
        let value = shown_value(console, self.snapshot, self.fixture, self.index, parameter)
            .or_else(|| console.programmer().get(&key).copied())
            .unwrap_or(parameter.default);

        // Fixture entière : nom de la fonction ; sous-fixture : nom complet ("Dimmer 3").
        let label = if self.reference.head.is_some() { &parameter.name } else { &parameter.base_name };
        let name_color = if source == Source::Default { theme::TEXT } else { source.color() };
        let name_label = fixed_width(ui, NAME_WIDTH, |ui| {
            ui.add(egui::Label::new(RichText::new(label).color(name_color)).sense(Sense::click()))
        });

        let mut level = value as f32 / u16::MAX as f32;
        let text = if console.released().contains(&key) { "relâché".to_string() } else { self.value_text(value) };
        let help = match effect {
            Some(e) if e.relative => {
                format!("Effet relatif : glisser déplace le centre autour duquel il tourne · {}-clic : relâcher", theme::ALT)
            }
            _ => format!("Glisser : régler (Maj : fin) · clic : placer · {}-clic : relâcher", theme::ALT),
        };
        // Plage de l'effet, en clair derrière la valeur ; relative, elle suit la valeur de base.
        let band = effect.map(|e| {
            let base = if e.relative {
                console.programmer().get(&key).copied().unwrap_or(parameter.default) as f32 / u16::MAX as f32
            } else {
                0.0
            };
            (base + e.low / 100.0, base + e.high / 100.0)
        });
        let bar = ui
            .horizontal(|ui| {
                let bar = theme::value_bar(ui, &mut level, source.color(), &text, self.bar_width, band)
                    .labelled_by(name_label.id)
                    .on_hover_text(help);
                if let Some(e) = effect {
                    ui.label(RichText::new(e.summary()).size(11.0).color(theme::EFFECT));
                }
                if let Some(times) = times_summary(console, parameter) {
                    let color = if console.prog_time().on { theme::EXECUTOR } else { theme::MUTED };
                    ui.label(RichText::new(times).size(11.0).color(color)).on_hover_text(
                        "Temps propres dans le programmer : enregistrés avec la cue, joués en direct si Prog Time est allumé",
                    );
                }
                bar
            })
            .inner;
        let alt = ui.input(|i| i.modifiers.alt);
        if alt && (bar.clicked() || name_label.clicked()) {
            console.release_like(parameter);
        } else if bar.changed() {
            console.set_like(parameter, (level * u16::MAX as f32).round() as u16);
        }
        self.capability_menu(ui, console, value, name_label.id);
    }

    fn value_text(&self, value: u16) -> String {
        value_text(self.parameter, value, self.display)
    }

    fn capability_menu(&self, ui: &mut egui::Ui, console: &mut Console, value: u16, label: egui::Id) {
        let parameter = self.parameter;
        if parameter.capabilities.len() < 2 {
            ui.label("");
            return;
        }
        let current = parameter.capability_at(value);
        let mut chosen = None;
        let fixture_type = &self.fixture.fixture_type;
        let image = |cap: &Capability| cap.resource.as_ref().and_then(|r| fixture_type.gobos.get(r));
        // Roue avec des images : les plages sans image gardent leur place, la liste reste alignée.
        let images = parameter.capabilities.iter().any(|c| image(c).is_some());
        ui.horizontal(|ui| {
            if let Some(rgb) = current.and_then(preset_color) {
                swatch(ui, rgb);
            }
            if let Some(image) = current.and_then(image) {
                gobo_ui::thumb(ui, image, 18.0);
            }
            egui::ComboBox::from_id_salt(("capability", self.index))
                .width(MENU_WIDTH)
                .selected_text(current.map_or("—", |c| c.label.as_str()))
                .height(400.0)
                .show_ui(ui, |ui| {
                    for cap in parameter.capabilities.iter().filter(|c| !c.hidden) {
                        ui.horizontal(|ui| {
                            if let Some(rgb) = preset_color(cap) {
                                swatch(ui, rgb);
                            }
                            match image(cap) {
                                Some(image) => {
                                    gobo_ui::thumb(ui, image, 18.0);
                                }
                                None if images => {
                                    ui.add_space(18.0);
                                }
                                None => {}
                            }
                            let selected = current.is_some_and(|c| c.range == cap.range);
                            if ui.selectable_label(selected, &cap.label).clicked() {
                                chosen = Some(cap.select_value());
                            }
                        });
                    }
                })
                .response
                .labelled_by(label);
        });
        if let Some(value) = chosen {
            console.set_like(parameter, value);
        }
    }
}

fn fixed_width(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> egui::Response) -> egui::Response {
    let size = vec2(width, ui.spacing().interact_size.y);
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.set_min_width(width);
        add(ui)
    })
    .inner
}

fn preset_color(cap: &Capability) -> Option<[u8; 3]> {
    match &cap.kind {
        CapabilityKind::ColorPreset { colors } => colors.first().copied(),
        _ => None,
    }
}

fn swatch(ui: &mut egui::Ui, [r, g, b]: [u8; 3]) {
    let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, Color32::from_rgb(r, g, b));
}

/// « 2026-11-26 » -> « 26/11/2026 ».
fn french_date(date: &str) -> String {
    match date.split('-').collect::<Vec<_>>()[..] {
        [y, m, d] => format!("{d}/{m}/{y}"),
        _ => date.to_string(),
    }
}

/// Touche Prog Time, ambre quand elle est allumée, et son fondu et son délai.
pub(crate) fn prog_time_bar(ui: &mut egui::Ui, console: &mut Console) -> Option<Outcome> {
    let current = console.prog_time();
    let mut wanted = current;
    let button = if current.on {
        let dark = Color32::from_rgb(40, 32, 6);
        theme::icon_button(theme::icon(crate::icons::PROG_TIME).color(dark), RichText::new("Prog Time").color(dark))
            .fill(theme::EXECUTOR)
            .stroke(egui::Stroke::new(1.0, theme::EXECUTOR))
    } else {
        theme::icon_button(theme::icon(crate::icons::PROG_TIME).color(theme::EXECUTOR), RichText::new("Prog Time").color(theme::EXECUTOR))
            .fill(theme::EXECUTOR.gamma_multiply(0.12))
            .stroke(egui::Stroke::new(1.0, theme::EXECUTOR.gamma_multiply(0.6)))
    };
    let help = if current.on {
        "Prog Time allumé : le programmer change en fondu (Clear compris). Cliquer pour revenir aux changements instantanés"
    } else {
        "Les changements du programmer partent en fondu, au temps propre de chaque paramètre (Fade, Delay) sinon à celui-ci (commande ProgTime)"
    };
    if ui.add(button).on_hover_text(help).clicked() {
        wanted.on = !current.on;
    }
    let seconds = |ui: &mut egui::Ui, label: &str, value: &mut f32, help: &str| {
        let label = ui.label(RichText::new(label).color(theme::MUTED));
        ui.add(egui::DragValue::new(value).range(0.0..=60.0).speed(0.05).max_decimals(2).suffix(" s"))
            .labelled_by(label.id)
            .on_hover_text(help);
    };
    seconds(ui, "fondu", &mut wanted.fade, "Fondu de Prog Time, pour les paramètres sans temps propre");
    seconds(ui, "délai", &mut wanted.delay, "Délai de Prog Time, pour les paramètres sans délai propre");
    (wanted != current).then(|| console.set_prog_time(ProgTime { on: wanted.on, ..wanted }))
}

/// Temps propres d'un paramètre sur la sélection : « fondu 2 s · délai 0–1 s ».
fn times_summary(console: &Console, reference: &Parameter) -> Option<String> {
    let (mut fades, mut delays) = (Vec::new(), Vec::new());
    for target in console.selection() {
        for parameter in folie_control::matching(&console.show.patch, *target, reference) {
            if let Some(timing) = console.programmer_times().get(&ParamKey { fixture: target.fixture, parameter }) {
                fades.extend(timing.fade);
                delays.extend(timing.delay);
            }
        }
    }
    let range = |values: &[f32]| {
        let (low, high) = values.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        let n = |v: f32| format!("{}", (v * 100.0).round() / 100.0).replace('.', ",");
        if (high - low).abs() < 0.005 { format!("{} s", n(low)) } else { format!("{}–{} s", n(low), n(high)) }
    };
    let mut parts = Vec::new();
    if !fades.is_empty() {
        parts.push(format!("fondu {}", range(&fades)));
    }
    if !delays.is_empty() {
        parts.push(format!("délai {}", range(&delays)));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}
