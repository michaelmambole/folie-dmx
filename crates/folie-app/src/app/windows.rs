//! Fenêtres séparées (Patch, Groupes, Presets, Sortie DMX), à la manière d'une
//! station de travail audio : chacune est une vraie fenêtre du système.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Key, KeyboardShortcut, Modifiers, Pos2, Rect, Vec2, ViewportBuilder, ViewportCommand, ViewportId,
};

use super::FolieApp;
use crate::storage::ArtNetSettings;
use crate::screens;
use crate::workspace::{LAYOUT_SLOTS, Layout, Placement, WindowKind, Workspace, layout_key};
use crate::{effects_ui, faders, monitor, playback_ui, theme, tracking_ui};

/// Les déplacements de fenêtres sont enregistrés au plus à cette fréquence.
const SAVE_WORKSPACE_EVERY: Duration = Duration::from_secs(5);

pub(super) struct WindowsState {
    pub(super) workspace: Workspace,
    /// Placement demandé à l'ouverture : il sert à construire la fenêtre et ne
    /// suit pas ses déplacements (egui repositionnerait sinon la fenêtre en boucle).
    spawn: BTreeMap<WindowKind, Placement>,
    saved: Workspace,
    last_save: Instant,
    /// Aucun espace de travail enregistré : la disposition de départ reste à calculer.
    first_launch: bool,
    /// Fenêtres déjà créées : une fenêtre qui apparaît passe au premier plan.
    created: BTreeSet<WindowKind>,
    pub(super) layouts: BTreeMap<u8, Layout>,
    /// Dernière disposition rappelée ou enregistrée, proposée à la mise à jour.
    pub(super) current_layout: Option<u8>,
    /// Placement à appliquer à la fenêtre principale (rappel d'une disposition).
    pending_main: Option<Placement>,
    /// Boîte « Enregistrer la disposition » ouverte : (case, nom).
    pub(super) save_dialog: Option<(u8, String)>,
}

impl WindowsState {
    pub(super) fn new(workspace: Option<Workspace>, layouts: BTreeMap<u8, Layout>) -> Self {
        let first_launch = workspace.is_none();
        let workspace = workspace.unwrap_or_else(Workspace::first_launch);
        let mut state = Self {
            saved: workspace.clone(),
            workspace: Workspace::default(),
            spawn: BTreeMap::new(),
            last_save: Instant::now(),
            first_launch,
            created: BTreeSet::new(),
            layouts,
            current_layout: None,
            pending_main: None,
            save_dialog: None,
        };
        state.use_workspace(workspace, &screens::displays());
        state.pending_main = None; // la fenêtre principale est déjà placée au lancement
        state
    }

    /// Adopte un espace de travail, en ramenant les fenêtres dont l'écran est absent.
    fn use_workspace(&mut self, mut workspace: Workspace, displays: &[Rect]) {
        for (index, window) in workspace.windows.iter_mut().enumerate() {
            window.placement = screens::rescue(window.placement, displays, index + 1);
        }
        workspace.main = screens::rescue(workspace.main, displays, 0);
        workspace.remember_from(&self.workspace);
        self.spawn = workspace.windows.iter().map(|w| (w.kind, w.placement)).collect();
        self.pending_main = Some(workspace.main);
        self.workspace = workspace;
    }

    pub(super) fn recall(&mut self, slot: u8, displays: &[Rect]) -> Result<String, String> {
        let layout = self.layouts.get(&slot).cloned().ok_or_else(|| format!("aucune disposition en case {slot}"))?;
        self.use_workspace(layout.workspace, displays);
        self.first_launch = false;
        self.current_layout = Some(slot);
        Ok(format!("Disposition {slot} « {} » rappelée", layout.name))
    }

    pub(super) fn store(&mut self, slot: u8, name: String) -> String {
        let message = match self.layouts.get(&slot) {
            Some(old) => format!("Disposition {slot} « {name} » remplace « {} »", old.name),
            None => format!("Disposition {slot} « {name} » enregistrée"),
        };
        self.layouts.insert(slot, Layout { name, workspace: self.workspace.clone() });
        self.current_layout = Some(slot);
        message
    }

    /// Disposition de départ : le Programmer à gauche, les fenêtres en colonne à droite.
    fn first_layout(&mut self, ctx: &egui::Context, monitor: Vec2) {
        const MARGIN: f32 = 12.0;
        const TOP: f32 = 40.0; // sous la barre de menus
        const TITLE: f32 = 28.0;
        let column = WindowKind::Patch.default_size().x;
        let height = monitor.y - TOP - MARGIN;
        let main_width = (monitor.x - column - 3.0 * MARGIN).max(700.0);
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(MARGIN, TOP)));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(main_width, height - TITLE)));

        let x = MARGIN + main_width + MARGIN;
        let open: Vec<WindowKind> = self.workspace.windows.iter().map(|w| w.kind).collect();
        let share = (height - open.len() as f32 * (TITLE + MARGIN)) / open.len().max(1) as f32;
        let mut y = TOP;
        for kind in open {
            // Le patch et les fixtures prennent plus de place que les pools.
            let h = if matches!(kind, WindowKind::Patch | WindowKind::Fixtures) { share * 1.3 } else { share * 0.7 };
            self.spawn.insert(kind, Placement::at_size(egui::pos2(x, y), egui::vec2(column, h)));
            y += h + TITLE + MARGIN;
        }
        self.first_launch = false;
    }

    pub(super) fn toggle(&mut self, kind: WindowKind) {
        if self.workspace.is_open(kind) {
            self.workspace.close(kind);
        } else {
            self.open(kind);
        }
    }

    /// Ouvre la fenêtre à sa dernière place (ramenée si son écran a disparu).
    pub(super) fn open(&mut self, kind: WindowKind) {
        if !self.workspace.is_open(kind) {
            self.workspace.open(kind);
            let index = self.workspace.windows.len();
            if let Some(window) = self.workspace.window_mut(kind) {
                window.placement = screens::rescue(window.placement, &screens::displays(), index);
                self.spawn.insert(kind, window.placement);
            }
        }
    }
}

