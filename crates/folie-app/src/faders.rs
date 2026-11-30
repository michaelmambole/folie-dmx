use eframe::egui::{self, Color32, RichText, vec2};
use folie_control::next_cue::{NextChannel, NextCue, NextState};
use folie_control::{CommandError, Console, Outcome};
use folie_dmx::{CHANNELS_PER_UNIVERSE, Universe};
use folie_engine::{ChannelOverrides, Command};

use crate::app::DisplayMode;
use crate::theme;

pub const FADERS_PER_PAGE: usize = 16;
const PAGES: usize = CHANNELS_PER_UNIVERSE / FADERS_PER_PAGE;
const FADER_SIZE: egui::Vec2 = egui::vec2(30.0, 150.0);

/// Valeur enregistrée dans la cue suivante.
pub const NEXT_OWN: Color32 = Color32::from_rgb(70, 150, 255);
/// Valeur que la cue suivante tient d'une cue précédente.
pub const NEXT_TRACKED: Color32 = Color32::from_rgb(140, 172, 214);

type Action = Option<Result<Outcome, CommandError>>;

/// Ce que la banque montre de la cue suivante de l'executor sélectionné.
pub struct NextView {
    pub executor: u32,
    /// Index de la cue en cours, `None` si l'executor est éteint.
    pub current: Option<usize>,
}

/// Banque de faders, une page de 16 canaux à la fois, dessinés comme ceux des executors.
/// Un fader affiche la valeur réellement envoyée ; le bouger force le canal (en rouge).
/// Un repère bleu donne la valeur du canal dans la cue suivante. En mode « Cue suivante »,
/// les faders montrent et écrivent cette cue, sans toucher la scène.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    page: &mut usize,
    universe: usize,
    overrides: &ChannelOverrides,
    output: &Universe,
    display: DisplayMode,
    selected: Option<u16>,
    console: &mut Console,
    view: NextView,
) -> Action {
    let mut action = None;
    let mode_id = egui::Id::unique("faders-next-cue-mode");
    let mut editing = ui.data_mut(|d| *d.get_persisted_mut_or_default::<bool>(mode_id));
    let next = console.next_cue(view.executor, view.current, universe);
    let forced: Vec<u16> = (1..=CHANNELS_PER_UNIVERSE as u16).filter(|c| overrides[*c as usize - 1].is_some()).collect();
    ui.horizontal(|ui| {
        theme::section(ui, "Faders");
        if ui.add_enabled(*page > 0, egui::Button::new("‹")).on_hover_text("Page précédente").clicked() {
            *page -= 1;
        }
        ui.label(RichText::new(format!("Page {}", *page + 1)).monospace());
        if ui.add_enabled(*page + 1 < PAGES, egui::Button::new("›")).on_hover_text("Page suivante").clicked() {
            *page += 1;
        }
        let first = *page * FADERS_PER_PAGE + 1;
        ui.label(RichText::new(format!("canaux {first}–{}", first + FADERS_PER_PAGE - 1)).color(theme::MUTED));
        ui.add_space(8.0);

        let text = RichText::new("Cue suivante").color(if editing { Color32::WHITE } else { NEXT_OWN });
        let button = egui::Button::new(text)
            .fill(if editing { NEXT_OWN.gamma_multiply(0.7) } else { theme::SURFACE_2 })
            .stroke(egui::Stroke::new(1.0, NEXT_OWN.gamma_multiply(if editing { 1.0 } else { 0.6 })));
        let help = "Les faders montrent la cue suivante et y écrivent, sans toucher la scène";
        if ui.add(button).on_hover_text(help).clicked() {
            editing = !editing;
        }
        let executor = folie_show::executor_label(view.executor);
        match &next {
            Some(next) => {
                let title = if next.name.is_empty() { format!("Cue {}", next.number) } else { format!("Cue {} « {} »", next.number, next.name) };
                ui.label(RichText::new(title).family(theme::medium()).color(NEXT_OWN));
                ui.label(RichText::new(format!("executor {executor}")).size(11.5).color(theme::MUTED));
            }
            None => {
                let why = if console.executor(view.executor).is_some_and(|(_, s)| !s.cues.is_empty()) {
                    "fin de séquence"
                } else {
                    "aucune cue"
                };
                ui.label(RichText::new(format!("executor {executor} : {why}")).size(11.5).color(theme::MUTED));
            }
        }
        let hint = if editing {
            "Glisser : écrit dans la cue · clic droit : relâcher ou retirer"
        } else {
            "Double-clic : plein ou zéro · clic droit : relâcher"
        };
        ui.label(RichText::new(hint).size(11.5).color(theme::MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if !forced.is_empty() {
                let text = RichText::new(format!("Relâcher les canaux forcés ({})", forced.len()))
                    .color(egui::Color32::from_rgb(255, 138, 132));
                let button = egui::Button::new(text).stroke(egui::Stroke::new(1.0, theme::DANGER));
                if ui.add(button).on_hover_text("Rend tous les canaux forcés au moteur").clicked() {
                    for channel in &forced {
                        console.engine().send(Command::ReleaseChannel { universe, channel: *channel });
                    }
                }
            }
        });
    });
    ui.data_mut(|d| d.insert_persisted(mode_id, editing));
    ui.add_space(6.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let first = *page * FADERS_PER_PAGE + 1;
        for channel in first..first + FADERS_PER_PAGE {
            let channel = channel as u16;
            let size = vec2(FADER_SIZE.x + 8.0, FADER_SIZE.y + 44.0);
            ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Center), |ui| {
                let is_selected = selected == Some(channel);
                let a = if editing {
                    next_fader(ui, console, next.as_ref(), channel, display, is_selected)
                } else {
                    let forced = overrides[channel as usize - 1].is_some();
                    let marker = next.as_ref().and_then(|n| n.channel(channel));
                    fader(ui, console, universe, channel, output, forced, marker, display, is_selected);
                    None
                };
                if a.is_some() {
                    action = a;
                }
            });
        }
    });
    action
}

