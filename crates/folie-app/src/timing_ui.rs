//! Frise des temps du Programmer : une piste par cible de la sélection, son délai (le
//! départ) et son fondu (la rampe). Les formes (Fan) et les ailes (Wings), communes avec
//! la ligne de commande, étalent les délais d'un geste ; chaque départ et chaque fin de
//! rampe se glissent à la souris.

use eframe::egui::{self, Color32, RichText, Sense, Stroke, pos2, vec2};
use folie_control::spreading::{MAX_WINGS, Shape};
use folie_control::{CommandError, Console, Outcome};
use folie_fixture::{FeatureGroup, Target};

use crate::theme;

/// Hauteur d'une piste.
const ROW: f32 = 22.0;
/// Largeur de la colonne des noms.
const NAMES: f32 = 150.0;

pub struct TimingView {
    open: bool,
    /// Étalement des délais, en secondes.
    spread: f32,
    /// Fondu donné à toutes les pistes, en secondes.
    fade: f32,
    /// Famille visée ; `None` : tous les paramètres.
    family: Option<FeatureGroup>,
    /// Durée affichée par la frise : figée pendant un glissé.
    scale: f32,
}

impl Default for TimingView {
    fn default() -> Self {
        Self {
            open: false,
            spread: 1.0,
            fade: 1.0,
            family: Some(FeatureGroup::Dimmer),
            scale: 4.0,
        }
    }
}