/// « Rassembler les fenêtres » : en cascade depuis le coin de la fenêtre principale,
/// sur son écran, et réduites si elles n'y tiennent pas. Pour retrouver une fenêtre
/// partie sur un écran débranché ou hors de vue.
fn gather(main: Rect, monitor: Vec2, sizes: &[Vec2]) -> Vec<(Pos2, Vec2)> {
    const STEP: f32 = 30.0;
    const TITLE: f32 = 28.0;
    sizes
        .iter()
        .enumerate()
        .map(|(index, size)| {
            let offset = 40.0 + STEP * index as f32;
            // Le coin de la fenêtre principale est sur son écran : on part de là, et la
            // fenêtre ne dépasse pas la taille de cet écran, cascade et barre de titre comprises.
            let room = monitor - egui::vec2(offset + 40.0, offset + 40.0 + TITLE);
            (main.min + egui::vec2(offset, offset), size.min(room).max(egui::vec2(280.0, 200.0)))
        })
        .collect()
}

#[cfg(test)]
#[test]
fn gathered_windows_fit_on_the_main_screen() {
    let monitor = egui::vec2(1920.0, 1080.0);
    let main = Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(1100.0, 760.0));
    let placed = gather(main, monitor, &[egui::vec2(640.0, 640.0), egui::vec2(1100.0, 1200.0)]);
    assert_eq!(placed[0], (egui::pos2(140.0, 90.0), egui::vec2(640.0, 640.0)), "en cascade, taille gardée");
    assert_eq!(placed[1].0, egui::pos2(170.0, 120.0));
    assert!(placed[1].1.y + 28.0 <= 1080.0, "trop haute : réduite à la taille de l'écran");
    // Fenêtre principale sur un écran du bas, plus petit : on part de son coin.
    let laptop = egui::vec2(1536.0, 864.0);
    let main = Rect::from_min_size(egui::pos2(200.0, 1080.0), egui::vec2(900.0, 700.0));
    let placed = gather(main, laptop, &[egui::vec2(1800.0, 1000.0)]);
    assert_eq!(placed[0].0, egui::pos2(240.0, 1120.0));
    assert!(placed[0].1.x <= 1536.0 && placed[0].1.y + 28.0 <= 864.0);
}

/// Place les fenêtres sans position connue : en colonne à droite de la fenêtre
/// principale si l'écran le permet, sinon en cascade par-dessus.
struct AutoPlacer {
    main: Rect,
    monitor: Vec2,
    next_y: f32,
    cascade: f32,
}

impl AutoPlacer {
    const GAP: f32 = 12.0;

    fn place(&mut self, size: Vec2) -> Pos2 {
        let x = self.main.max.x + Self::GAP;
        if x + size.x <= self.monitor.x && self.next_y + size.y <= self.monitor.y {
            let position = egui::pos2(x, self.next_y);
            self.next_y += size.y + Self::GAP + 28.0; // barre de titre
            return position;
        }
        self.cascade += 40.0;
        self.main.min + egui::vec2(self.cascade, self.cascade)
    }
}

pub(super) fn viewport_id(kind: WindowKind) -> ViewportId {
    ViewportId::from_hash_of(("folie-window", kind))
}

/// `title_bar` : hauteur de la barre de titre, à ajouter à la création d'une fenêtre sur macOS,
/// où la position demandée à la création est celle du contenu et non du cadre. egui replace
/// ensuite le cadre à la position enregistrée : sans ce décalage, la fenêtre sauterait.
fn builder(kind: WindowKind, placement: &Placement, title_bar: f32) -> ViewportBuilder {
    let mut builder = ViewportBuilder::default()
        .with_title(format!("{} — Folie-DMX", kind.title()))
        .with_inner_size(placement.size().unwrap_or_else(|| kind.default_size()))
        .with_min_inner_size([280.0, 200.0])
        .with_fullscreen(placement.fullscreen);
    if let Some(position) = placement.position() {
        builder = builder.with_position(position + egui::vec2(0.0, title_bar));
    }
    builder
}

/// Raccourci sur une touche de chiffre, reconnue aussi par sa place sur le clavier :
/// en AZERTY, la touche 4 donne « ' » et la 8 « ! », qu'egui lit comme une apostrophe
/// et un point d'exclamation, jamais comme un 4 ou un 8.
fn consume_digit(ctx: &egui::Context, modifiers: Modifiers, digit: Key) -> bool {
    ctx.input_mut(|i| {
        let before = i.events.len();
        i.events.retain(|event| {
            !matches!(event,
                egui::Event::Key { key, physical_key, modifiers: m, pressed: true, .. }
                if (*key == digit || *physical_key == Some(digit)) && m.matches_logically(modifiers))
        });
        i.events.len() != before
    })
}

