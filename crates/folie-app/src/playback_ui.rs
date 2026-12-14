//! Fenêtres Cues et Executors.

use std::collections::BTreeSet;

use eframe::egui::{self, Color32, RichText};
use folie_control::command::{ExecutorRef, Slot};
use folie_control::{CommandError, Console, Outcome};
use folie_engine::{ExecutorStatus, Snapshot};
use folie_fixture::FeatureGroup;
use folie_show::{
    ChaserDirection, Cue, CueNumber, CueTrigger, CueValue, ExecutorMode, ExecutorOptions, FaderFunction, MAX_PAGE, Priority, RestartMode,
    SLOTS_PER_PAGE, executor_label, executor_place,
};

use crate::theme;

type Action = Option<Result<Outcome, CommandError>>;

/// Places des executors à fader sur une page : une aile de 10.
pub const FADER_SLOTS: std::ops::RangeInclusive<u32> = 1..=10;
/// Places des executors à boutons, sans fader.
pub const BUTTON_SLOTS: std::ops::RangeInclusive<u32> = 11..=SLOTS_PER_PAGE;
const ARMED: Color32 = crate::theme::DANGER;
const MODE: Color32 = Color32::from_rgb(120, 170, 255);
const DELAY: Color32 = crate::theme::EXECUTOR;
const FADE: Color32 = crate::theme::INFO;
const BAR_HEIGHT: f32 = 14.0;
/// Ligne de la cue en cours, en grand.
const NOW_HEIGHT: f32 = 24.0;

/// Jauge de transition, toujours à la même place pour que rien ne bouge :
/// ambre pendant le délai, bleue pendant le fondu, vide au repos.
fn transition_bar(ui: &mut egui::Ui, status: Option<&ExecutorStatus>, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, BAR_HEIGHT), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
    // En pause : tout est figé, la jauge le dit en ambre.
    if status.is_some_and(|s| s.paused) {
        painter.rect_filled(rect, 3.0, DELAY.gamma_multiply(0.45));
        painter.rect_stroke(rect, 3.0, egui::Stroke::new(1.0, DELAY), egui::StrokeKind::Inside);
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, "pause", egui::FontId::proportional(11.0), Color32::WHITE);
        return;
    }
    // Chenillard : avancement du pas ; crossfade : position du fader dans la transition.
    let steady = status.and_then(|s| match (s.step, s.manual, s.cue) {
        (Some(step), _, Some(cue)) => Some((step, format!("pas {}/{}", cue + 1, s.cue_count))),
        (_, Some(manual), _) => Some((manual, format!("crossfade {:.0} %", manual * 100.0))),
        _ => None,
    });
    // Cue suivante qui partira seule (Follow, Wait) : compte à rebours en vert.
    let auto = status.and_then(|s| s.auto_next);
    if let (Some(s), Some((_, left)), None) = (status.filter(|s| !s.in_transition()), auto, &steady) {
        let fraction = s.elapsed / (s.elapsed + left).max(f32::EPSILON);
        let filled = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * fraction.clamp(0.0, 1.0), rect.height()));
        painter.rect_filled(filled, 3.0, theme::GO.gamma_multiply(0.7));
        let text = format!("suite dans {left:.1} s");
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(11.0), Color32::WHITE);
        return;
    }
    let Some(s) = status.filter(|s| steady.is_some() || s.in_transition()) else { return };
    let stepping = steady.is_some();
    let (fraction, color, text) = if let Some((fraction, text)) = steady {
        (fraction, FADE, text)
    } else if s.elapsed >= s.delay + s.fade {
        // Temps de la cue écoulé : des paramètres finissent sur leurs temps propres.
        (s.elapsed / s.duration.max(f32::EPSILON), FADE, format!("temps propres {:.1} s", s.duration - s.elapsed))
    } else if s.elapsed < s.delay {
        (s.elapsed / s.delay, DELAY, format!("délai {:.1} s", s.delay - s.elapsed))
    } else {
        let into_fade = s.elapsed - s.delay;
        (into_fade / s.fade.max(f32::EPSILON), FADE, format!("fondu {:.1} s", (s.fade - into_fade).max(0.0)))
    };
    // La suivante partira seule : on l'annonce pendant la transition.
    let text = match auto {
        Some((_, left)) if !stepping => format!("{text} · suite dans {left:.1} s"),
        _ => text,
    };
    let filled = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * fraction.clamp(0.0, 1.0), rect.height()));
    painter.rect_filled(filled, 3.0, color);
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(11.0), Color32::WHITE);
}

/// État d'un executor, pour que sa carte se lise de loin.
#[derive(Clone, Copy, PartialEq)]
enum State {
    /// Rien d'assigné.
    Empty,
    /// Une séquence (ou une macro) assignée, mais éteinte.
    Off,
    /// La séquence tourne, ou la macro joue : la carte prend la couleur de sa source.
    On(Color32),
}

impl State {
    fn of(console: &Console, executor: u32, status: Option<&ExecutorStatus>) -> Self {
        if let Some((number, _)) = console.executor_macro(executor) {
            let playing = console.macros_in_progress().iter().any(|p| p.number == number);
            if playing { Self::On(theme::GO) } else { Self::Off }
        } else if console.executor(executor).is_none() {
            Self::Empty
        } else if status.is_some_and(|s| s.cue.is_some()) {
            Self::On(theme::EXECUTOR)
        } else {
            Self::Off
        }
    }
}

/// Cadre d'un executor, de largeur fixe, contenu centré. Allumé, il prend un fond
/// teinté et une bordure épaisse de sa couleur. Un executor fixé (présent sur
/// toutes les pages) a un cadre en pointillés. L'executor sélectionné, celui du GO
/// principal (Espace), porte une bande jaune en haut.
/// Couleurs de repère proposées pour un executor : (nom, rouge, vert, bleu), lisibles sur
/// le fond sombre.
pub const EXECUTOR_COLORS: [(&str, [u8; 3]); 12] = [
    ("Rouge", [229, 72, 77]),
    ("Orange", [240, 140, 58]),
    ("Jaune", [232, 200, 64]),
    ("Vert", [76, 175, 80]),
    ("Turquoise", [38, 166, 154]),
    ("Cyan", [64, 190, 230]),
    ("Bleu", [60, 130, 230]),
    ("Indigo", [100, 110, 220]),
    ("Violet", [160, 110, 230]),
    ("Magenta", [215, 90, 200]),
    ("Rose", [240, 130, 170]),
    ("Gris", [150, 155, 165]),
];

/// Choix de la couleur d'un executor : pastilles, aucune, ou une autre au sélecteur.
/// Renvoie le choix (`Some(None)` : plus de couleur).
fn color_choice(ui: &mut egui::Ui, executor: u32, current: Option<[u8; 3]>) -> Option<Option<[u8; 3]>> {
    let mut chosen = None;
    let swatch = |ui: &mut egui::Ui, rgb: [u8; 3], name: &str, on: bool| {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::click());
        ui.painter().rect_filled(rect, 4.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
        if on || response.hovered() {
            ui.painter().rect_stroke(rect.expand(1.5), 5.0, egui::Stroke::new(2.0, theme::TEXT), egui::StrokeKind::Outside);
        }
        let name = name.to_string();
        response.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        response.on_hover_text(name_hint(rgb))
    };
    fn name_hint([r, g, b]: [u8; 3]) -> String {
        format!("#{r:02x}{g:02x}{b:02x}")
    }
    egui::Grid::new(("executor-colors", executor)).spacing([5.0, 5.0]).show(ui, |ui| {
        for (i, (name, rgb)) in EXECUTOR_COLORS.iter().enumerate() {
            if swatch(ui, *rgb, name, current == Some(*rgb)).clicked() {
                chosen = Some(Some(*rgb));
            }
            if i % 6 == 5 {
                ui.end_row();
            }
        }
    });
    ui.horizontal(|ui| {
        if ui.add_enabled(current.is_some(), egui::Button::new("Aucune")).clicked() {
            chosen = Some(None);
        }
        // Une autre couleur, au sélecteur de Folie.
        ui.menu_button("Autre…", |ui| {
            let id = egui::Id::unique(("executor-color-hsv", executor));
            let start = current.unwrap_or([60, 130, 230]).map(|c| c as f32 / 255.0);
            let mut hsv = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || folie_control::color::rgb_to_hsv(start)));
            if crate::color_picker::hsv_picker(ui, &mut hsv) {
                let rgb = folie_control::color::hsv_to_rgb(hsv).map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
                chosen = Some(Some(rgb));
            }
            ui.data_mut(|d| d.insert_temp(id, hsv));
        });
    });
    chosen
}

fn card<R>(
    ui: &mut egui::Ui,
    width: f32,
    state: State,
    fixed: bool,
    selected: bool,
    tag: Option<[u8; 3]>,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> (R, egui::Response) {
    let (fill, stroke) = match state {
        State::Empty => (theme::BG, egui::Stroke::new(1.0, theme::SURFACE_2)),
        State::Off => (theme::SURFACE_1, egui::Stroke::new(1.0, theme::LINE)),
        State::On(color) => (theme::SURFACE_1.lerp_to_gamma(color, 0.14), egui::Stroke::new(2.0, color)),
    };
    // Couleur de repère : un léger voile sur le fond, en plus de la bande du bas.
    let fill = match tag {
        Some([r, g, b]) => fill.lerp_to_gamma(Color32::from_rgb(r, g, b), 0.12),
        None => fill,
    };
    let frame = egui::Frame::new()
        .fill(fill)
        .stroke(if fixed { egui::Stroke::new(stroke.width, Color32::TRANSPARENT) } else { stroke })
        .corner_radius(8)
        // La bordure épaisse mange la marge : toutes les cartes gardent la même taille.
        .inner_margin(7.0 - stroke.width)
        .show(ui, |ui| {
            ui.set_width(width);
            ui.vertical_centered(add).inner
        });
    if fixed {
        let r = frame.response.rect.shrink(stroke.width / 2.0);
        let outline = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        let color = if let State::On(color) = state { color } else { theme::MUTED };
        ui.painter().extend(egui::Shape::dashed_line(&outline, egui::Stroke::new(stroke.width, color), 5.0, 3.0));
    }
    if selected {
        let r = frame.response.rect;
        let band = egui::Rect::from_min_size(r.min, egui::vec2(r.width(), 5.0));
        let corners = egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
        ui.painter().rect_filled(band, corners, theme::SELECTION);
    }
    // Couleur de repère : en bas, le haut est à la sélection.
    if let Some([r, g, b]) = tag {
        let rect = frame.response.rect;
        let band = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - 5.0), rect.max);
        let corners = egui::CornerRadius { nw: 0, ne: 0, sw: 8, se: 8 };
        ui.painter().rect_filled(band, corners, Color32::from_rgb(r, g, b));
    }
    (frame.inner, frame.response)
}