fn next_color(state: NextState) -> Color32 {
    if state == NextState::Own { NEXT_OWN } else { NEXT_TRACKED }
}

/// « Dimmer (fin) de la fixture 1 ».
fn describe(c: &NextChannel) -> String {
    let byte = match (c.bytes, c.byte) {
        (1, _) => "",
        (_, 0) => " (coarse)",
        _ => " (fin)",
    };
    format!("{}{byte} de la fixture {}", c.parameter, c.fixture)
}

fn channel_label(ui: &mut egui::Ui, channel: u16, forced: bool, is_selected: bool) {
    let color = if forced {
        egui::Color32::from_rgb(255, 138, 132)
    } else if is_selected {
        theme::SELECTION
    } else {
        theme::MUTED
    };
    ui.label(RichText::new(channel.to_string()).monospace().size(12.0).color(color));
}

/// Repère de la cue suivante : un trait bleu en travers du fader, qui déborde un peu.
fn paint_marker(ui: &egui::Ui, rect: egui::Rect, dmx: u8, color: Color32) {
    let y = (rect.bottom() - rect.height() * dmx as f32 / 255.0).clamp(rect.top() + 1.5, rect.bottom() - 1.5);
    let painter = ui.painter();
    painter.hline(rect.left() - 3.0..=rect.right() + 3.0, y, egui::Stroke::new(2.5, color));
    // Flèche à gauche du fader : reste visible quand le curseur recouvre le trait.
    let tip = egui::pos2(rect.left() - 1.0, y);
    let points = vec![tip, tip + vec2(-6.0, -5.0), tip + vec2(-6.0, 5.0)];
    painter.add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
}

#[allow(clippy::too_many_arguments)]
fn fader(
    ui: &mut egui::Ui,
    console: &Console,
    universe: usize,
    channel: u16,
    output: &Universe,
    forced: bool,
    marker: Option<&NextChannel>,
    display: DisplayMode,
    is_selected: bool,
) {
    let engine = console.engine();
    let value = output.get(channel).unwrap_or(0);
    let value_color = if value > 0 { theme::TEXT } else { theme::MUTED };
    ui.label(RichText::new(display.format(value)).monospace().size(12.0).color(value_color));

    let mut level = value as f32 / 255.0;
    let color = if forced { theme::DANGER } else { theme::TEXT };
    let response = theme::fader(ui, &mut level, color, true, vec2(FADER_SIZE.x, FADER_SIZE.y));
    let next = marker.and_then(|m| Some((m, m.dmx()?)));
    if let Some((m, dmx)) = next {
        paint_marker(ui, response.rect, dmx, next_color(m.state));
    }
    let name = format!("Canal {channel}");
    response.widget_info(|| egui::WidgetInfo::slider(true, level as f64 * 100.0, &name));
    let mut help = if forced { format!("{name} : forcé (clic droit pour relâcher)") } else { name };
    if let Some((_, dmx)) = next {
        help = format!("{help} · cue suivante : {}", display.format(dmx));
    }
    let response = response.on_hover_text(help);
    if response.secondary_clicked() {
        engine.send(Command::ReleaseChannel { universe, channel });
    } else if response.double_clicked() {
        engine.set_channel(universe, channel, if value == 255 { 0 } else { 255 });
    } else if response.changed() {
        engine.set_channel(universe, channel, (level * 255.0).round() as u8);
    }
    channel_label(ui, channel, forced, is_selected);
}