impl TimingView {
    /// La section Temps. `families` : celles de la sélection, dans l'ordre du Programmer.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        console: &mut Console,
        families: &[FeatureGroup],
    ) -> Option<Result<Outcome, CommandError>> {
        let mut action = None;
        if theme::collapsible_section(ui, "Temps", self.open) {
            self.open = !self.open;
        }
        if !self.open {
            return None;
        }
        // La famille choisie doit exister dans la sélection, sinon on vise tout.
        if self.family.is_some_and(|f| !families.contains(&f)) {
            self.family = families.first().copied();
        }
        let targets: Vec<Target> = console.selection().to_vec();

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(RichText::new("Pour").color(theme::MUTED));
            let current = self.family.map_or("Tous les paramètres", |f| f.label());
            egui::ComboBox::from_id_salt("timing-family")
                .selected_text(current)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.family, None, "Tous les paramètres");
                    for family in families {
                        ui.selectable_value(&mut self.family, Some(*family), family.label());
                    }
                })
                .response
                .labelled_by(label.id);
            ui.add_space(12.0);
            let spreading = console.spreading();
            for shape in Shape::ALL {
                let help = match shape {
                    Shape::Linear => "Délais étalés dans l'ordre de sélection (Fan 1)",
                    Shape::Reverse => "La dernière sélectionnée part la première (Fan 2)",
                    Shape::FromCenter => "Le milieu de la sélection part le premier, les bords à la fin (Fan 3)",
                    Shape::ToCenter => "Les bords partent les premiers, le milieu à la fin (Fan 4)",
                    Shape::Random => "Un ordre au hasard, nouveau tirage à chaque clic (Fan 5)",
                };
                if ui.selectable_label(spreading.shape == shape, shape.label()).on_hover_text(help).clicked() {
                    action = Some(Ok(console.set_spreading(shape, spreading.wings)));
                    self.apply_delays(console, &targets);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let spreading = console.spreading();
            let label = ui.label(RichText::new("Ailes").color(theme::MUTED));
            let help = "La sélection coupée en ailes qui rejouent la forme, une sur deux en miroir (Wings 2) ; vaut aussi pour At 0 Thru 100";
            for wings in 1..=MAX_WINGS.min(4) {
                let text = if wings == 1 { "Aucune".to_string() } else { wings.to_string() };
                let response = ui.selectable_label(spreading.wings == wings, text).labelled_by(label.id).on_hover_text(help);
                if response.clicked() {
                    action = Some(Ok(console.set_spreading(spreading.shape, wings)));
                    self.apply_delays(console, &targets);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().slider_width = 160.0;
            let label = ui.label(RichText::new("Étalement").color(theme::MUTED));
            let spread = ui
                .add(egui::Slider::new(&mut self.spread, 0.0..=10.0).step_by(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id)
                .on_hover_text("Écart entre la première piste qui part et la dernière");
            if spread.changed() {
                self.apply_delays(console, &targets);
            }
            ui.add_space(12.0);
            let label = ui.label(RichText::new("Fondu").color(theme::MUTED));
            let fade = ui
                .add(egui::Slider::new(&mut self.fade, 0.0..=10.0).step_by(0.05).suffix(" s").max_decimals(2))
                .labelled_by(label.id)
                .on_hover_text("Fondu de toutes les pistes");
            if fade.changed() {
                for target in &targets {
                    console.set_times_of(*target, self.family, Some(self.fade), None);
                }
            }
        });

        self.frise(ui, console, &targets);

        ui.horizontal(|ui| {
            let help = "Rejoue la sélection depuis ce qui est sous le programmer, à ces temps, même sans Prog Time";
            if ui.add(theme::icon_button(theme::icon(crate::icons::TRY), RichText::new("Essayer"))).on_hover_text(help).clicked() {
                action = Some(console.replay_times(self.family));
            }
            if ui.add(theme::icon_button(theme::icon(crate::icons::ERASER), RichText::new("Effacer les temps"))).on_hover_text("Retire ces temps du programmer : la cue prendra son fondu").clicked() {
                action = Some(Ok(console.clear_times(self.family)));
            }
            let note = if console.prog_time().on {
                "Prog Time allumé : les changements partent à ces temps"
            } else {
                "Store les enregistre dans la cue"
            };
            ui.label(RichText::new(note).size(11.0).color(theme::MUTED));
        });
        action
    }

    /// Forme ou étalement changés : les délais sont refaits, et le fondu des réglettes
    /// donné à toutes les pistes (ce que montrent les réglettes est ce qui est appliqué).
    fn apply_delays(&mut self, console: &mut Console, targets: &[Target]) {
        for (index, target) in targets.iter().enumerate() {
            let delay = console.spread_part(index, targets.len()) * self.spread;
            console.set_times_of(*target, self.family, Some(self.fade), Some(delay));
        }
    }

    /// Les pistes : pointillé pendant le délai, rampe pendant le fondu, puis la valeur tenue.
    fn frise(&mut self, ui: &mut egui::Ui, console: &mut Console, targets: &[Target]) {
        let times: Vec<(f32, f32)> = targets
            .iter()
            .map(|t| {
                let timing = console.times_of(*t, self.family);
                (timing.delay.unwrap_or(0.0), timing.fade.unwrap_or(0.0))
            })
            .collect();
        let width = ui.available_width().max(NAMES + 120.0);
        let height = targets.len() as f32 * ROW + 18.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let track = egui::Rect::from_min_max(pos2(rect.left() + NAMES, rect.top()), pos2(rect.right() - 8.0, rect.bottom() - 16.0));
        let dragging = ui.ctx().dragged_id().is_some_and(|id| targets.iter().any(|t| id == handle_id(*t, true) || id == handle_id(*t, false)));
        if !dragging {
            let end = times.iter().map(|(d, f)| d + f).fold(0.0, f32::max);
            self.scale = (end * 1.25).ceil().max(2.0);
        }
        let scale = self.scale;
        let x_of = |s: f32| track.left() + s / scale * track.width();
        let s_of = |x: f32| ((x - track.left()) / track.width() * scale).max(0.0);
        let painter = ui.painter_at(rect);

        // Graduations, en secondes.
        let step = if scale > 12.0 { 2.0 } else if scale > 6.0 { 1.0 } else { 0.5 };
        let mut s = 0.0;
        while s <= scale + 0.001 {
            let x = x_of(s);
            painter.line_segment([pos2(x, track.top()), pos2(x, track.bottom())], Stroke::new(1.0, theme::LINE));
            let text = format!("{} s", (s * 10.0).round() / 10.0).replace('.', ",");
            painter.text(pos2(x, rect.bottom() - 2.0), egui::Align2::CENTER_BOTTOM, text, egui::FontId::proportional(10.0), theme::MUTED);
            s += step;
        }

        let held = theme::EXECUTOR;
        for (index, (target, (delay, fade))) in targets.iter().zip(&times).enumerate() {
            let top = track.top() + index as f32 * ROW;
            let middle = top + ROW / 2.0;
            let name = console.show.patch.get(target.fixture).map_or_else(|| target.to_string(), |f| {
                if target.head.is_some() { format!("{} · {target}", f.name) } else { f.name.clone() }
            });
            let names = egui::Rect::from_min_max(pos2(rect.left(), top), pos2(track.left() - 8.0, top + ROW));
            painter.with_clip_rect(names).text(pos2(rect.left(), middle), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(12.0), theme::TEXT);
            let (start, end) = (x_of(*delay), x_of(delay + fade));
            // Délai : pointillé.
            painter.add(egui::Shape::dashed_line(&[pos2(track.left(), middle), pos2(start, middle)], Stroke::new(1.0, theme::MUTED), 3.0, 3.0));
            // Fondu : rampe, puis la valeur tenue.
            let (low, high) = (top + ROW - 4.0, top + 4.0);
            painter.add(egui::Shape::convex_polygon(
                vec![pos2(start, low), pos2(end.max(start + 1.0), high), pos2(end.max(start + 1.0), low)],
                held.gamma_multiply(0.45),
                Stroke::NONE,
            ));
            painter.rect_filled(egui::Rect::from_min_max(pos2(end, high), pos2(track.right(), low)), 3.0, held.gamma_multiply(0.85));

            // Poignées : départ (délai) et fin de rampe (fondu).
            for is_start in [true, false] {
                let x = if is_start { start } else { end };
                let zone = egui::Rect::from_center_size(pos2(x, middle), vec2(12.0, ROW));
                let response = ui.interact(zone, handle_id(*target, is_start), Sense::drag());
                let active = response.hovered() || response.dragged();
                let color = if active { Color32::WHITE } else { theme::TEXT };
                painter.circle(pos2(x, middle), if active { 5.5 } else { 4.0 }, theme::SURFACE_2, Stroke::new(1.5, color));
                let what = if is_start { "Délai" } else { "Fin du fondu" };
                let response = response.on_hover_text(format!("{what} : glisser ({:.2} s)", if is_start { *delay } else { delay + fade }));
                if let Some(pointer) = response.interact_pointer_pos().filter(|_| response.dragged()) {
                    let at = (s_of(pointer.x) * 20.0).round() / 20.0;
                    if is_start {
                        console.set_times_of(*target, self.family, None, Some(at));
                    } else {
                        console.set_times_of(*target, self.family, Some((at - delay).max(0.0)), None);
                    }
                }
            }
        }
    }
}

fn handle_id(target: Target, start: bool) -> egui::Id {
    egui::Id::unique(("timing-handle", target.fixture.0, target.head, start))
}