/// Executor qu'on glisse par son numéro.
#[derive(Clone, Copy)]
struct ExecutorDrag(u32);

/// Désigne un numéro d'executor sans ambiguïté de page.
fn executor_ref(executor: u32) -> ExecutorRef {
    let (page, slot) = executor_place(executor);
    ExecutorRef { page: Some(page), slot }
}

/// Un executor glissé sur cette carte : contour, puis déplacement (ou copie avec Option/Alt).
fn executor_drop(ui: &egui::Ui, console: &mut Console, card: &egui::Response, executor: u32) -> Action {
    if let Some(drag) = card.dnd_hover_payload::<ExecutorDrag>()
        && drag.0 != executor
    {
        ui.painter().rect_stroke(card.rect, 8.0, egui::Stroke::new(2.0, theme::SELECTION), egui::StrokeKind::Inside);
    }
    let drag = card.dnd_release_payload::<ExecutorDrag>().filter(|d| d.0 != executor)?;
    let (from, to) = (Slot::Executor(executor_ref(drag.0)), Slot::Executor(executor_ref(executor)));
    Some(if ui.input(|i| i.modifiers.alt) { console.copy_slot(from, to) } else { console.move_slot(from, to) })
}

/// « Vers l'executor » : copier ou déplacer vers une autre place (`5` sur la page en cours, `2.5`).
fn copy_move_executor(ui: &mut egui::Ui, console: &mut Console, executor: u32) -> Action {
    let mut action = None;
    let id = egui::Id::unique(("executor-copy-to", executor));
    let mut to = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_default();
    ui.horizontal(|ui| {
        let label = ui.label("Vers l'executor");
        let edit = egui::TextEdit::singleline(&mut to).hint_text("5").font(egui::TextStyle::Monospace).desired_width(50.0);
        ui.add(edit).labelled_by(label.id).on_hover_text("Place sur la page en cours (5), ou page.place (2.5)");
        let target = parse_executor(&to);
        let copy = ui.add_enabled(target.is_some(), egui::Button::new("Copier")).on_hover_text("Vers une place libre, avec une copie de la séquence");
        let moved = ui.add_enabled(target.is_some(), egui::Button::new("Déplacer")).on_hover_text("Si la place est prise, les deux s'échangent");
        if let Some(target) = target {
            let from = Slot::Executor(executor_ref(executor));
            if copy.clicked() {
                action = Some(console.copy_slot(from, Slot::Executor(target)));
            }
            if moved.clicked() {
                action = Some(console.move_slot(from, Slot::Executor(target)));
            }
        }
    });
    if action.is_some() {
        ui.data_mut(|d| d.remove::<String>(id));
        ui.close();
    } else {
        ui.data_mut(|d| d.insert_temp(id, to));
    }
    action
}

/// `5` ou `2.5`.
fn parse_executor(text: &str) -> Option<ExecutorRef> {
    let text = text.trim().replace(',', ".");
    let (page, slot) = match text.split_once('.') {
        Some((page, slot)) => (Some(page.parse::<u32>().ok().filter(|p| (1..=MAX_PAGE).contains(p))?), slot),
        None => (None, text.as_str()),
    };
    let slot = slot.parse::<u32>().ok().filter(|s| (1..=SLOTS_PER_PAGE).contains(s))?;
    Some(ExecutorRef { page, slot })
}

fn cue_label(number: &CueNumber, name: &str) -> String {
    if name.is_empty() { number.to_string() } else { format!("{number} {name}") }
}

/// Cue en cours et cue suivante d'un executor.
fn cue_lines(console: &Console, executor: u32, status: Option<&ExecutorStatus>) -> (String, String) {
    let Some((_, sequence)) = console.executor(executor) else {
        return ("vide".into(), "Store puis clic ici".into());
    };
    let current = status.and_then(|s| s.cue);
    let label = |i: usize| sequence.cues.iter().nth(i).map(|(n, c)| cue_label(n, &c.name));
    let now = current.and_then(label).unwrap_or_else(|| "éteint".into());
    let next = match current.map_or(Some(0), |c| c.checked_add(1)).and_then(label) {
        Some(next) => next,
        None if sequence.cues.is_empty() => "aucune cue".into(),
        None => "fin de séquence".into(),
    };
    (now, next)
}

fn store_here(ui: &mut egui::Ui, console: &mut Console, executor: u32, store_armed: &mut bool, width: f32) -> Action {
    let button = egui::Button::new(RichText::new("Enregistrer ici").family(theme::medium()).color(Color32::WHITE)).fill(ARMED);
    if ui.add_sized([width, 26.0], button).on_hover_text(format!("Store executor {executor}", executor = executor_label(executor))).clicked() {
        *store_armed = false;
        return Some(console.store_in_executor(executor));
    }
    None
}

/// Touches de l'executor selon son mode. Flash : actif tant que la touche est maintenue.
/// GO est vert quand l'executor a une séquence ; sur un executor vide, tout reste discret.
fn mode_buttons(ui: &mut egui::Ui, console: &mut Console, executor: u32, held: &mut BTreeSet<u32>, width: f32) -> Action {
    // Executor qui lance une macro : une seule touche verte (Arrêter pendant qu'elle joue).
    if let Some((number, m)) = console.executor_macro(executor) {
        let name = m.name.clone();
        let running = console.macros_in_progress().iter().any(|p| p.number == number);
        let (button, help) = if running {
            (egui::Button::new(RichText::new("Arrêter").size(12.0)), format!("Arrêter la macro {number} « {name} »"))
        } else {
            (theme::primary_button("Macro"), format!("Lancer la macro {number} « {name} »"))
        };
        if ui.add_sized([width, 26.0], button).on_hover_text(help).clicked() {
            return Some(if running { Ok(console.stop_macro(number)) } else { console.press(executor) });
        }
        return None;
    }
    let assigned = console.executor(executor).is_some();
    let mode = console.executor(executor).map_or(ExecutorMode::Go, |(x, _)| x.mode);
    let quiet = |text: &'static str| {
        let text = RichText::new(text).size(12.0);
        egui::Button::new(if assigned { text } else { text.color(theme::MUTED) })
    };
    // Back et Off en icônes seules : les cartes sont étroites.
    let quiet_icon = |glyph: &'static str, name: &'static str| {
        let mark = theme::icon(glyph).size(14.0);
        theme::icon_only(if assigned { mark } else { mark.color(theme::MUTED) }, name)
    };
    let key = |text: &'static str| -> theme::Named<'static> {
        let label = RichText::new(text).family(theme::medium());
        match (assigned, text) {
            (true, "Go") => {
                let dark = Color32::from_rgb(10, 40, 30);
                theme::icon_button(theme::icon(crate::icons::PLAY).size(13.0).color(dark), label.color(dark)).fill(theme::GO)
            }
            (true, _) => theme::named(theme::primary_button(text), text),
            (false, "Go") => theme::icon_button(theme::icon(crate::icons::PLAY).size(13.0).color(theme::MUTED), RichText::new(text).size(12.0).color(theme::MUTED)),
            (false, _) => theme::named(quiet(text), text),
        }
    };
    let mut action = None;
    match mode {
        ExecutorMode::Go | ExecutorMode::Kill => {
            let main = if mode == ExecutorMode::Kill { "Kill" } else { "Go" };
            ui.spacing_mut().button_padding.x = 4.0;
            ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
            // Assez large : les trois touches côte à côte ; sinon GO en pleine largeur au-dessus.
            let wide = width >= 120.0;
            let go_width = if wide { (width - 6.0) / 3.0 } else { width };
            let small = if wide { go_width } else { (width - 3.0) / 2.0 };
            // Les clics sont notés d'abord, puis joués : la console n'est empruntée qu'une fois.
            let (mut go, mut back, mut off) = (false, false, false);
            let mut back_off = |ui: &mut egui::Ui| {
                back |= ui.add_sized([small, 24.0], quiet_icon(crate::icons::BACK, "Back")).on_hover_text(format!("Back executor {executor}", executor = executor_label(executor))).clicked();
                off |= ui.add_sized([small, 24.0], quiet_icon(crate::icons::STOP, "Off")).on_hover_text(format!("Éteindre l'executor {executor}", executor = executor_label(executor))).clicked();
            };
            ui.horizontal(|ui| {
                let help = if mode == ExecutorMode::Kill {
                    format!("Go executor {executor}, et Off sur tous les autres", executor = executor_label(executor))
                } else {
                    format!("Go executor {executor}", executor = executor_label(executor))
                };
                go = ui.add_sized([go_width, 26.0], key(main)).on_hover_text(help).clicked();
                if wide {
                    back_off(ui);
                }
            });
            if !wide {
                ui.horizontal(back_off);
            }
            if back {
                action = Some(console.back(Some(executor)));
            }
            if off {
                action = Some(console.off(Some(executor)));
            }
            if go {
                action = Some(console.press(executor));
            }
        }
        ExecutorMode::Flash | ExecutorMode::Swop => {
            let help = if mode == ExecutorMode::Swop {
                format!("Swop executor {executor} (maintenir) : seul lui éclaire", executor = executor_label(executor))
            } else {
                format!("Flash executor {executor} (maintenir)", executor = executor_label(executor))
            };
            let response = ui.add_sized([width, 26.0], key(mode.label())).on_hover_text(help);
            let down = response.is_pointer_button_down_on();
            if down && held.insert(executor) {
                console.flash(executor, true);
            } else if !down && held.remove(&executor) {
                console.flash(executor, false);
            }
        }
        ExecutorMode::Toggle => {
            let on = console.engine().snapshot().executors.get(&executor).is_some_and(|s| s.cue.is_some());
            let button = if on { theme::primary_button("Bascule") } else { quiet("Bascule") };
            if ui.add_sized([width, 26.0], button).on_hover_text(format!("Basculer l'executor {executor}", executor = executor_label(executor))).clicked() {
                action = Some(console.press(executor));
            }
        }
    }
    action
}

/// Largeur d'une colonne du menu d'un executor.
const MENU_COLUMN: f32 = 280.0;