/// Rappel d'une disposition : Option-Cmd-chiffre sur Mac. Ailleurs Ctrl-Maj-chiffre, car
/// Ctrl-Alt y vaut AltGr sur bien des claviers (AltGr-chiffre écrit ~, #, {…).
pub(crate) const LAYOUT_MODIFIERS: Modifiers =
    if cfg!(target_os = "macos") { Modifiers::COMMAND.plus(Modifiers::ALT) } else { Modifiers::COMMAND.plus(Modifiers::SHIFT) };

impl FolieApp {
    /// Raccourcis valables dans toutes les fenêtres : chaque fenêtre système
    /// reçoit ses propres touches, il faut donc les traiter partout.
    pub(super) fn global_shortcuts(&mut self, ctx: &egui::Context) {
        self.file_shortcuts(ctx);
        // Dispositions avant fenêtres : egui accepte une touche en trop, ⌘1 avalerait ⌥⌘1.
        for slot in LAYOUT_SLOTS {
            if consume_digit(ctx, LAYOUT_MODIFIERS, layout_key(slot)) {
                self.recall_layout(slot);
            }
        }
        for kind in WindowKind::ALL {
            // Bascule, comme dans le menu Fenêtres : ouvre si fermée, ferme si ouverte.
            if let Some(key) = kind.key()
                && consume_digit(ctx, Modifiers::COMMAND, key)
            {
                self.windows.toggle(kind);
            }
        }
        if self.store_armed && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.store_armed = false;
        }
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::B)) {
            self.toggle_blackout();
        }
        // Maj-R : Release (la sélection est marquée relâchée, pour Store) ; R : Retirer (le
        // programmer lâche la sélection). Maj-R d'abord : R accepterait aussi la touche Maj.
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::R)) {
            let result = self.console.release_in_programmer();
            self.command_line.report(result);
        } else if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::R)) {
            let count = self.console.selection().len();
            self.console.release_selection();
            let message = format!("{count} cible(s) retirée(s) du programmer");
            self.command_line.feedback = Some((true, message));
        }
        // Espace : le GO principal, sur l'executor sélectionné.
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
            let result = self.console.press(self.console.selected_executor());
            self.command_line.report(result);
        }
        // P : Pause (ou reprise) de l'executor sélectionné.
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::P)) {
            let result = self.console.pause(Some(self.console.selected_executor()));
            self.command_line.report(result);
        }
        // H : Highlight ; flèches : Next et Previous dans la sélection.
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::H)) {
            let outcome = self.console.set_highlight(!self.console.highlight());
            self.command_line.report(Ok(outcome));
        }
        for (key, forward) in [(Key::ArrowRight, true), (Key::ArrowLeft, false)] {
            if !ctx.egui_wants_keyboard_input()
                && !self.console.selection().is_empty()
                && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key))
            {
                let outcome = self.console.step_selection(forward);
                self.command_line.report(Ok(outcome));
            }
        }
        // Cmd-Z : Oops, hors des champs de texte (qui gardent leur propre annulation).
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
            let result = self.console.oops();
            if self.command_line.report(result) {
                self.mark_dirty();
            }
        }
        // F1 : l'aide des commandes.
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F1)) {
            self.help.open = !self.help.open;
        }
        // S : la touche Store, comme sur grandMA2 onPC.
        if !ctx.egui_wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::S)) {
            self.store_armed = !self.store_armed;
        }
    }

    fn recall_layout(&mut self, slot: u8) {
        let feedback = self.windows.recall(slot, &screens::displays());
        self.command_line.feedback = Some((feedback.is_ok(), feedback.unwrap_or_else(|e| e)));
    }

    fn store_layout(&mut self, slot: u8, name: String) {
        let message = self.windows.store(slot, name);
        self.file.storage.set_layouts(&self.windows.layouts);
        self.command_line.feedback = Some((true, message));
    }

    fn gather_windows(&mut self, ctx: &egui::Context) {
        let (main, monitor) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().monitor_size));
        let (Some(main), Some(monitor)) = (main, monitor) else { return };
        let windows = &self.windows.workspace.windows;
        let sizes: Vec<Vec2> =
            windows.iter().map(|w| w.placement.size().unwrap_or_else(|| w.kind.default_size())).collect();
        for (window, (position, size)) in windows.iter().zip(gather(main, monitor, &sizes)) {
            let id = viewport_id(window.kind);
            ctx.send_viewport_cmd_to(id, ViewportCommand::Fullscreen(false));
            ctx.send_viewport_cmd_to(id, ViewportCommand::OuterPosition(position));
            ctx.send_viewport_cmd_to(id, ViewportCommand::InnerSize(size));
            ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
        }
        let count = windows.len();
        self.command_line.feedback = Some((true, format!("{count} fenêtre(s) rassemblée(s) sur cet écran")));
    }

    pub(super) fn windows_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Fenêtres", |ui| {
            for kind in WindowKind::ALL {
                let shortcut = kind.key().map(|key| ui.ctx().format_shortcut(&KeyboardShortcut::new(Modifiers::COMMAND, key)));
                let open = self.windows.workspace.is_open(kind);
                let button = egui::Button::selectable(open, kind.title()).shortcut_text(shortcut.unwrap_or_default());
                if ui.add(button).clicked() {
                    self.windows.toggle(kind);
                }
            }

            if ui
                .button("Rassembler les fenêtres")
                .on_hover_text("Ramène toutes les fenêtres sur l'écran de la fenêtre principale")
                .clicked()
            {
                self.gather_windows(ui.ctx());
            }

            ui.separator();
            ui.label(egui::RichText::new("Dispositions").weak());
            let layouts: Vec<(u8, String)> =
                self.windows.layouts.iter().map(|(slot, l)| (*slot, l.name.clone())).collect();
            for (slot, name) in &layouts {
                let shortcut = KeyboardShortcut::new(LAYOUT_MODIFIERS, layout_key(*slot));
                let current = self.windows.current_layout == Some(*slot);
                let button = egui::Button::selectable(current, format!("{slot}. {name}"))
                    .shortcut_text(ui.ctx().format_shortcut(&shortcut));
                if ui.add(button).clicked() {
                    self.recall_layout(*slot);
                }
            }
            if let Some(slot) = self.windows.current_layout
                && let Some(name) = self.windows.layouts.get(&slot).map(|l| l.name.clone())
                && ui.button(format!("Mettre à jour « {name} »")).clicked()
            {
                self.store_layout(slot, name);
            }
            if ui.button("Enregistrer la disposition…").clicked() {
                let free = LAYOUT_SLOTS.clone().find(|s| !self.windows.layouts.contains_key(s)).unwrap_or(1);
                self.windows.save_dialog = Some((free, String::new()));
            }
            if !layouts.is_empty() {
                ui.menu_button("Supprimer une disposition", |ui| {
                    for (slot, name) in &layouts {
                        if ui.button(format!("{slot}. {name}")).clicked() {
                            self.windows.layouts.remove(slot);
                            if self.windows.current_layout == Some(*slot) {
                                self.windows.current_layout = None;
                            }
                            self.file.storage.set_layouts(&self.windows.layouts);
                        }
                    }
                });
            }
        });
    }

    /// Boîte « Enregistrer la disposition » : case de 1 à 9 et nom.
    pub(super) fn layout_dialog(&mut self, ctx: &egui::Context) {
        let Some((mut slot, mut name)) = self.windows.save_dialog.take() else { return };
        let mut done = None;
        let response = egui::Modal::new(egui::Id::unique("layout_dialog")).show(ctx, |ui| {
            ui.heading("Enregistrer la disposition");
            ui.label("Fenêtres ouvertes, positions et tailles.");
            ui.add_space(6.0);
            egui::Grid::new("layout_form").num_columns(2).show(ui, |ui| {
                let label = ui.label("Case");
                ui.add(egui::DragValue::new(&mut slot).range(LAYOUT_SLOTS)).labelled_by(label.id);
                ui.end_row();
                let label = ui.label("Nom");
                let edit = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Programmation")).labelled_by(label.id);
                if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    done = Some(true);
                }
                ui.end_row();
            });
            if let Some(old) = self.windows.layouts.get(&slot) {
                ui.colored_label(egui::Color32::YELLOW, format!("Remplacera « {} »", old.name));
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(egui::RichText::new("Enregistrer").strong()).clicked() {
                    done = Some(true);
                }
                if ui.button("Annuler").clicked() {
                    done = Some(false);
                }
            });
        });
        if response.should_close() && done.is_none() {
            done = Some(false);
        }
        match done {
            Some(true) => {
                let name = if name.trim().is_empty() { format!("Disposition {slot}") } else { name.trim().to_string() };
                self.store_layout(slot, name);
            }
            Some(false) => {}
            None => self.windows.save_dialog = Some((slot, name)),
        }
    }

    /// Affiche toutes les fenêtres ouvertes et enregistre l'espace de travail s'il a changé.
    pub(super) fn show_windows(&mut self, ctx: &egui::Context) {
        if let Some(main) = self.windows.pending_main.take() {
            if let Some(position) = main.position() {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(position));
            }
            if let Some(size) = main.size() {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            }
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(main.fullscreen));
            self.windows.workspace.main = main;
        } else if let Some(main) = Placement::capture(ctx) {
            self.windows.workspace.main = main;
        }
        let main = ctx.input(|i| i.viewport().outer_rect);
        let monitor = ctx.input(|i| i.viewport().monitor_size);
        let mut placer = main.zip(monitor).map(|(main, monitor)| AutoPlacer {
            main,
            monitor,
            next_y: main.min.y,
            cascade: 0.0,
        });
        if self.windows.first_launch && !ctx.embed_viewports() {
            match monitor {
                Some(monitor) => self.windows.first_layout(ctx, monitor),
                None => return, // taille d'écran encore inconnue : on attend l'image suivante
            }
        }
        // Hauteur de la barre de titre, relevée sur la fenêtre principale (hors plein écran).
        let title_bar = ctx.input(|i| {
            let info = i.viewport();
            match (info.outer_rect, info.inner_rect, info.fullscreen) {
                (Some(outer), Some(inner), Some(false) | None) => (inner.min.y - outer.min.y).clamp(0.0, 60.0),
                _ => 0.0,
            }
        });
        let kinds: Vec<WindowKind> = self.windows.workspace.windows.iter().map(|w| w.kind).collect();
        self.windows.created.retain(|k| kinds.contains(k));
        for kind in kinds {
            let mut spawn = self.windows.spawn.get(&kind).copied().unwrap_or_default();
            if spawn.position.is_none() && !ctx.embed_viewports() {
                // On attend de connaître la fenêtre principale pour placer la nouvelle à côté.
                let Some(placer) = placer.as_mut() else { continue };
                let size = spawn.size().unwrap_or_else(|| kind.default_size());
                spawn = Placement { position: Some(placer.place(size).into()), size: Some(size.into()), ..spawn };
                self.windows.spawn.insert(kind, spawn);
            }
            let id = viewport_id(kind);
            if ctx.embed_viewports() {
                // Pas de fenêtres système (tests, plateformes sans multi-fenêtres) :
                // fenêtres internes, placées comme demandé.
                let size = spawn.size().unwrap_or_else(|| kind.default_size());
                let mut window = egui::Window::new(kind.title()).id(egui::Id::unique(id)).default_size(size);
                if let Some(position) = spawn.position() {
                    window = window.default_pos(position);
                }
                window.show(ctx, |ui| self.window_contents(ui, kind));
            } else {
                let creating = self.windows.created.insert(kind);
                if creating {
                    ctx.send_viewport_cmd_to(id, ViewportCommand::SetTheme(egui::SystemTheme::Dark));
                    ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
                }
                let title_bar = if creating && cfg!(target_os = "macos") { title_bar } else { 0.0 };
                ctx.show_viewport_immediate(id, builder(kind, &spawn, title_bar), |ui, _| {
                    let ctx = ui.ctx().clone();
                    self.global_shortcuts(&ctx);
                    if ctx.input(|i| i.viewport().close_requested()) {
                        self.windows.workspace.close(kind);
                        return;
                    }
                    if let Some(placement) = Placement::capture(&ctx)
                        && let Some(window) = self.windows.workspace.window_mut(kind)
                    {
                        window.placement = placement;
                    }
                    egui::CentralPanel::default().show(ui, |ui| self.window_contents(ui, kind));
                    self.gesture_checkpoint(&ctx);
                });
            }
        }
        self.save_workspace_if_changed(false);
    }

    pub(super) fn save_workspace_if_changed(&mut self, now: bool) {
        let state = &mut self.windows;
        if state.workspace != state.saved && (now || state.last_save.elapsed() >= SAVE_WORKSPACE_EVERY) {
            self.file.storage.set_workspace(&state.workspace);
            state.saved = state.workspace.clone();
            state.last_save = Instant::now();
        }
    }

    fn window_contents(&mut self, ui: &mut egui::Ui, kind: WindowKind) {
        match kind {
            WindowKind::Patch => {
                let user_dir = self.user_library_dir();
                if self.fixtures_view.patch_panel(ui, &self.library, user_dir.as_deref(), &mut self.console) {
                    self.patch_changed();
                    self.mark_dirty();
                }
                if self.fixtures_view.take_reload_library() {
                    self.reload_library();
                }
                if let Some(key) = self.fixtures_view.take_imported() {
                    self.reload_library();
                    self.fixtures_view.select_type(&self.library, &key);
                }
                if let Some(request) = self.fixtures_view.take_edit_request() {
                    match request {
                        Some(key) => {
                            if let Err(e) = self.fixture_editor.open(&self.library, &key) {
                                self.command_line.feedback = Some((false, e));
                            }
                        }
                        None => self.fixture_editor.new_fixture(),
                    }
                    self.windows.open(WindowKind::FixtureEditor);
                }
            }
            WindowKind::FixtureEditor => {
                let user_dir = self.user_library_dir();
                if let Some(key) = self.fixture_editor.show(ui, &self.library, user_dir.as_deref()) {
                    self.reload_library();
                    self.fixtures_view.select_type(&self.library, &key);
                }
            }
            WindowKind::Fixtures => self.fixture_sheet.show(ui, &mut self.console, &self.snapshot, self.display),
            WindowKind::Groups => {
                let result = egui::ScrollArea::vertical()
                    .show(ui, |ui| self.pools.groups(ui, &mut self.console, &mut self.store_armed))
                    .inner;
                self.report(result);
            }
            WindowKind::Presets => {
                let Some(window) = self.windows.workspace.window_mut(kind) else { return };
                let mut family = window.family();
                let result = egui::ScrollArea::vertical()
                    .show(ui, |ui| self.pools.presets(ui, &mut self.console, &self.snapshot, &mut family, &mut self.store_armed))
                    .inner;
                if let Some(window) = self.windows.workspace.window_mut(kind) {
                    window.preset_family = Some(family.key().to_string());
                }
                self.report(result);
            }
            WindowKind::Output => self.output_contents(ui),
            WindowKind::Cues => {
                let result = playback_ui::cues_window(ui, &mut self.console, &self.snapshot, &mut self.store_armed);
                self.report(result);
            }
            WindowKind::Executors => {
                let result = playback_ui::executors_window(
                    ui,
                    &mut self.console,
                    &self.snapshot,
                    &mut self.store_armed,
                    &mut self.flash_held,
                );
                self.report(result);
            }
            WindowKind::Effects => {
                let result = effects_ui::effects_window(ui, &mut self.console);
                self.report(result);
            }
            WindowKind::Macros => {
                let result = egui::ScrollArea::vertical()
                    .show(ui, |ui| self.pools.macros(ui, &mut self.console, &mut self.store_armed))
                    .inner;
                self.report(result);
            }
            WindowKind::Stage => {
                let result = crate::stage_ui::stage_window(ui, &mut self.console, &self.snapshot);
                self.report(result);
            }
            WindowKind::Tracking => {
                let result = tracking_ui::tracking_window(ui, &mut self.console, &self.snapshot, self.display);
                self.report(result);
            }
            WindowKind::Sound => self.sound_window(ui),
            WindowKind::Sounds => self.sounds_window(ui),
            WindowKind::Videos => self.videos_window(ui),
            WindowKind::Midi => self.midi_window(ui),
        }
    }

    fn output_contents(&mut self, ui: &mut egui::Ui) {
        let count = self.snapshot.output.len().max(1);
        let universe = self.monitor_universe.min(count - 1);
        let executor = self.console.selected_executor();
        let view = faders::NextView { executor, current: self.snapshot.executors.get(&executor).and_then(|s| s.cue) };
        let mut action = None;
        egui::Panel::bottom("faders").resizable(false).show(ui, |ui| {
            ui.add_space(6.0);
            action = faders::show(
                ui,
                &mut self.fader_page,
                universe,
                &self.snapshot.channel_overrides[universe],
                &self.snapshot.output[universe],
                self.display,
                self.selected,
                &mut self.console,
                view,
            );
            ui.add_space(6.0);
        });
        self.report(action);
        egui::CentralPanel::default().show(ui, |ui| {
            self.output_status(ui);
            ui.add_space(6.0);
            if count > 1 {
                ui.horizontal(|ui| {
                    theme::section(ui, "Grille");
                    for u in 0..count {
                        let label = format!("Univers {}", u + 1);
                        if ui.selectable_label(u == universe, label).clicked() && u != universe {
                            self.monitor_universe = u;
                            self.grid_selection.clear();
                        }
                    }
                });
                ui.add_space(4.0);
            }
            let universe = self.monitor_universe.min(count - 1);
            // Univers envoyé en invité : la grille peut montrer ce qui part réellement.
            let guest = self.artnet.enabled
                && self.artnet.route(universe).guest
                && self.snapshot.guest_output.len() > universe;
            if guest {
                ui.horizontal(|ui| {
                    theme::section(ui, "Invité");
                    ui.checkbox(&mut self.monitor_guest, "Voir ce qui part en Art-Net")
                        .on_hover_text("Seuls les canaux que Folie pilote partent ; les autres à 0, laissés à l'autre console");
                });
                ui.add_space(4.0);
            }
            let output = if guest && self.monitor_guest {
                self.snapshot.guest_output[universe].clone()
            } else {
                self.snapshot.output[universe].clone()
            };
            let output = &output;
            self.grid_selection_bar(ui, universe, output);
            let starts: BTreeSet<u16> =
                self.console.show.patch.fixtures().iter().filter(|f| f.universe == universe).map(|f| f.address).collect();
            let labels = if universe == 0 { self.channel_labels.clone() } else { super::universe_labels(&self.console.show.patch, universe) };
            let marks = monitor::Marks {
                labels: &labels,
                starts: &starts,
                overrides: &self.snapshot.channel_overrides[universe],
            };
            // Glisser choisit des canaux : la grille ne défile qu'à la molette ou par la barre.
            let clicked = egui::ScrollArea::vertical()
                .auto_shrink(false)
                .scroll_source(egui::scroll_area::ScrollSource::MOUSE_WHEEL | egui::scroll_area::ScrollSource::SCROLL_BAR)
                .show(ui, |ui| monitor::show(ui, output, &marks, self.display, &mut self.grid_selection))
                .inner;
            if let Some(channel) = clicked {
                self.selected = Some(channel);
                self.fader_page = (channel as usize - 1) / faders::FADERS_PER_PAGE;
            }
        });
    }

    /// Plusieurs canaux choisis dans la grille : un niveau commun, plein, zéro, les rendre,
    /// ou la commande `Dmx` équivalente dans la ligne de commande.
    fn grid_selection_bar(&mut self, ui: &mut egui::Ui, universe: usize, output: &folie_dmx::Universe) {
        let channels: Vec<u16> = self.grid_selection.channels.iter().copied().collect();
        // Toujours là, même vide : la grille ne bouge pas quand la sélection change.
        let several = channels.len() >= 2;
        let engine = self.console.engine();
        let set = |value: u8| channels.iter().for_each(|c| engine.set_channel(universe, *c, value));
        let command = self.grid_selection.command(universe);
        let mut to_command_line = false;
        let mut deselect = false;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(24.0);
                theme::section(ui, "Sélection");
                if !several {
                    ui.label(egui::RichText::new("plusieurs canaux : glisser dans la grille, Maj-clic pour une plage, Cmd-clic pour en ajouter").color(theme::MUTED));
                    return;
                }
                ui.label(egui::RichText::new(format!("{} canaux", channels.len())).family(theme::medium()));
                let mut value = output.get(channels[0]).unwrap_or(0);
                let slider = egui::Slider::new(&mut value, 0..=255).text("DMX");
                let response = ui.add(slider).on_hover_text("Force tous les canaux choisis à cette valeur");
                response.widget_info(|| egui::WidgetInfo::slider(true, f64::from(value), "Niveau des canaux choisis"));
                if response.changed() {
                    set(value);
                }
                if ui.button("Plein").on_hover_text("Tous à 255").clicked() {
                    set(255);
                }
                if ui.button("Zéro").on_hover_text("Tous à 0").clicked() {
                    set(0);
                }
                if ui.button("Éventail").on_hover_text("De 0 à 255, dans l'ordre des canaux").clicked() {
                    let last = channels.len() - 1;
                    for (i, c) in channels.iter().enumerate() {
                        engine.set_channel(universe, *c, (i as f32 * 255.0 / last as f32).round() as u8);
                    }
                }
                if ui.button("Rendre").on_hover_text("Rend ces canaux à Folie").clicked() {
                    for c in &channels {
                        engine.send(folie_engine::Command::ReleaseChannel { universe, channel: *c });
                    }
                }
                if ui.button("Ligne de commande").on_hover_text(format!("« {command} At » dans la ligne de commande")).clicked() {
                    to_command_line = true;
                }
                if ui.button("Aucun").on_hover_text("Ne plus choisir de canal").clicked() {
                    deselect = true;
                }
            });
            let hint = if several { command.as_str() } else { " " };
            ui.label(egui::RichText::new(hint).size(11.5).color(theme::MUTED));
        });
        ui.add_space(4.0);
        if to_command_line {
            self.command_line.input = format!("{command} At ");
        }
        if deselect {
            self.grid_selection.clear();
        }
    }

    /// Carte d'état de la sortie : interface, fréquence, erreurs, légende de la grille,
    /// puis les réglages Art-Net (un univers par ligne) et sACN.
    fn output_status(&mut self, ui: &mut egui::Ui) {
        let snapshot = self.snapshot.clone();
        let mut artnet = self.artnet.clone();
        let mut sacn = self.sacn.clone();
        let mut usb_universe = self.usb_universe;
        let universes = super::used_universes(&self.console.show.patch);
        let mut interface = None;
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                theme::section(ui, "Sortie");
                ui.label(snapshot.output_names.join(", "));
                ui.label(egui::RichText::new(format!("{:.1} Hz", self.rate.hz)).monospace().color(theme::MUTED));
                let errors = egui::RichText::new(format!("erreurs {}", snapshot.output_errors));
                ui.label(if snapshot.output_errors > 0 { errors.color(theme::DANGER) } else { errors.color(theme::MUTED) });
                ui.add_space(8.0);
                ui.label(egui::RichText::new("Interface").color(theme::MUTED));
                let menu = ui.menu_button(format!("{} …", self.output.short_name()), |ui| {
                    super::interface_menu(ui, &self.ports, &self.udmx, &self.output)
                });
                menu.response.on_hover_text(self.output.describe(usb_universe));
                interface = menu.inner.flatten();
                if self.output.untested() {
                    let text = folie_dmx::interface::UNTESTED;
                    ui.label(egui::RichText::new(text).size(12.0).color(theme::EXECUTOR))
                        .on_hover_text("Écrite d'après la documentation, jamais essayée sur une vraie interface : dites-nous si elle marche.");
                }
                let label = ui.label(egui::RichText::new("univers").color(theme::MUTED));
                let mut number = usb_universe + 1;
                ui.add(egui::DragValue::new(&mut number).range(1..=folie_engine::MAX_UNIVERSES))
                    .labelled_by(label.id)
                    .on_hover_text("L'interface USB ne sort qu'un univers : celui-ci. Les autres partent en Art-Net.");
                usb_universe = number - 1;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::chip(ui, theme::DANGER, "forcé");
                    theme::chip(ui, theme::TEXT, "niveau");
                    theme::chip(ui, monitor::PATCHED, "patché");
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                theme::section(ui, "Art-Net");
                ui.checkbox(&mut artnet.enabled, "Actif")
                    .on_hover_text("Envoyer aussi en Art-Net chaque univers du patch, en plus de la sortie choisie");
                let label = ui.label(egui::RichText::new("Destination").color(theme::MUTED));
                deferred_text(ui, "artnet-destination", &mut artnet.destination, "", label.id)
                    .on_hover_text("Adresse d'un node ou d'une console, ou de diffusion : 255.255.255.255, 2.255.255.255…");
                if artnet.enabled {
                    poll_status(ui, self.artnet_poll.as_ref());
                }
            });
            artnet_routes(ui, &mut artnet, &universes);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                theme::section(ui, "sACN");
                ui.checkbox(&mut sacn.enabled, "Actif").on_hover_text("Envoyer aussi l'univers 1 en sACN (E1.31), en plus de la sortie choisie");
                let label = ui.label(egui::RichText::new("Univers").color(theme::MUTED));
                let (min, max) = (folie_dmx::sacn::MIN_UNIVERSE, folie_dmx::sacn::MAX_UNIVERSE);
                ui.add(egui::DragValue::new(&mut sacn.universe).range(min..=max)).labelled_by(label.id);
                let label = ui.label(egui::RichText::new("Node").color(theme::MUTED));
                deferred_text(ui, "sacn-destination", &mut sacn.destination, "multicast", label.id)
                    .on_hover_text("Vide : multicast, tous les récepteurs de l'univers. Sinon l'adresse d'un node.");
                let label = ui.label(egui::RichText::new("Priorité").color(theme::MUTED));
                ui.add(egui::DragValue::new(&mut sacn.priority).range(0..=200))
                    .labelled_by(label.id)
                    .on_hover_text("0 à 200 (100 par défaut) : un récepteur suit la source de plus haute priorité");
            });
        });
        if artnet != self.artnet || sacn != self.sacn || usb_universe != self.usb_universe {
            self.artnet = artnet;
            self.sacn = sacn;
            self.usb_universe = usb_universe;
            self.artnet_changed();
        }
        self.interface_action(interface);
    }

    /// Affiche le résultat d'une action dans la ligne de commande ; le show est
    /// marqué modifié si l'action l'a changé.
    fn report(&mut self, result: Option<Result<folie_control::Outcome, folie_control::CommandError>>) {
        if let Some(result) = result
            && self.command_line.report(result)
        {
            self.mark_dirty();
        }
    }
}