/// Fader en mode « Cue suivante » : la valeur du canal dans la cue, bleu vif si elle y est
/// enregistrée, bleu pâle si elle est suivie ; le glisser l'écrit dans la cue.
fn next_fader(
    ui: &mut egui::Ui,
    console: &mut Console,
    next: Option<&NextCue>,
    channel: u16,
    display: DisplayMode,
    is_selected: bool,
) -> Action {
    let name = format!("Canal {channel}");
    let Some((next, c)) = next.and_then(|n| Some((n, n.channel(channel)?.clone()))) else {
        // Non patché (ou pas de cue suivante) : rien à écrire.
        ui.label(RichText::new("–").monospace().size(12.0).color(theme::DEFAULT));
        let mut level = 0.0;
        let response = theme::fader(ui, &mut level, theme::DEFAULT, false, vec2(FADER_SIZE.x, FADER_SIZE.y));
        response.widget_info(|| egui::WidgetInfo::slider(false, 0.0, &name));
        let help = if next.is_some() { format!("{name} non patché : rien à écrire dans la cue") } else { "Pas de cue suivante".into() };
        response.on_hover_text(help);
        channel_label(ui, channel, false, is_selected);
        return None;
    };

    let dmx = c.dmx();
    let color = next_color(c.state);
    let (text, text_color) = match (c.state, dmx) {
        (NextState::Released, _) => ("rel.".to_string(), theme::DANGER),
        (_, Some(v)) => (display.format(v), color),
        (_, None) => ("–".to_string(), theme::DEFAULT),
    };
    ui.label(RichText::new(text).monospace().size(12.0).color(text_color));

    let mut level = dmx.unwrap_or(0) as f32 / 255.0;
    let response = theme::fader(ui, &mut level, color, true, vec2(FADER_SIZE.x, FADER_SIZE.y));
    let cue = if next.name.is_empty() { format!("cue {}", next.number) } else { format!("cue {} « {} »", next.number, next.name) };
    let status = match c.state {
        NextState::Own => format!("enregistrée dans la {cue}"),
        NextState::Tracked => format!("suivie dans la {cue}"),
        NextState::Released => format!("relâché dans la {cue}"),
        NextState::Empty => format!("pas tenue par la séquence : glisser l'écrit dans la {cue}"),
    };
    response.widget_info(|| egui::WidgetInfo::slider(true, level as f64 * 100.0, &name));
    let response = response.on_hover_text(format!("{name} : {} · {status}", describe(&c)));

    let mut action = None;
    if response.double_clicked() {
        let full = if dmx == Some(255) { 0 } else { 255 };
        action = Some(console.set_next_cue_channel(next, channel, full));
    } else if response.changed() {
        action = Some(console.set_next_cue_channel(next, channel, (level * 255.0).round() as u8));
    }
    let menu = egui::Popup::context_menu(&response).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    menu.show(|ui| {
        ui.label(RichText::new(format!("{} · {cue}", describe(&c))).family(theme::medium()));
        if ui.button("Relâcher ici").on_hover_text(format!("Relâcher {} dans la {cue}", c.parameter)).clicked() {
            action = Some(console.set_cue_value(next.number, c.fixture, &c.parameter, folie_show::CueValue::Release));
            ui.close();
        }
        let own = matches!(c.state, NextState::Own | NextState::Released);
        let text = RichText::new("Retirer de la cue").color(Color32::from_rgb(255, 138, 132));
        let button = egui::Button::new(text).stroke(egui::Stroke::new(1.0, theme::DANGER));
        let help = "La cue ne tient plus ce paramètre : elle reprend la valeur suivie";
        if ui.add_enabled(own, button).on_hover_text(help).on_disabled_hover_text("Pas enregistré dans cette cue").clicked() {
            action = Some(console.remove_cue_value(next.number, c.fixture, &c.parameter));
            ui.close();
        }
    });
    channel_label(ui, channel, false, is_selected);
    action
}