/// « Lancer une macro » : sous-menu des macros du show.
fn macro_choice(ui: &mut egui::Ui, console: &mut Console, executor: u32) -> Action {
    let macros: Vec<(u32, String)> = console.show.macros.iter().map(|(n, m)| (*n, m.name.clone())).collect();
    if macros.is_empty() {
        ui.weak("Pas de macro : Store Macro 1, ou le pool Macros");
        return None;
    }
    let current = console.executor_macro(executor).map(|(n, _)| n);
    let mut action = None;
    ui.menu_button("Lancer une macro", |ui| {
        for (number, name) in macros {
            if ui.add(egui::Button::selectable(current == Some(number), format!("{number}. {name}"))).clicked() {
                action = Some(console.set_executor_macro(executor, Some(number)));
                ui.close();
            }
        }
    });
    action
}

/// Menu du clic droit : lecture et comportement côte à côte, appliqués dès qu'on
/// les change ; puis nom, séquence, vider.
fn executor_menu(ui: &mut egui::Ui, console: &mut Console, executor: u32) -> Action {
    theme::menu_fields(ui);
    let mut action = None;
    let Some((x, sequence)) = console.executor(executor).map(|(x, s)| (*x, s.name.clone())) else {
        // Sans séquence : vide, ou il lance une macro.
        match console.executor_macro(executor).map(|(n, m)| (n, m.name.clone())) {
            Some((n, name)) => {
                ui.label(RichText::new(format!("Lance la macro {n} « {name} »")).color(theme::GO));
                if ui.button("Ne plus lancer de macro").clicked() {
                    action = Some(console.set_executor_macro(executor, None));
                    ui.close();
                }
                if let Some(a) = copy_move_executor(ui, console, executor) {
                    action = Some(a);
                }
            }
            None => {
                ui.label("Executor vide");
                ui.weak("Store, puis cliquez l'executor");
            }
        }
        if let Some(a) = macro_choice(ui, console, executor) {
            action = Some(a);
        }
        return action;
    };
    let (mut mode, mut o) = (x.mode, x.options);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(MENU_COLUMN);
            playing_options(ui, &mut mode, &mut o);
        });
        // Un séparateur vertical prendrait toute la hauteur et ferait grandir le menu à chaque image.
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.set_width(MENU_COLUMN);
            behaviour_options(ui, &mut o);
        });
    });
    if mode != x.mode {
        action = Some(console.set_executor_mode(executor, mode));
    }
    if o != x.options {
        action = Some(console.set_executor_options(executor, o));
    }
    ui.separator();
    let id = egui::Id::unique(("rename-executor", executor));
    let mut name = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or(sequence);
    ui.horizontal(|ui| {
        let label = ui.label("Nom");
        let edit = ui.add(egui::TextEdit::singleline(&mut name).desired_width(140.0)).labelled_by(label.id);
        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            action = Some(console.rename_executor(executor, name.clone()));
            ui.close();
        }
    });
    ui.data_mut(|d| d.insert_temp(id, name));
    // Couleur de repère : la pastille actuelle dans le titre du sous-menu.
    let response = ui.menu_button("Couleur", |ui| {
        if let Some(color) = color_choice(ui, executor, x.options.color) {
            action = Some(console.set_executor_options(executor, ExecutorOptions { color, ..x.options }));
        }
    });
    if let Some([r, g, b]) = x.options.color {
        // Le point du titre prend la couleur choisie.
        let rect = response.response.rect;
        let dot = egui::pos2(rect.right() - 14.0, rect.center().y);
        ui.painter().circle_filled(dot, 5.0, Color32::from_rgb(r, g, b));
    }
    let sequences: Vec<(u32, String)> = console.show.sequences.iter().map(|(n, s)| (*n, s.name.clone())).collect();
    ui.menu_button("Jouer une autre séquence", |ui| {
        for (number, name) in sequences {
            if ui.add(egui::Button::selectable(x.sequence == number, format!("{number}. {name}"))).clicked() {
                action = Some(console.assign_sequence(executor, number));
                ui.close();
            }
        }
    });
    if let Some(a) = copy_move_executor(ui, console, executor) {
        action = Some(a);
    }
    ui.separator();
    if ui.button("Vider l'executor").clicked() {
        action = Some(console.clear_executor(executor));
        ui.close();
    }
    action
}

/// Durée lisible à la française : « 0,50 ».
fn decimal(value: f32) -> String {
    format!("{value:.2}").replace('.', ",")
}

/// Colonne « lecture » : mode de la touche, chenillard, fonction du fader.
fn playing_options(ui: &mut egui::Ui, mode: &mut ExecutorMode, o: &mut ExecutorOptions) {
    theme::section(ui, "Mode");
    ui.horizontal_wrapped(|ui| {
        for m in ExecutorMode::ALL {
            let help = match m {
                ExecutorMode::Go => "Go, Back, Off : on avance dans la séquence",
                ExecutorMode::Flash => "Allumé à fond tant que la touche est maintenue",
                ExecutorMode::Toggle => "Un appui allume, le suivant éteint",
                ExecutorMode::Swop => "Comme Flash, et les autres executors s'éteignent pendant l'appui",
                ExecutorMode::Kill => "Go, et tous les autres executors s'éteignent",
            };
            ui.selectable_value(mode, m, m.label()).on_hover_text(help);
        }
    });

    ui.add_space(4.0);
    theme::section(ui, "Chenillard");
    ui.checkbox(&mut o.chaser, "Chenillard (les cues défilent seules)");
    let followed = match o.speed_master {
        Some(m) => format!("Suivre le master de vitesse {m}"),
        None => "Suivre le tempo du show".to_string(),
    };
    ui.add_enabled_ui(o.chaser, |ui| {
        let c = &mut o.chaser_settings;
        ui.horizontal(|ui| {
            let label = ui.label("Vitesse");
            ui.add_enabled(!c.follow_tempo, egui::DragValue::new(&mut c.bpm).range(1.0..=999.0).speed(1.0).suffix(" BPM"))
                .labelled_by(label.id)
                .on_hover_text("Pas par minute");
            if !c.follow_tempo {
                ui.weak(format!("= {} s par pas", decimal(60.0 / c.bpm.max(1.0))));
            }
        });
        ui.checkbox(&mut c.follow_tempo, followed);
        ui.horizontal(|ui| {
            let label = ui.label("Fondu entre pas");
            let mut percent = c.step_fade * 100.0;
            let response = ui
                .add(egui::DragValue::new(&mut percent).range(0.0..=100.0).speed(1.0).suffix(" %"))
                .labelled_by(label.id)
                .on_hover_text("En part de la durée d'un pas");
            if response.changed() {
                c.step_fade = (percent / 100.0).clamp(0.0, 1.0);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Sens");
            for d in ChaserDirection::ALL {
                ui.selectable_value(&mut c.direction, d, d.label());
            }
        });
    });

    ui.add_space(4.0);
    theme::section(ui, "Tempo");
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut o.speed_master, None, "Show").on_hover_text("Tempo du show (fenêtre Effets)");
        for m in 1..=folie_show::SPEED_MASTERS as u8 {
            ui.selectable_value(&mut o.speed_master, Some(m), format!("M{m}"))
                .on_hover_text(format!("Master de vitesse {m} (fenêtre Effets, ou Speed {m} At <BPM>)"));
        }
    });
    let hint = "Pour les effets calés sur le tempo, et le chenillard qui suit le tempo.";
    ui.add(egui::Label::new(RichText::new(hint).size(12.0).color(theme::MUTED)).wrap());

    ui.add_space(4.0);
    theme::section(ui, "Fader");
    ui.horizontal_wrapped(|ui| {
        for f in FaderFunction::ALL {
            ui.selectable_value(&mut o.fader, f, f.label());
        }
    });
    let hint = match o.fader {
        FaderFunction::Master => "Dose l'intensité.",
        FaderFunction::Temp => "Dose l'intensité ; l'executor ne joue que fader levé.",
        FaderFunction::Speed => "Vitesse des effets et du chenillard, de x0 à x2.",
        FaderFunction::Crossfade => "Fait la transition vers la cue suivante à la main : en montant, puis en descendant.",
    };
    ui.add(egui::Label::new(RichText::new(hint).size(12.0).color(theme::MUTED)).wrap());
    extra_faders_options(ui, o);
}

/// Faders en plus du principal (la carte s'élargit d'autant), et « le fader mène tout ».
fn extra_faders_options(ui: &mut egui::Ui, o: &mut ExecutorOptions) {
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.label("En plus").on_hover_text(format!(
            "Jusqu'à {} faders en plus, chacun avec sa fonction : la carte prend les places suivantes, qui doivent être vides",
            folie_show::MAX_EXTRA_FADERS
        ));
        let main = o.fader;
        for f in FaderFunction::ALL.into_iter().filter(|f| *f != main) {
            let on = o.extra_faders.contains(&Some(f));
            let full = o.extras().count() >= folie_show::MAX_EXTRA_FADERS;
            let response = ui.add_enabled(on || !full, egui::Button::selectable(on, f.label()));
            if response.on_hover_text(format!("Fader {} en plus du principal", f.label())).clicked() {
                if on {
                    o.extra_faders.iter_mut().filter(|slot| **slot == Some(f)).for_each(|slot| *slot = None);
                } else if let Some(slot) = o.extra_faders.iter_mut().find(|slot| slot.is_none()) {
                    *slot = Some(f);
                }
                o.normalize_faders();
            }
        }
    });
    let doses = [o.fader].into_iter().chain(o.extras()).any(|f| matches!(f, FaderFunction::Master | FaderFunction::Temp));
    if doses {
        ui.checkbox(&mut o.fade_all, "Le fader mène tout").on_hover_text(
            "Fader en bas, couleur, position, gobo… gardent ce qu'il y a dessous, et glissent vers ceux de l'executor quand on le monte",
        );
    }
}