/// Champ d'adresse : la valeur ne change qu'à la fin de la saisie (sinon chaque lettre
/// rebrancherait les sorties).
fn deferred_text(ui: &mut egui::Ui, salt: impl std::hash::Hash + std::fmt::Debug, value: &mut String, hint: &str, label: egui::Id) -> egui::Response {
    let id = egui::Id::unique(salt);
    let mut text = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| value.clone());
    let edit = ui
        .add(egui::TextEdit::singleline(&mut text).hint_text(hint).desired_width(130.0).font(egui::TextStyle::Monospace))
        .labelled_by(label);
    if edit.lost_focus() {
        *value = text.trim().to_string();
        ui.data_mut(|d| d.remove::<String>(id));
    } else if edit.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text));
    }
    edit
}

/// Une console a-t-elle interrogé le réseau (ArtPoll) ? Elle voit alors Folie.
fn poll_status(ui: &mut egui::Ui, responder: Option<&folie_dmx::artnet::PollResponder>) {
    let (text, color, help) = match responder.map(|r| r.last_poll()) {
        None => (
            "pas d'annonce".to_string(),
            theme::MUTED,
            "Le port Art-Net 6454 est pris par un autre logiciel : l'Art-Net part quand même, mais les consoles ne voient pas Folie dans leur liste",
        ),
        Some(None) => ("aucune console ne l'a interrogée".to_string(), theme::MUTED, "Folie répond aux ArtPoll : une console qui cherche les nodes la verra"),
        Some(Some(poll)) => {
            let seconds = poll.at.elapsed().as_secs();
            let color = if seconds < 10 { theme::GO } else { theme::MUTED };
            (format!("vue par {} (il y a {seconds} s)", poll.from), color, "Dernière console qui a cherché les nodes Art-Net ; Folie lui a répondu")
        }
    };
    ui.label(egui::RichText::new(text).size(11.5).color(color)).on_hover_text(help);
}

