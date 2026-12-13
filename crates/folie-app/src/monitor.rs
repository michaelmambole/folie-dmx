use std::collections::BTreeSet;

use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use folie_dmx::{CHANNELS_PER_UNIVERSE, Universe};
use folie_engine::ChannelOverrides;

use crate::app::DisplayMode;
use crate::theme;

const COLUMNS: usize = 32;
const ROWS: usize = CHANNELS_PER_UNIVERSE / COLUMNS;
/// Canal occupé par une fixture : légèrement bleuté pour voir le patch d'un coup d'œil.
pub const PATCHED: Color32 = Color32::from_rgb(38, 48, 61);

/// Ce que montre la grille, en plus des valeurs envoyées.
pub struct Marks<'a> {
    /// `labels[i]` décrit ce que pilote le canal i+1 (fixture et paramètre), s'il est patché.
    pub labels: &'a [Option<String>],
    /// Premier canal de chaque fixture.
    pub starts: &'a BTreeSet<u16>,
    /// Canaux forcés depuis les faders.
    pub overrides: &'a ChannelOverrides,
}

/// Canaux choisis dans la grille : clic, Cmd-clic (Ctrl sous Windows et Linux) pour en
/// ajouter ou retirer un, Maj-clic pour une plage, glisser pour une plage d'un geste.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GridSelection {
    pub channels: BTreeSet<u16>,
    /// Point de départ d'un Maj-clic ou d'un glissé.
    anchor: Option<u16>,
    /// Ce qui était choisi avant le glissé en cours (Cmd enfoncé : le glissé s'y ajoute).
    base: BTreeSet<u16>,
}

impl GridSelection {
    pub fn click(&mut self, channel: u16, modifiers: egui::Modifiers) {
        match self.anchor {
            Some(anchor) if modifiers.shift => {
                if !modifiers.command {
                    self.channels.clear();
                }
                self.channels.extend(range(anchor, channel));
            }
            _ if modifiers.command => {
                if !self.channels.remove(&channel) {
                    self.channels.insert(channel);
                }
                self.anchor = Some(channel);
            }
            _ => {
                self.channels = BTreeSet::from([channel]);
                self.anchor = Some(channel);
            }
        }
    }

    pub fn drag_start(&mut self, channel: u16, add: bool) {
        self.base = if add { std::mem::take(&mut self.channels) } else { BTreeSet::new() };
        self.anchor = Some(channel);
        self.drag_to(channel);
    }