/// Colonne « comportement » : démarrage, temps, priorité, protections.
fn behaviour_options(ui: &mut egui::Ui, o: &mut ExecutorOptions) {
    theme::section(ui, "Démarrage");
    ui.horizontal_wrapped(|ui| {
        ui.label("Reprise").on_hover_text("Cue jouée quand on rallume l'executor");
        for r in RestartMode::ALL {
            ui.selectable_value(&mut o.restart, r, r.label());
        }
    });
    ui.checkbox(&mut o.wrap, "Boucler en fin de séquence");
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.auto_start, "Auto start").on_hover_text("Lever le fader allume l'executor");
        ui.checkbox(&mut o.auto_stop, "Auto stop").on_hover_text("Fader à 0 : l'executor s'éteint");
    });

    ui.add_space(4.0);
    theme::section(ui, "Temps");
    ui.horizontal(|ui| {
        let label = ui.label("Off");
        ui.add(egui::DragValue::new(&mut o.off_time).range(0.0..=3600.0).speed(0.1).suffix(" s"))
            .labelled_by(label.id)
            .on_hover_text("Durée de l'extinction");
        ui.add_space(8.0);
        let mut own = o.back_time.is_some();
        ui.checkbox(&mut own, "Back");
        if own {
            let mut t = o.back_time.unwrap_or(1.0);
            ui.add(egui::DragValue::new(&mut t).range(0.0..=3600.0).speed(0.1).suffix(" s")).on_hover_text("Durée du Back");
            o.back_time = Some(t);
        } else {
            o.back_time = None;
            ui.weak("fondu de la cue");
        }
    });

    ui.add_space(4.0);
    theme::section(ui, "Priorité");
    ui.horizontal(|ui| {
        for p in Priority::ALL {
            ui.selectable_value(&mut o.priority, p, p.label());
        }
    });
    ui.checkbox(&mut o.ooo, "Ooo : s'éteint quand tout est repris")
        .on_hover_text("Off on Overwritten : l'executor s'éteint quand d'autres ont repris tout ce qu'il tient");
    ui.checkbox(&mut o.mib, "MIB : prépositionne dans le noir")
        .on_hover_text("Move in Black : les fixtures éteintes prennent d'avance leur position de la cue suivante");

    ui.add_space(4.0);
    theme::section(ui, "Protections");
    ui.checkbox(&mut o.protected, "Tout éteindre").on_hover_text("Ignore « Tout éteindre » (Off All)");
    ui.horizontal(|ui| {
        ui.checkbox(&mut o.swop_protect, "Swop").on_hover_text("Reste allumé quand un autre executor fait un Swop");
        ui.checkbox(&mut o.kill_protect, "Kill").on_hover_text("Reste allumé quand un autre executor fait un Kill");
    });
    ui.checkbox(&mut o.fixed, "Fixé (toutes les pages)").on_hover_text("Reste à sa place sur toutes les pages");
}

/// Repères des options actives, pour la carte de l'executor.
fn option_tags(options: &ExecutorOptions) -> String {
    let mut tags = Vec::new();
    if options.chaser {
        let c = options.chaser_settings;
        tags.push(if c.follow_tempo { "chenillard tempo".to_string() } else { format!("chenillard {:.0}", c.bpm) });
    }
    if let Some(m) = options.speed_master {
        tags.push(format!("vitesse M{m}"));
    }
    if options.wrap {
        tags.push("boucle".to_string());
    }
    if options.fader != FaderFunction::Master {
        tags.push(options.fader.label().to_lowercase());
    }
    if options.fade_all {
        tags.push("mène tout".into());
    }
    if options.priority != Priority::Normal {
        tags.push(format!("prio {}", options.priority.label().to_lowercase()));
    }
    if options.ooo {
        tags.push("Ooo".into());
    }
    if options.mib {
        tags.push("MIB".into());
    }
    if options.protected {
        tags.push("protégé".into());
    }
    if options.fixed {
        tags.push("fixe".into());
    }
    tags.join(" · ")
}

/// En-tête d'un executor : numéro (clic : sélection, clic droit : réglages),
/// mode et nom sur une ligne, puis cue en cours et suivante. Hauteur fixe pour
/// que tous les faders restent alignés.
fn executor_header(
    ui: &mut egui::Ui,
    console: &mut Console,
    executor: u32,
    status: Option<&ExecutorStatus>,
    width: f32,
) -> Action {
    let mut action = None;
    let selected = console.selected_executor() == executor;
    let info = console.executor(executor).map(|(x, s)| (x.mode.label(), s.name.clone(), option_tags(&x.options)));
    let launched = console.executor_macro(executor).map(|(n, m)| (n, m.name.clone(), m.lines.len()));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let title = RichText::new(executor_label(executor)).family(theme::medium());
        let empty = info.is_none() && launched.is_none();
        let title = if selected {
            title.color(theme::SELECTION)
        } else if empty {
            title.color(theme::MUTED)
        } else {
            title
        };
        let response = ui
            .selectable_label(selected, title)
            .on_hover_text(format!("Sélectionner (clic) · réglages (clic droit) · glisser : déplacer ({}-glisser : copier)", theme::ALT));
        if response.clicked() {
            action = Some(Ok(console.select_executor(executor)));
        }
        if !empty {
            let handle = response.interact(egui::Sense::click_and_drag());
            handle.dnd_set_drag_payload(ExecutorDrag(executor));
            if handle.dragged() {
                let name = info.as_ref().map(|i| i.1.clone()).or_else(|| launched.as_ref().map(|l| l.1.clone())).unwrap_or_default();
                crate::pools::drag_ghost(ui, egui::Id::unique("executor-drag"), &format!("Executor {} {name}", executor_label(executor)));
            }
        }
        // Le menu reste ouvert pendant qu'on coche les options ; un clic à côté le ferme.
        egui::Popup::context_menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            if let Some(a) = executor_menu(ui, console, executor) {
                action = Some(a);
            }
        });
        match (&info, &launched) {
            (Some((_, name, _)), _) | (None, Some((_, name, _))) => {
                ui.add(egui::Label::new(RichText::new(name).size(12.0)).truncate());
            }
            // Executor vide : rien à côté du numéro, la carte le dit déjà.
            (None, None) => {}
        }
    });
    // Lignes de hauteur fixe, coupées si trop longues : les cartes restent alignées.
    let line = |ui: &mut egui::Ui, text: &str, color: Color32| {
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(egui::vec2(width, 16.0), layout, |ui| {
            ui.set_min_size(egui::vec2(width, 16.0));
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(color)).truncate());
        });
    };
    // Mode et options actives sur une seule ligne : « Go · boucle · protégé ».
    let mode_line = match &info {
        Some((mode, _, tags)) if tags.is_empty() => mode.to_string(),
        Some((mode, _, tags)) => format!("{mode} · {tags}"),
        None => String::new(),
    };
    if let Some((number, _, lines)) = &launched {
        // Macro : son numéro en vert, puis sa progression quand elle joue.
        line(ui, &format!("Macro {number}"), theme::GO);
        let progress = console.macros_in_progress().into_iter().find(|p| p.number == *number);
        let state = match progress {
            Some(p) if p.waiting => format!("ligne {}/{} · attente", p.line, p.lines),
            Some(p) => format!("ligne {}/{}", p.line, p.lines),
            None => format!("{lines} ligne(s)"),
        };
        line(ui, &state, if progress.is_some() { theme::GO } else { theme::MUTED });
        line(ui, "", theme::MUTED);
        ui.add_space(NOW_HEIGHT - 16.0);
        transition_bar(ui, status, width);
        return action;
    }
    line(ui, &mode_line, MODE);
    if info.is_some() {
        let (now, next) = cue_lines(console, executor, status);
        // Cue en cours en grand : c'est ce qu'on cherche de loin.
        let active = status.is_some_and(|s| s.cue.is_some());
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(egui::vec2(width, NOW_HEIGHT), layout, |ui| {
            ui.set_min_size(egui::vec2(width, NOW_HEIGHT));
            let text = RichText::new(&now).size(18.0).family(theme::medium());
            let text = if active { text.color(theme::EXECUTOR) } else { text.color(theme::MUTED) };
            ui.add(egui::Label::new(text).truncate());
        });
        match status.and_then(|s| s.auto_next) {
            // Partira seule : en vert, le compte à rebours est dans la jauge.
            Some(_) => line(ui, &format!("› {next}"), theme::GO),
            None => line(ui, &format!("› {next}"), theme::MUTED),
        }
    } else {
        line(ui, "", theme::MUTED);
        line(ui, "", theme::MUTED);
        ui.add_space(NOW_HEIGHT - 16.0);
        // Executor vide : la place de la jauge, sans la jauge.
        ui.allocate_exact_size(egui::vec2(width, BAR_HEIGHT), egui::Sense::hover());
        return action;
    }
    transition_bar(ui, status, width);
    action
}

/// Corps d'un executor vide : la même place qu'un executor plein (les cartes restent
/// alignées), mais seulement un rail en pointillés et « vide ». Rien à cliquer.
fn empty_body(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let body = ui
        .scope(|ui| {
            ui.set_invisible();
            add(ui);
        })
        .response
        .rect;
    let painter = ui.painter();
    let top = egui::pos2(body.center().x, body.top() + 6.0);
    let bottom = egui::pos2(body.center().x, body.bottom() - 26.0);
    if bottom.y - top.y > 30.0 {
        painter.extend(egui::Shape::dashed_line(&[top, bottom], egui::Stroke::new(1.0, theme::SURFACE_3), 4.0, 4.0));
    }
    let label = egui::pos2(body.center().x, body.bottom() - 12.0);
    painter.text(label, egui::Align2::CENTER_CENTER, "vide", egui::FontId::proportional(11.5), theme::DEFAULT);
}

/// Ce que mémorise une cue, en quelques mots : « 4 fixtures · 1 preset · 1 effet ».
fn cue_contents(cue: &Cue) -> String {
    let count = |n: usize, word: &str| format!("{n} {word}{}", if n > 1 { "s" } else { "" });
    let mut parts = Vec::new();
    if !cue.values.is_empty() {
        parts.push(count(cue.values.len(), "fixture"));
    }
    let presets: BTreeSet<_> = cue
        .values
        .values()
        .flat_map(|values| values.values())
        .filter_map(|v| match v {
            CueValue::Preset(family, number) => Some((*family, *number)),
            _ => None,
        })
        .collect();
    if !presets.is_empty() {
        parts.push(count(presets.len(), "preset"));
    }
    match &cue.effects {
        None => {}
        Some(effects) if effects.is_empty() => parts.push("effets arrêtés".into()),
        Some(effects) => parts.push(count(effects.len(), "effet")),
    }
    if !cue.stopped_effects.is_empty() {
        let n = cue.stopped_effects.len();
        parts.push(format!("{} arrêté{}", count(n, "effet"), if n > 1 { "s" } else { "" }));
    }
    if parts.is_empty() { "vide".into() } else { parts.join(" · ") }
}

/// Place d'une cue par rapport à la cue en cours de l'executor.
#[derive(Clone, Copy, PartialEq)]
enum CueState {
    Past,
    Current,
    Next,
    Later,
}

/// Petite étiquette en capitales : « EN COURS », « SUIVANTE ».
fn tag(ui: &mut egui::Ui, text: &str, fill: Color32, stroke: Color32, color: Color32) {
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, stroke))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).size(10.5).color(color).extra_letter_spacing(0.6)).selectable(false));
        });
}