/// Une ligne par univers du patch : envoyé ou non, adresse Art-Net, destination propre.
fn artnet_routes(ui: &mut egui::Ui, artnet: &mut ArtNetSettings, universes: &BTreeSet<usize>) {
    let mut taken: BTreeMap<u16, usize> = BTreeMap::new();
    let indent = 70.0;
    for &universe in universes {
        let mut route = artnet.route(universe);
        ui.horizontal(|ui| {
            ui.add_space(indent);
            let name = format!("Univers {}", universe + 1);
            ui.checkbox(&mut route.enabled, egui::RichText::new(&name).monospace())
                .on_hover_text(format!("Envoyer l'univers {} de Folie en Art-Net", universe + 1));
            ui.label(egui::RichText::new("›").color(theme::MUTED));
            let label = ui.label(egui::RichText::new("Art-Net").color(theme::MUTED));
            ui.add(egui::DragValue::new(&mut route.port_address).range(0..=folie_dmx::artnet::MAX_UNIVERSE))
                .labelled_by(label.id)
                .on_hover_text("Adresse de port Art-Net (0 à 32767). La plupart des consoles lisent l'Art-Net 0 sur leur univers 1.");
            let (net, subnet, u) = folie_dmx::artnet::split_universe(route.port_address);
            ui.label(egui::RichText::new(format!("{net}:{subnet}:{u}")).monospace().size(11.5).color(theme::MUTED))
                .on_hover_text("net : sous-réseau : univers");
            let label = ui.label(egui::RichText::new("vers").color(theme::MUTED));
            deferred_text(ui, ("artnet-route", universe), &mut route.destination, "commune", label.id)
                .on_hover_text("Vide : la destination commune, au-dessus. Sinon l'adresse d'un autre node ou d'une autre console.");
            ui.checkbox(&mut route.guest, "invité").on_hover_text(
                "Fusion avec une autre console (HTP) : seuls les canaux que Folie pilote partent \
                 (programmer, executors allumés, canaux forcés), 0 partout ailleurs. \
                 L'autre console garde la main sur tout le reste.",
            );
            if route.enabled
                && let Some(other) = taken.insert(route.port_address, universe)
            {
                let text = format!("même adresse que l'univers {}", other + 1);
                ui.label(egui::RichText::new(text).size(11.5).color(theme::DANGER));
            }
        });
        if route != artnet.route(universe) {
            artnet.routes.insert(universe, route);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_and_recall_layouts() {
        let mut state = WindowsState::new(Some(Workspace::first_launch()), BTreeMap::new());
        state.store(1, "Programmation".into());

        state.workspace.close(WindowKind::Groups);
        state.open(WindowKind::Output);
        // La sortie DMX était sur le vidéoprojecteur, à droite du portable.
        state.workspace.window_mut(WindowKind::Output).unwrap().placement =
            Placement::at_size(egui::pos2(3000.0, 100.0), egui::vec2(800.0, 600.0));
        assert!(state.store(2, "Spectacle".into()).contains("enregistrée"));
        assert!(state.store(2, "Spectacle".into()).contains("remplace"));

        let laptop = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1440.0, 900.0));
        state.recall(1, &[laptop]).unwrap();
        let open: Vec<WindowKind> = state.workspace.windows.iter().map(|w| w.kind).collect();
        assert_eq!(open, [WindowKind::Patch, WindowKind::Fixtures, WindowKind::Groups, WindowKind::Presets]);
        assert_eq!(state.current_layout, Some(1));

        // Vidéoprojecteur débranché : la fenêtre revient sur le portable.
        state.recall(2, &[laptop]).unwrap();
        let output = state.spawn[&WindowKind::Output].position().unwrap();
        assert!(laptop.contains(output), "{output:?}");

        assert!(state.recall(7, &[laptop]).is_err());
    }
}