    pub fn drag_to(&mut self, channel: u16) {
        let anchor = self.anchor.unwrap_or(channel);
        self.channels = self.base.iter().copied().chain(range(anchor, channel)).collect();
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// La sélection en commande : `Dmx 1 Thru 12 + 20` (`Dmx 2.1 Thru 2.12` hors univers 1).
    pub fn command(&self, universe: usize) -> String {
        let prefix = if universe == 0 { String::new() } else { format!("{}.", universe + 1) };
        let mut parts: Vec<String> = Vec::new();
        let mut channels = self.channels.iter().copied().peekable();
        while let Some(first) = channels.next() {
            let mut last = first;
            while channels.peek() == Some(&(last + 1)) {
                last = channels.next().unwrap_or(last);
            }
            parts.push(if last == first { format!("{prefix}{first}") } else { format!("{prefix}{first} Thru {prefix}{last}") });
        }
        format!("Dmx {}", parts.join(" + "))
    }
}

fn range(a: u16, b: u16) -> std::ops::RangeInclusive<u16> {
    a.min(b)..=a.max(b)
}

/// Grille des 512 canaux tels qu'ils sortent réellement : le niveau en jauge neutre,
/// les canaux patchés bleutés, un trait au début de chaque fixture, les canaux forcés
/// cerclés de rouge et les canaux choisis en jaune. Met à jour la sélection ; renvoie le
/// canal touché en dernier (les faders s'y placent).
pub fn show(ui: &mut egui::Ui, output: &Universe, marks: &Marks<'_>, display: DisplayMode, selection: &mut GridSelection) -> Option<u16> {
    let available = ui.available_size();
    let cell_w = (available.x / COLUMNS as f32).floor().max(26.0);
    let cell_h = (available.y / ROWS as f32).floor().clamp(22.0, cell_w);
    let size = vec2(cell_w * COLUMNS as f32, cell_h * ROWS as f32);

    // Identifiant fixe : un glissé ne doit pas se perdre si ce qui précède la grille change.
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = ui.interact(rect, ui.scope_id().with("dmx-grid"), Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    let channel_at = |pos: egui::Pos2| -> Option<u16> {
        if !rect.contains(pos) {
            return None;
        }
        let col = ((pos.x - rect.left()) / cell_w) as usize;
        let row = ((pos.y - rect.top()) / cell_h) as usize;
        (col < COLUMNS && row < ROWS).then(|| (row * COLUMNS + col + 1) as u16)
    };

    for (index, &value) in output.as_slice().iter().enumerate() {
        let channel = index as u16 + 1;
        let min = pos2(rect.left() + (index % COLUMNS) as f32 * cell_w, rect.top() + (index / COLUMNS) as f32 * cell_h);
        let cell = Rect::from_min_size(min, vec2(cell_w, cell_h)).shrink(1.0);

        let patched = marks.labels.get(index).is_some_and(Option::is_some);
        painter.rect_filled(cell, 3.0, if patched { PATCHED } else { theme::SURFACE_2 });
        // Jauge : le niveau monte du bas de la case.
        let level = value as f32 / 255.0;
        if value > 0 {
            let top = cell.bottom() - cell.height() * level;
            let gauge = Rect::from_min_max(pos2(cell.left(), top), cell.max);
            painter.rect_filled(gauge, 3.0, theme::TEXT.gamma_multiply(0.55));
        }
        if marks.starts.contains(&channel) {
            let bar = Rect::from_min_size(cell.min, vec2(2.0, cell.height()));
            painter.rect_filled(bar, 1.0, theme::MUTED);
        }
        if marks.overrides.get(index).is_some_and(Option::is_some) {
            painter.rect_stroke(cell, 3.0, Stroke::new(1.0, theme::DANGER), StrokeKind::Inside);
        }
        if selection.channels.contains(&channel) {
            painter.rect_filled(cell, 3.0, theme::SELECTION.gamma_multiply(0.16));
            painter.rect_stroke(cell, 3.0, Stroke::new(2.0, theme::SELECTION), StrokeKind::Inside);
        }

        painter.text(cell.left_top() + vec2(3.0, 1.0), Align2::LEFT_TOP, channel.to_string(), FontId::proportional(8.5), theme::MUTED);
        if value > 0 {
            // Texte sombre quand la jauge passe derrière lui.
            let ink = if level > 0.35 { theme::BG } else { theme::TEXT };
            painter.text(cell.right_bottom() - vec2(3.0, 1.0), Align2::RIGHT_BOTTOM, display.format(value), FontId::monospace(10.5), ink);
        }
    }

    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Grid, true, "Canaux de l'univers 1"));
    let response = match response.hover_pos().and_then(channel_at) {
        Some(channel) => {
            let value = output.get(channel).unwrap_or(0);
            let mut text = format!("Canal {channel} : {value} DMX ({} %)", DisplayMode::Percent.format(value));
            if let Some(Some(label)) = marks.labels.get(channel as usize - 1) {
                text = format!("{text}\n{label}");
            }
            if marks.overrides.get(channel as usize - 1).is_some_and(Option::is_some) {
                text = format!("{text}\nforcé à la main");
            }
            response.on_hover_text(text)
        }
        None => response,
    };

    // Un glissé qui sort de la grille continue sur la case du bord.
    let inside = |pos: egui::Pos2| channel_at(pos.clamp(rect.min, rect.max - vec2(0.5, 0.5)));
    let modifiers = ui.input(|i| i.modifiers);
    if response.clicked() {
        let channel = response.interact_pointer_pos().and_then(channel_at)?;
        selection.click(channel, modifiers);
        return Some(channel);
    }
    if response.drag_started() {
        let origin = ui.input(|i| i.pointer.press_origin()).or(response.interact_pointer_pos())?;
        let channel = inside(origin)?;
        selection.drag_start(channel, modifiers.command);
    }
    if response.dragged() {
        let channel = inside(response.interact_pointer_pos()?)?;
        selection.drag_to(channel);
        return Some(channel);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(s: &GridSelection) -> Vec<u16> {
        s.channels.iter().copied().collect()
    }

    #[test]
    fn clicks_ranges_and_drags() {
        let mut s = GridSelection::default();
        let none = egui::Modifiers::NONE;
        let shift = egui::Modifiers::SHIFT;
        let command = egui::Modifiers::COMMAND;
        s.click(5, none);
        s.click(8, shift);
        assert_eq!(chosen(&s), [5, 6, 7, 8]);
        s.click(6, command);
        s.click(20, command);
        assert_eq!(chosen(&s), [5, 7, 8, 20]);
        // Maj-clic repart de la dernière case touchée ; avec Cmd, s'ajoute.
        s.click(22, shift | command);
        assert_eq!(chosen(&s), [5, 7, 8, 20, 21, 22]);
        assert_eq!(s.command(0), "Dmx 5 + 7 Thru 8 + 20 Thru 22");
        assert_eq!(s.command(1), "Dmx 2.5 + 2.7 Thru 2.8 + 2.20 Thru 2.22");
        // Glisser à l'envers remplace ; avec Cmd, s'ajoute.
        s.drag_start(40, false);
        s.drag_to(37);
        assert_eq!(chosen(&s), [37, 38, 39, 40]);
        s.drag_start(1, true);
        s.drag_to(2);
        assert_eq!(chosen(&s), [1, 2, 37, 38, 39, 40]);
        s.click(3, none);
        assert_eq!(chosen(&s), [3]);
    }
}