/// Temps facultatif : grisé tant qu'il reprend `base`, « × » pour y revenir.
/// Renvoie `true` si le temps a changé.
pub fn optional_time(ui: &mut egui::Ui, value: &mut Option<f32>, base: f32, help: String) -> bool {
    let mut changed = false;
    ui.scope(|ui| {
        theme::menu_fields(ui);
        if value.is_none() {
            ui.visuals_mut().widgets.inactive.fg_stroke.color = theme::DEFAULT;
        }
        let mut seconds = value.unwrap_or(base);
        let field = egui::DragValue::new(&mut seconds).range(0.0..=3600.0).speed(0.1).max_decimals(2).suffix(" s");
        if ui.add_sized([62.0, 22.0], field).on_hover_text(help).changed() {
            *value = Some(seconds);
            changed = true;
        }
    });
    let reset = egui::Button::new(RichText::new("×").color(theme::MUTED)).frame(false);
    if value.is_some() && ui.add(reset).on_hover_text("Reprendre le temps de la cue").clicked() {
        *value = None;
        changed = true;
    }
    changed
}

/// Familles des paramètres enregistrés dans une cue, dans l'ordre des presets.
fn cue_families(console: &Console, cue: &Cue) -> Vec<FeatureGroup> {
    let families: BTreeSet<FeatureGroup> = cue
        .values
        .iter()
        .filter_map(|(fixture, params)| Some((console.show.patch.get(*fixture)?, params)))
        .flat_map(|(fixture, params)| {
            params.keys().filter_map(|name| {
                fixture.mode().parameters.iter().find(|p| p.name == *name).map(|p| p.attribute.group())
            })
        })
        .collect();
    families.into_iter().collect()
}

/// Résumé des temps propres d'une cue : « Position 4 s · Couleur 0 s +1 ».
fn family_times_summary(cue: &Cue) -> String {
    cue.family_times
        .iter()
        .map(|(family, t)| {
            let (fade, delay) = t.or((cue.fade, cue.delay));
            let delay = if delay > 0.0 { format!(" +{delay}") } else { String::new() };
            format!("{} {fade} s{delay}", family.label())
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Oublie la saisie en cours du menu d'une cue, à sa fermeture.
fn forget_cue_menu(ctx: &egui::Context, number: CueNumber) {
    ctx.data_mut(|d| {
        d.remove::<String>(egui::Id::unique(("rename-cue", number)));
        d.remove::<bool>(egui::Id::unique(("rename-cue-focused", number)));
        d.remove::<String>(egui::Id::unique(("cue-command", number)));
        d.remove::<String>(egui::Id::unique(("cue-timecode", number)));
        d.remove::<String>(egui::Id::unique(("cue-copy-to", number)));
    });
}

/// « Copier vers » et « Déplacer vers » : numéro d'arrivée, et la protection des cues
/// qui suivent (Copy / Move Cue, sans ou avec Tracking).
fn copy_move_cue(ui: &mut egui::Ui, console: &mut Console, number: CueNumber) -> Action {
    let mut action = None;
    let to_id = egui::Id::unique(("cue-copy-to", number));
    let keep_id = egui::Id::unique("cue-copy-keep");
    let mut to = ui.data_mut(|d| d.get_temp::<String>(to_id)).unwrap_or_default();
    let mut keep = ui.data_mut(|d| d.get_temp::<bool>(keep_id)).unwrap_or(true);
    ui.horizontal(|ui| {
        let label = ui.label("Vers la cue");
        let edit = egui::TextEdit::singleline(&mut to).hint_text("5").font(egui::TextStyle::Monospace).desired_width(60.0);
        ui.add(edit).labelled_by(label.id).on_hover_text("Numéro libre où copier ou déplacer la cue : 5, 2.5…");
        let target = to.trim().replace(',', ".").parse::<CueNumber>().ok();
        let copy = ui.add_enabled(target.is_some(), egui::Button::new("Copier"));
        let moved = ui.add_enabled(target.is_some(), egui::Button::new("Déplacer"));
        if let Some(target) = target {
            if copy.on_hover_text(format!("Copy Cue {number} At {target}")).clicked() {
                action = Some(console.copy_cue(number, target, keep));
            }
            if moved.on_hover_text(format!("Move Cue {number} At {target}")).clicked() {
                action = Some(console.move_cue(number, target, keep));
            }
        }
    });
    ui.checkbox(&mut keep, "Garder l'aspect des cues qui suivent").on_hover_text(
        "Coché : les cues suivantes ne changent pas (les valeurs qu'elles voyaient y sont écrites). Décoché : la nouvelle cue se propage (Tracking)",
    );
    ui.data_mut(|d| {
        d.insert_temp(to_id, to);
        d.insert_temp(keep_id, keep);
    });
    action
}

/// Menu du clic droit d'une cue : renommer, temps par famille.
/// « Charger dans le programmer » : les valeurs propres de la cue ou son état suivi entrent
/// dans le programmer (le blind, s'il est actif), comme `At Cue 5` ; `Update` les réécrira.
pub fn load_cue_buttons(ui: &mut egui::Ui, console: &mut Console, executor: u32, number: CueNumber) -> Action {
    let mut action = None;
    let into = if console.blind() { "le programmer blind" } else { "le programmer" };
    ui.horizontal(|ui| {
        ui.label(format!("Charger dans {into}"));
        let help = format!("Ce que la cue {number} change elle-même (At Cue {number}) ; Update réécrit la cue");
        if ui.button("Valeurs propres").on_hover_text(help).clicked() {
            action = Some(console.load_cue(Some(executor), number, false, None));
            ui.close();
        }
        let help = format!("Tout ce que tient la cue {number}, valeurs suivies comprises (At Cue {number} Tracking)");
        if ui.button("État suivi").on_hover_text(help).clicked() {
            action = Some(console.load_cue(Some(executor), number, true, None));
            ui.close();
        }
    });
    action
}

fn cue_menu(ui: &mut egui::Ui, console: &mut Console, number: CueNumber, cue: &Cue) -> Action {
    theme::menu_fields(ui);
    let id = egui::Id::unique(("rename-cue", number));
    let focus_id = egui::Id::unique(("rename-cue-focused", number));
    // Le texte en cours de saisie est gardé tant que le menu est ouvert.
    let mut text = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| cue.name.clone());
    let mut action = None;
    let mut renamed = false;
    ui.horizontal(|ui| {
        let label = ui.label("Nom");
        let edit = ui.add(egui::TextEdit::singleline(&mut text).desired_width(150.0)).labelled_by(label.id);
        // Le champ prend la main à l'ouverture du menu seulement : les temps restent éditables.
        if ui.data_mut(|d| d.get_temp::<bool>(focus_id)).is_none() {
            edit.request_focus();
            ui.data_mut(|d| d.insert_temp(focus_id, true));
        }
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.button("Renommer").on_hover_text(format!("Renommer la cue {number}")).clicked() || enter {
            action = Some(console.label_cue(number, text.trim().to_string()));
            renamed = true;
        }
    });
    let executor = console.selected_executor();
    if let Some(a) = load_cue_buttons(ui, console, executor, number) {
        action = Some(a);
    }
    if let Some(a) = copy_move_cue(ui, console, number) {
        action = Some(a);
    }
    // Commande jouée au départ de la cue : OSC vers Reaper, macro, autre executor…
    let command_id = egui::Id::unique(("cue-command", number));
    let mut command = ui.data_mut(|d| d.get_temp::<String>(command_id)).unwrap_or_else(|| cue.command.clone());
    ui.horizontal(|ui| {
        let label = ui.label("Au départ");
        let edit = egui::TextEdit::singleline(&mut command)
            .hint_text("Osc \"Reaper\" \"/play\"")
            .font(egui::TextStyle::Monospace)
            .desired_width(220.0);
        let help = "Jouée quand la cue part : Osc \"Reaper\" \"/marker\" 3, Macro 2, Go Executor 5… Plusieurs : séparées par « ; »";
        let edit = ui.add(edit).labelled_by(label.id).on_hover_text(help);
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (ui.button("Valider").on_hover_text(format!("Commande de la cue {number}")).clicked() || enter) && command.trim() != cue.command {
            action = Some(console.set_cue_command(number, &command));
        }
    });
    ui.data_mut(|d| d.insert_temp(command_id, command));
    // Départ au timecode (MTC reçu dans la fenêtre MIDI).
    let tc_id = egui::Id::unique(("cue-timecode", number));
    let mut tc_text = ui
        .data_mut(|d| d.get_temp::<String>(tc_id))
        .unwrap_or_else(|| cue.timecode.map(folie_show::format_timecode).unwrap_or_default());
    ui.horizontal(|ui| {
        let label = ui.label("Timecode");
        let edit = egui::TextEdit::singleline(&mut tc_text).hint_text("0:01:23.40").font(egui::TextStyle::Monospace).desired_width(110.0);
        let help = "La cue part quand le temps suivi par la séquence (timecode MIDI ou lecture d'un son, voir « Suit » en haut de la fenêtre) passe ce temps : h:mm:ss.cc, mm:ss ou secondes. Vide : pas de départ au temps";
        let edit = ui.add(edit).labelled_by(label.id).on_hover_text(help);
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.button("Valider").on_hover_text(format!("Timecode de la cue {number}")).clicked() || enter {
            let text = tc_text.trim();
            action = Some(if text.is_empty() {
                console.set_cue_timecode(number, None)
            } else {
                match folie_show::parse_timecode(text) {
                    Some(t) => console.set_cue_timecode(number, Some(t)),
                    None => Err(folie_control::CommandError::from(folie_control::command::SyntaxError(format!(
                        "timecode « {text} » illisible : h:mm:ss.cc, mm:ss ou secondes"
                    )))),
                }
            });
        }
        if let Some(now) = console.selected_sequence_time()
            && ui.button("Maintenant").on_hover_text("Prend le temps suivi par la séquence à l'instant (timecode reçu ou lecture du son)").clicked()
        {
            tc_text = folie_show::format_timecode(now);
            action = Some(console.set_cue_timecode(number, Some(now)));
        }
    });
    ui.data_mut(|d| d.insert_temp(tc_id, tc_text));
    ui.horizontal(|ui| {
        let help = "Écrit en dur dans la cue les valeurs qu'elle suit : changer une cue précédente ne la modifie plus";
        if ui.button("Bloquer").on_hover_text(help).clicked() {
            action = Some(console.block_cue(number));
        }
        let help = "Retire de la cue les valeurs identiques à celles qu'elle suivrait";
        if ui.button("Débloquer").on_hover_text(help).clicked() {
            action = Some(console.unblock_cue(number));
        }
    });
    // Effets actifs dans la cue : un effet suivi peut s'arrêter ici, sans les autres.
    let effects = console.cue_effects(number).unwrap_or_default();
    if !effects.is_empty() {
        ui.separator();
        theme::section(ui, "Effets");
        egui::Grid::new(("cue-effects", number)).num_columns(3).spacing([10.0, 4.0]).show(ui, |ui| {
            for effect in &effects {
                let name = RichText::new(&effect.name).color(if effect.stopped { theme::MUTED } else { theme::EFFECT });
                ui.add(egui::Label::new(if effect.stopped { name.strikethrough() } else { name }).selectable(false));
                let status = if effect.here {
                    "lancé ici".to_string()
                } else if effect.stopped {
                    "arrêté ici".to_string()
                } else {
                    format!("suivi depuis la cue {}", effect.origin)
                };
                ui.add(egui::Label::new(RichText::new(status).size(11.5).color(theme::MUTED)).selectable(false));
                if effect.here {
                    ui.label("");
                } else {
                    let (text, help) = if effect.stopped {
                        ("Reprendre", format!("« {} » continue dans la cue {number}", effect.name))
                    } else {
                        ("Arrêter ici", format!("Arrêter « {} » dans la cue {number}, sans les autres effets", effect.name))
                    };
                    if ui.button(text).on_hover_text(help).clicked() {
                        action = Some(console.set_effect_stopped(number, effect.origin, effect.index, !effect.stopped));
                    }
                }
                ui.end_row();
            }
        });
    }
    let families = cue_families(console, cue);
    if !families.is_empty() {
        ui.separator();
        theme::section(ui, "Temps par famille");
        egui::Grid::new(("family-times", number)).num_columns(3).spacing([10.0, 4.0]).show(ui, |ui| {
            let head = |text: &str| egui::Label::new(RichText::new(text).size(11.5).color(theme::MUTED)).selectable(false);
            ui.add(head("Famille"));
            ui.add(head("Fondu"));
            ui.add(head("Délai"));
            ui.end_row();
            for family in families {
                let mut timing = cue.family_times.get(&family).copied().unwrap_or_default();
                ui.add(egui::Label::new(family.label()).selectable(false));
                let mut changed = false;
                ui.horizontal(|ui| {
                    let help = format!("Fondu de {}, cue {number}", family.label());
                    changed |= optional_time(ui, &mut timing.fade, cue.fade, help);
                });
                ui.horizontal(|ui| {
                    let help = format!("Délai de {}, cue {number}", family.label());
                    changed |= optional_time(ui, &mut timing.delay, cue.delay, help);
                });
                if changed {
                    action = Some(console.set_family_times(number, family, timing));
                }
                ui.end_row();
            }
        });
        let help = "Glissez un champ, ou cliquez-le pour taper un temps. En gris : temps de la cue.";
        ui.add(egui::Label::new(RichText::new(help).size(11.0).color(theme::MUTED)).selectable(false));
    }
    if renamed {
        forget_cue_menu(ui.ctx(), number);
        ui.close();
    } else {
        ui.data_mut(|d| d.insert_temp(id, text));
    }
    action
}

/// Une ligne de la liste : numéro (Goto, ou compléter quand Store est armé),
/// nom et contenu, puis fondu, délai et suppression. Clic droit : renommer.
fn cue_row(
    ui: &mut egui::Ui,
    console: &mut Console,
    number: CueNumber,
    cue: &Cue,
    state: CueState,
    auto: Option<f32>,
    store_armed: &mut bool,
) -> Action {
    let mut action = None;
    let (fill, stroke) = match state {
        CueState::Current => (theme::EXECUTOR.gamma_multiply(0.12), theme::EXECUTOR.gamma_multiply(0.55)),
        CueState::Next => (Color32::TRANSPARENT, theme::LINE),
        _ => (Color32::TRANSPARENT, Color32::TRANSPARENT),
    };
    let text_color = if state == CueState::Past { theme::MUTED } else { theme::TEXT };
    // Le fond de la ligne est enregistré avant son contenu : les contrôles gardent leurs clics.
    let row = ui.scope_builder(egui::UiBuilder::new().id_salt(("cue-row", number)).sense(egui::Sense::click()), |ui| {
        egui::Frame::new()
            .fill(fill)
            .stroke(egui::Stroke::new(1.0, stroke))
            .corner_radius(theme::RADIUS)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                // Champs de temps discrets : fond de la ligne, texte atténué hors cue en cours.
                let widgets = &mut ui.visuals_mut().widgets;
                widgets.inactive.weak_bg_fill = theme::SURFACE_1;
                widgets.inactive.fg_stroke.color = if state == CueState::Current { theme::TEXT } else { theme::MUTED };
                ui.horizontal(|ui| {
                    let (number_fill, number_color) = match state {
                        CueState::Current => (theme::EXECUTOR, Color32::from_rgb(42, 26, 4)),
                        CueState::Past => (theme::SURFACE_1, theme::MUTED),
                        _ => (theme::SURFACE_2, theme::TEXT),
                    };
                    let number_stroke = if *store_armed {
                        egui::Stroke::new(2.0, theme::DANGER)
                    } else {
                        egui::Stroke::new(1.0, if state == CueState::Current { theme::EXECUTOR } else { theme::LINE })
                    };
                    let button = egui::Button::new(RichText::new(number.to_string()).monospace().size(13.0).color(number_color))
                        .fill(number_fill)
                        .stroke(number_stroke)
                        .selected(state == CueState::Current)
                        .min_size(egui::vec2(52.0, 26.0));
                    let help = if *store_armed { "Compléter cette cue avec le programmer" } else { "Aller à cette cue" };
                    if ui.add(button).on_hover_text(help).clicked() {
                        action = Some(if *store_armed {
                            *store_armed = false;
                            console.store_cue(Some(number), None, None)
                        } else {
                            console.goto(number)
                        });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let delete = egui::Button::new(RichText::new("×").size(15.0).color(theme::MUTED)).frame(false);
                        if ui.add(delete).on_hover_text(format!("Supprimer la cue {number}")).clicked() {
                            action = Some(console.delete_cue(number));
                        }
                        let (mut fade, mut delay) = (cue.fade, cue.delay);
                        fn time(value: &mut f32) -> egui::DragValue<'_> {
                            egui::DragValue::new(value).range(0.0..=3600.0).speed(0.1).max_decimals(2).suffix(" s")
                        }
                        ui.add_sized([62.0, 22.0], time(&mut delay)).on_hover_text(format!("Délai de la cue {number}"));
                        ui.add_sized([62.0, 22.0], time(&mut fade)).on_hover_text(format!("Fondu de la cue {number}"));
                        if fade != cue.fade || delay != cue.delay {
                            action = Some(console.set_cue_times(number, fade, delay));
                        }
                        if let Some(a) = trigger_field(ui, console, number, cue.trigger) {
                            action = Some(a);
                        }
                        let layout = egui::Layout::top_down(egui::Align::Min);
                        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 34.0), layout, |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let name = if cue.name.is_empty() { RichText::new("sans nom").italics().color(theme::MUTED) } else {
                                    let name = RichText::new(&cue.name).color(text_color);
                                    if state == CueState::Current { name.family(theme::medium()) } else { name }
                                };
                                ui.add(egui::Label::new(name).truncate().selectable(false));
                                match state {
                                    CueState::Current => tag(ui, "EN COURS", theme::EXECUTOR, theme::EXECUTOR, Color32::from_rgb(42, 26, 4)),
                                    CueState::Next => match auto {
                                        Some(left) => {
                                            let text = format!("DANS {left:.1} S");
                                            tag(ui, &text, theme::GO.gamma_multiply(0.15), theme::GO, theme::GO);
                                        }
                                        None => tag(ui, "SUIVANTE", Color32::TRANSPARENT, theme::MUTED, theme::MUTED),
                                    },
                                    _ => {}
                                }
                                // Commande jouée au départ : « CMD », la commande au survol.
                                if !cue.command.is_empty() {
                                    let text = RichText::new("CMD").size(10.5).color(theme::SELECTION);
                                    let chip = egui::Button::new(text).stroke(egui::Stroke::new(1.0, theme::SELECTION)).fill(Color32::TRANSPARENT).small();
                                    ui.add(chip).on_hover_text(format!("Au départ de la cue : {}", cue.command));
                                }
                                // Départ au timecode : « TC 0:01:23.40 ».
                                if let Some(t) = cue.timecode {
                                    let text = RichText::new(format!("TC {}", folie_show::format_timecode(t))).size(10.5).monospace().color(theme::INFO);
                                    let chip = egui::Button::new(text).stroke(egui::Stroke::new(1.0, theme::INFO)).fill(Color32::TRANSPARENT).small();
                                    ui.add(chip).on_hover_text("La cue part quand le timecode reçu passe ce temps");
                                }
                                // Temps propres par famille, en bleu : « Position 4 s ».
                                if !cue.family_times.is_empty() {
                                    let summary = family_times_summary(cue);
                                    let text = RichText::new(summary).size(11.0).color(theme::INFO);
                                    ui.add(egui::Label::new(text).truncate().selectable(false));
                                }
                            });
                            ui.add(egui::Label::new(RichText::new(cue_contents(cue)).size(11.5).color(theme::MUTED)).truncate().selectable(false));
                        });
                    });
                });
            });
    });
    // Le menu reste ouvert pendant qu'on règle les temps ; un clic à côté le ferme.
    let menu = egui::Popup::context_menu(&row.response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let open = menu.show(|ui| {
        if let Some(a) = cue_menu(ui, console, number, cue) {
            action = Some(a);
        }
    });
    if open.is_none() {
        forget_cue_menu(ui.ctx(), number);
    }
    action
}

/// Largeur du champ « départ » d'une cue.
const TRIGGER_WIDTH: f32 = 74.0;

/// Départ d'une cue (Go, Follow, Wait) : un bouton qui ouvre le choix.
fn trigger_field(ui: &mut egui::Ui, console: &mut Console, number: CueNumber, trigger: CueTrigger) -> Action {
    let color = if trigger.is_auto() { theme::GO } else { theme::MUTED };
    let button = egui::Button::new(RichText::new(trigger.label()).size(12.0).color(color))
        .stroke(egui::Stroke::new(1.0, if trigger.is_auto() { theme::GO.gamma_multiply(0.6) } else { theme::LINE }))
        .fill(Color32::TRANSPARENT);
    let response = ui.add_sized([TRIGGER_WIDTH, 22.0], button).on_hover_text(format!(
        "Départ de la cue {number} : Go (attend un Go), Follow (à la fin de la précédente) ou Wait (quelques secondes après le départ de la précédente)"
    ));
    let mut action = None;
    egui::Popup::menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        theme::menu_fields(ui);
        ui.label(RichText::new(format!("Départ de la cue {number}")).color(theme::MUTED));
        let mut chosen = trigger;
        ui.radio_value(&mut chosen, CueTrigger::Go, "Go : attend un Go");
        ui.radio_value(&mut chosen, CueTrigger::Follow, "Follow : à la fin de la précédente");
        let waiting = matches!(trigger, CueTrigger::Wait(_));
        ui.horizontal(|ui| {
            let mut seconds = if let CueTrigger::Wait(s) = trigger { s } else { 2.0 };
            if ui.radio(waiting, "Wait :").clicked() && !waiting {
                chosen = CueTrigger::Wait(seconds);
            }
            let field = egui::DragValue::new(&mut seconds).range(0.0..=3600.0).speed(0.1).max_decimals(2).suffix(" s");
            if ui.add_enabled(waiting, field).on_hover_text("Secondes après le départ de la précédente").changed() {
                chosen = CueTrigger::Wait(seconds);
            }
        });
        if chosen != trigger {
            action = Some(console.set_cue_trigger(number, chosen));
        }
    });
    action
}

/// « EXECUTOR [3] » : choix de l'executor sélectionné parmi les places de la page courante.
pub fn executor_field(ui: &mut egui::Ui, console: &mut Console) -> Action {
    let mut action = None;
    let executor = console.selected_executor();
    let label = ui.label(RichText::new("EXECUTOR").size(11.0).color(theme::MUTED).extra_letter_spacing(0.8));
    // On choisit une place de la page courante ; le champ affiche le nom de l'executor (« 2.3 »).
    let slot = executor_place(executor).1;
    let labels: Vec<String> = (1..=SLOTS_PER_PAGE)
        .map(|n| executor_label(if n == slot { executor } else { console.executor_at(n) }))
        .collect();
    let mut selected = slot;
    let field = egui::DragValue::new(&mut selected)
        .range(1..=SLOTS_PER_PAGE)
        .custom_formatter(move |n, _| labels[(n as usize).clamp(1, labels.len()) - 1].clone())
        .custom_parser(|text| text.rsplit('.').next()?.trim().parse().ok());
    ui.add(field).labelled_by(label.id);
    if selected != slot {
        action = Some(Ok(console.select_executor(console.executor_at(selected))));
    }
    action
}

/// Liste des cues de la séquence de l'executor sélectionné : en-tête en carte,
/// cue en cours en ambre, suivante repérée, passées atténuées.
pub fn cues_window(ui: &mut egui::Ui, console: &mut Console, snapshot: &Snapshot, store_armed: &mut bool) -> Action {
    let mut action = None;
    let executor = console.selected_executor();
    let status = snapshot.executors.get(&executor);
    theme::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            if let Some(a) = executor_field(ui, console) {
                action = Some(a);
            }
            match console.selected_sequence() {
                Some((_, sequence)) => {
                    ui.label(RichText::new(&sequence.name).family(theme::medium()).size(15.0));
                    let count = sequence.cues.len();
                    let follows = folie_control::timecode::TimeSource::of(sequence);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.checkbox(&mut console.cue_only, "Cue only").on_hover_text(
                            "Coché : Store Cue et Update ne changent pas les cues suivantes (elles gardent ce qu'elles voyaient)",
                        );
                        let text = format!("{count} cue{}", if count > 1 { "s" } else { "" });
                        ui.label(RichText::new(text).size(12.0).color(theme::MUTED));
                        // Temps suivi par les cues à temps TC : timecode MIDI, lecture d'un son
                        // ou projection d'un clip.
                        use folie_control::timecode::TimeSource;
                        let label_of = |source: TimeSource| match source {
                            TimeSource::Mtc => "timecode MIDI".to_string(),
                            TimeSource::Sound(n) => match console.show.sounds.get(&n) {
                                Some(s) if !s.name.is_empty() => format!("son {n} « {} »", s.name),
                                _ => format!("son {n}"),
                            },
                            TimeSource::Video(n) => match console.show.videos.get(&n) {
                                Some(v) if !v.name.is_empty() => format!("clip {n} « {} »", v.name),
                                _ => format!("clip {n}"),
                            },
                        };
                        let mut chosen = follows;
                        let combo = egui::ComboBox::from_id_salt("sequence_follows")
                            .width(170.0)
                            .selected_text(label_of(follows))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut chosen, TimeSource::Mtc, label_of(TimeSource::Mtc));
                                for n in console.show.sounds.keys() {
                                    ui.selectable_value(&mut chosen, TimeSource::Sound(*n), label_of(TimeSource::Sound(*n)));
                                }
                                // Une photo ne joue rien : pas de temps à suivre.
                                for (n, _) in console.show.videos.iter().filter(|(_, v)| !v.is_photo()) {
                                    ui.selectable_value(&mut chosen, TimeSource::Video(*n), label_of(TimeSource::Video(*n)));
                                }
                            })
                            .response;
                        let label = ui.label(RichText::new("Suit").size(12.0).color(theme::MUTED));
                        combo.labelled_by(label.id).on_hover_text("Les cues qui ont un temps TC partent quand ce temps le passe");
                        if chosen != follows {
                            action = Some(console.set_sequence_follows(chosen));
                        }
                    });
                }
                None => {
                    ui.label(RichText::new("aucune séquence").color(theme::MUTED));
                }
            }
        });
        ui.add_space(2.0);
        transition_bar(ui, status, ui.available_width());
    });
    if *store_armed {
        egui::Frame::new()
            .fill(ARMED.gamma_multiply(0.14))
            .stroke(egui::Stroke::new(1.0, ARMED))
            .corner_radius(theme::RADIUS)
            .inner_margin(egui::Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.colored_label(Color32::from_rgb(255, 138, 132), "Store armé : cliquez un numéro pour compléter cette cue");
            });
    }

    let Some((_, sequence)) = console.selected_sequence() else {
        ui.add_space(4.0);
        ui.label("Aucune cue. Réglez des valeurs puis tapez « Store Cue », ou :");
        ui.monospace("Fixture 1 Thru 4 At 100   puis   Store Cue 1 \"Entrée\"");
        return action;
    };
    let current = status.and_then(|s| s.cue);
    let next = current.map_or(0, |c| c + 1);
    let cues: Vec<(CueNumber, Cue)> = sequence.cues.iter().map(|(n, c)| (*n, c.clone())).collect();

    ui.horizontal(|ui| {
        theme::section(ui, "Cues");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Au-dessus des champs de temps de chaque ligne (marges et touche × comprises).
            let head = |text: &str| egui::Label::new(RichText::new(text).size(11.0).color(theme::MUTED));
            ui.add_space(30.0);
            ui.add_sized([62.0, 14.0], head("délai"));
            ui.add_sized([62.0, 14.0], head("fondu"));
            ui.add_sized([TRIGGER_WIDTH, 14.0], head("départ"));
            ui.add_space(12.0);
            ui.label(RichText::new("Clic droit : nom, temps, charger").size(11.0).color(theme::MUTED));
        });
    });
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        for (index, (number, cue)) in cues.iter().enumerate() {
            let state = match current {
                Some(c) if index < c => CueState::Past,
                Some(c) if index == c => CueState::Current,
                _ if index == next => CueState::Next,
                _ => CueState::Later,
            };
            let auto = status.and_then(|s| s.auto_next).filter(|(n, _)| *n == index).map(|(_, left)| left);
            if let Some(a) = cue_row(ui, console, *number, cue, state, auto, store_armed) {
                action = Some(a);
            }
        }
    });
    action
}

/// Page affichée : ‹ PAGE [n] nom ›. Changer de page n'éteint rien.
fn page_selector(ui: &mut egui::Ui, console: &mut Console) -> Action {
    let mut action = None;
    let page = console.page();
    if ui.add_enabled(page > 1, egui::Button::new("‹")).on_hover_text("Page précédente (Page -)").clicked() {
        action = Some(Ok(console.set_page(page - 1)));
    }
    let label = ui.label(RichText::new("PAGE").size(11.0).color(theme::MUTED).extra_letter_spacing(0.8));
    let mut number = page;
    ui.add(egui::DragValue::new(&mut number).range(1..=MAX_PAGE)).labelled_by(label.id);
    if number != page {
        action = Some(Ok(console.set_page(number)));
    }
    // Nom de la page : enregistré quand on quitte le champ.
    let id = egui::Id::unique(("page-name", page));
    let mut name = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| console.page_name(page).to_string());
    let edit = egui::TextEdit::singleline(&mut name).hint_text("Nom de la page").desired_width(120.0);
    let response = ui.add(edit).on_hover_text("Nom de la page");
    if response.lost_focus() {
        if name.trim() != console.page_name(page) {
            action = Some(Ok(console.rename_page(page, name)));
        }
        ui.data_mut(|d| d.remove::<String>(id));
    } else if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, name));
    }
    if ui.add_enabled(page < MAX_PAGE, egui::Button::new("›")).on_hover_text("Page suivante (Page +)").clicked() {
        action = Some(Ok(console.set_page(page + 1)));
    }
    action
}

/// GO principal : Go et Back de l'executor sélectionné (Espace au clavier), avec son
/// numéro en jaune pour savoir ce que la touche va lancer. Se lit dans l'ordre de la
/// mise en page : « Exec 2 · nom · Back · GO », le GO toujours au bord de fin.
/// `with_name` : le nom de la séquence à côté ; sinon il passe dans l'infobulle.
pub fn main_go(ui: &mut egui::Ui, console: &mut Console, with_name: bool) -> Action {
    #[derive(Clone, Copy)]
    enum Piece {
        Label,
        Name,
        Back,
        Pause,
        Go,
    }
    let executor = console.selected_executor();
    let label = executor_label(executor);
    let name = console
        .executor(executor)
        .map(|(_, s)| s.name.clone())
        .or_else(|| console.executor_macro(executor).map(|(_, m)| m.name.clone()))
        .unwrap_or_else(|| "vide".into());
    let mut pieces = vec![Piece::Label, Piece::Name, Piece::Back, Piece::Pause, Piece::Go];
    let paused = console.engine().snapshot().executors.get(&executor).is_some_and(|s| s.paused);
    if !with_name {
        pieces.remove(1);
    }
    if ui.layout().prefer_right_to_left() {
        pieces.reverse();
    }
    let mut action = None;
    for piece in pieces {
        match piece {
            Piece::Label => {
                let text = RichText::new(format!("Exec {label}")).family(theme::medium()).color(theme::SELECTION);
                ui.label(text).on_hover_text(format!("Executor du GO principal : {label} « {name} »"));
            }
            Piece::Name => {
                ui.label(RichText::new(&name).size(12.0).color(theme::MUTED));
            }
            Piece::Back => {
                let back = theme::icon_only(theme::icon(crate::icons::BACK), "Back").min_size(egui::vec2(34.0, 26.0));
                if ui.add(back).on_hover_text(format!("GO principal : Back executor {label}")).clicked() {
                    action = Some(console.back(Some(executor)));
                }
            }
            Piece::Pause => {
                let button = if paused {
                    let dark = Color32::from_rgb(40, 25, 5);
                    theme::icon_only(theme::icon(crate::icons::PAUSE).color(dark), "Pause").fill(DELAY).min_size(egui::vec2(34.0, 26.0))
                } else {
                    theme::icon_only(theme::icon(crate::icons::PAUSE), "Pause").min_size(egui::vec2(34.0, 26.0))
                };
                let help = if paused {
                    format!("Pause : executor {label} en pause ; clic, P ou GO pour reprendre")
                } else {
                    format!("Pause : figer l'executor {label} (fondu, attente, chenillard, effets) (P)")
                };
                // Un écart du côté de GO : on ne fige pas la scène en visant GO.
                let rtl = ui.layout().prefer_right_to_left();
                if rtl {
                    ui.add_space(10.0);
                }
                if ui.add(button).on_hover_text(help).clicked() {
                    action = Some(console.pause(Some(executor)));
                }
                if !rtl {
                    ui.add_space(10.0);
                }
            }
            Piece::Go => {
                let dark = Color32::from_rgb(10, 40, 30);
                let text = RichText::new("GO").family(theme::medium()).size(15.0).color(dark);
                let go = theme::icon_button(theme::icon(crate::icons::PLAY).color(dark), text).fill(theme::GO).min_size(egui::vec2(82.0, 26.0));
                if ui.add(go).on_hover_text(format!("GO principal : executor {label} (Espace)")).clicked() {
                    action = Some(console.press(executor));
                }
            }
        }
    }
    action
}

/// Position d'un fader qui vient de prendre cette fonction (comme le moteur).
fn function_rest(function: FaderFunction) -> f32 {
    match function {
        FaderFunction::Master => 1.0,
        FaderFunction::Speed => 0.5,
        FaderFunction::Temp | FaderFunction::Crossfade => 0.0,
    }
}

/// Un fader d'executor, sa valeur dessous, et le nom de sa fonction au-dessus si la carte
/// en a plusieurs. Ambre quand l'executor est allumé (violet pour la vitesse), gris sinon.
fn fader_column(
    ui: &mut egui::Ui,
    level: &mut f32,
    function: FaderFunction,
    on: bool,
    assigned: bool,
    caption: Option<&str>,
    size: egui::Vec2,
) -> egui::Response {
    if let Some(caption) = caption {
        ui.label(RichText::new(caption.to_uppercase()).size(10.5).extra_letter_spacing(0.6).color(theme::MUTED));
    }
    let color = match (on, function) {
        (false, _) => theme::DEFAULT,
        (true, FaderFunction::Speed) => theme::EFFECT,
        (true, _) => theme::EXECUTOR,
    };
    let response = theme::fader(ui, level, color, assigned, size);
    let value = if function == FaderFunction::Speed { format!("× {:.2}", *level * 2.0) } else { format!("{:.0} %", *level * 100.0) };
    ui.label(RichText::new(value).monospace().size(12.0).color(if assigned { theme::TEXT } else { theme::MUTED }));
    response
}

/// Aile de 10 executors à fader, puis une rangée de 10 executors à boutons.
/// Les cartes se partagent la largeur et le fader suit la hauteur de la fenêtre.
pub fn executors_window(
    ui: &mut egui::Ui,
    console: &mut Console,
    snapshot: &Snapshot,
    store_armed: &mut bool,
    held: &mut BTreeSet<u32>,
) -> Action {
    const GAP: f32 = 6.0;
    let mut action = None;
    let mut keep = |a: Action| {
        if a.is_some() {
            action = a;
        }
    };
    ui.horizontal(|ui| {
        crate::pools::store_button(ui, store_armed);
        if ui.button("Tout éteindre").on_hover_text("Off sur tous les executors, sauf les protégés (Off All)").clicked() {
            keep(Some(Ok(console.off_all())));
        }
        ui.separator();
        keep(page_selector(ui, console));
        let hint = if *store_armed { "Choisissez l'executor où enregistrer" } else { "Clic droit sur un numéro : mode, options, nom · glisser un numéro : déplacer" };
        ui.add(egui::Label::new(RichText::new(hint).size(12.0).color(theme::MUTED)).truncate());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| keep(main_go(ui, console, true)));
    });
    ui.add_space(4.0);

    // Largeur : 10 cartes et leurs écarts, moins la barre de défilement ; chaque carte
    // ajoute 6 points de marge et 1 de bordure de chaque côté.
    const CARD_CHROME: f32 = 14.0;
    const SCROLLBAR: f32 = 14.0;
    let count = FADER_SLOTS.clone().count() as f32;
    let inner = ((ui.available_width() - SCROLLBAR - GAP * (count - 1.0)) / count - CARD_CHROME).clamp(78.0, 150.0);
    // Hauteur réservée hors fader : en-tête (~118), valeur et touches (~50), marges de carte,
    // puis la rangée d'executors à boutons (~198 avec son titre).
    const RESERVED: f32 = 118.0 + 50.0 + CARD_CHROME + 198.0 + 16.0;
    // Cartes étroites : les touches passent sur deux rangées, dans les deux rangées d'executors.
    let two_rows = if inner < 120.0 { 2.0 * 27.0 } else { 0.0 };
    let fader_height = (ui.available_height() - RESERVED - two_rows).clamp(70.0, 320.0);
    let fader_width = (inner * 0.42).clamp(30.0, 46.0);

    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            // Un executor à plusieurs faders prend les places suivantes.
            let mut covered = 0;
            for slot in FADER_SLOTS {
                if covered > 0 {
                    covered -= 1;
                    continue;
                }
                let executor = console.executor_at(slot);
                let status = snapshot.executors.get(&executor);
                let assigned = console.executor(executor).is_some();
                let state = State::of(console, executor, status);
                let used = state != State::Empty;
                let fixed = console.executor(executor).is_some_and(|(x, _)| x.options.fixed);
                let selected = console.selected_executor() == executor;
                let tag = console.executor(executor).and_then(|(x, _)| x.options.color);
                let mut extras: Vec<FaderFunction> = console.executor(executor).map(|(x, _)| x.options.extras().collect()).unwrap_or_default();
                extras.truncate((FADER_SLOTS.end() - slot) as usize);
                covered = extras.len();
                let span = 1.0 + extras.len() as f32;
                let width = inner * span + (CARD_CHROME + GAP) * (span - 1.0);
                let (_, response) = card(ui, width, state, fixed, selected, tag, |ui| {
                    keep(executor_header(ui, console, executor, status, width));
                    if *store_armed {
                        keep(store_here(ui, console, executor, store_armed, inner));
                    }
                    if !used {
                        empty_body(ui, |ui| {
                            theme::fader(ui, &mut 1.0, theme::EXECUTOR, false, egui::vec2(fader_width, fader_height));
                            ui.label(RichText::new("100 %").monospace().size(12.0));
                            mode_buttons(ui, console, executor, held, inner);
                        });
                        return;
                    }
                    let main = console.executor(executor).map_or(FaderFunction::Master, |(x, _)| x.options.fader);
                    let on = matches!(state, State::On(_));
                    let label = executor_label(executor);
                    if extras.is_empty() {
                        let mut level = status.map_or(1.0, |s| s.level);
                        let response = fader_column(ui, &mut level, main, on, assigned, None, egui::vec2(fader_width, fader_height))
                            .on_hover_text(format!("Fader de l'executor {label}"));
                        if response.changed() {
                            keep(Some(console.set_fader(executor, level * 100.0)));
                        }
                    } else {
                        // Une colonne par fader, chacune sous le nom de sa fonction.
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = CARD_CHROME + GAP;
                            // Le nom de la fonction prend sur la hauteur du fader : les cartes restent alignées.
                            // Large, la carte met ses touches sur une rangée : le fader regagne l'autre.
                            let regained = if inner < 120.0 { 27.0 } else { 0.0 };
                            let fader_height = fader_height + regained;
                            const CAPTION: f32 = 20.0;
                            let column = egui::vec2(inner, fader_height + 40.0);
                            let layout = egui::Layout::top_down(egui::Align::Center);
                            ui.allocate_ui_with_layout(column, layout, |ui| {
                                let mut level = status.map_or(1.0, |s| s.level);
                                let size = egui::vec2(fader_width, fader_height - CAPTION);
                                let response = fader_column(ui, &mut level, main, on, assigned, Some(main.label()), size)
                                    .on_hover_text(format!("Fader {} de l'executor {label}", main.label()));
                                if response.changed() {
                                    keep(Some(console.set_fader(executor, level * 100.0)));
                                }
                            });
                            for (index, function) in extras.iter().enumerate() {
                                ui.allocate_ui_with_layout(column, layout, |ui| {
                                    let mut level = status.map_or(function_rest(*function), |s| s.extra_levels[index]);
                                    let size = egui::vec2(fader_width, fader_height - CAPTION);
                                    let response = fader_column(ui, &mut level, *function, on, assigned, Some(function.label()), size)
                                        .on_hover_text(format!("Fader {} de l'executor {label}", function.label()));
                                    if response.changed() {
                                        keep(Some(console.set_extra_fader(executor, index, level * 100.0)));
                                    }
                                });
                            }
                        });
                    }
                    keep(mode_buttons(ui, console, executor, held, width));
                });
                keep(executor_drop(ui, console, &response, executor));
            }
        });
        ui.add_space(8.0);
        theme::section(ui, "Executors à boutons");
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for slot in BUTTON_SLOTS {
                let executor = console.executor_at(slot);
                let status = snapshot.executors.get(&executor);
                let state = State::of(console, executor, status);
                let used = state != State::Empty;
                let fixed = console.executor(executor).is_some_and(|(x, _)| x.options.fixed);
                let selected = console.selected_executor() == executor;
                let tag = console.executor(executor).and_then(|(x, _)| x.options.color);
                let (_, response) = card(ui, inner, state, fixed, selected, tag, |ui| {
                    keep(executor_header(ui, console, executor, status, inner));
                    if *store_armed {
                        keep(store_here(ui, console, executor, store_armed, inner));
                    } else if !used {
                        empty_body(ui, |ui| {
                            mode_buttons(ui, console, executor, held, inner);
                        });
                    } else {
                        keep(mode_buttons(ui, console, executor, held, inner));
                    }
                });
                keep(executor_drop(ui, console, &response, executor));
            }
        });
    });
    action
}
