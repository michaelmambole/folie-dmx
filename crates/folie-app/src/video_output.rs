//! Sortie vidéo : le lecteur de clips, l'écran choisi (le vidéoprojecteur), et ce qu'on y
//! montre : les clips en cours sur du noir, ou une mire pour régler le projecteur.

use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, FontId, Rect, Stroke, pos2, vec2};
use folie_video::{Picture, VideoPlayer};

use crate::screens::{self, Display};
use crate::video_screen::VideoScreen;

/// Plus grande image décodée, quel que soit l'écran.
const MAX_PIXELS: (u32, u32) = (3840, 2160);
/// Les écrans sont relus de temps en temps : un projecteur branché en cours de route apparaît.
const RESCAN: Duration = Duration::from_secs(3);

pub struct VideoOutput {
    pub player: VideoPlayer,
    screen: VideoScreen,
    pictures: Vec<Picture>,
    /// Écran choisi, par son nom ; vide : pas de sortie.
    pub display: String,
    /// Mire à la place des clips.
    pub pattern: bool,
    displays: Vec<Display>,
    scanned: Option<Instant>,
    /// Écrans imposés (tests) : jamais relus.
    fixed: bool,
}

impl VideoOutput {
    pub fn new(display: String) -> Self {
        Self {
            player: VideoPlayer::new((1920, 1080)),
            screen: VideoScreen::default(),
            pictures: Vec::new(),
            display,
            pattern: false,
            displays: Vec::new(),
            scanned: None,
            fixed: false,
        }
    }

    /// Tests : ces écrans-là, sans interroger le système.
    #[cfg(test)]
    pub fn set_displays(&mut self, displays: Vec<Display>) {
        self.displays = displays;
        self.fixed = true;
    }

    /// Écrans branchés, relus toutes les quelques secondes.
    pub fn displays(&mut self) -> &[Display] {
        if !self.fixed && self.scanned.is_none_or(|t| t.elapsed() >= RESCAN) {
            self.displays = screens::named_displays();
            self.scanned = Some(Instant::now());
        }
        &self.displays
    }

    /// L'écran de sortie, s'il est choisi et branché.
    pub fn target(&mut self) -> Option<Display> {
        if self.display.is_empty() {
            return None;
        }
        let name = self.display.clone();
        let display = self.displays().iter().find(|d| d.name == name).cloned()?;
        self.player.set_size((display.pixels.0.min(MAX_PIXELS.0), display.pixels.1.min(MAX_PIXELS.1)));
        Some(display)
    }

    /// Avance les clips jusqu'à maintenant.
    pub fn tick(&mut self, now: Instant) {
        self.pictures = self.player.update(now);
    }

    /// Quelque chose bouge à l'écran : il faut redessiner souvent.
    pub fn moving(&self) -> bool {
        !self.player.is_idle()
    }

    pub fn showing(&self) -> bool {
        !self.pictures.is_empty()
    }

    /// Peint la sortie dans `area` : la mire (avec le nom de l'écran) ou les clips.
    pub fn paint(&mut self, ctx: &egui::Context, painter: &egui::Painter, area: Rect, label: &str) {
        if self.pattern {
            pattern(painter, area, label);
        } else {
            self.screen.paint(ctx, painter, area, &self.pictures);
        }
    }
}

/// Mire de réglage : quadrillage, cercle, diagonales et barres de couleur, pour la mise
/// au point, le cadrage et la déformation (keystone) du projecteur.
pub fn pattern(painter: &egui::Painter, area: Rect, label: &str) {
    painter.rect_filled(area, 0.0, Color32::BLACK);
    let grid = Stroke::new(1.0, Color32::from_gray(110));
    for i in 1..16 {
        let x = area.left() + area.width() * i as f32 / 16.0;
        painter.line_segment([pos2(x, area.top()), pos2(x, area.bottom())], grid);
    }
    for i in 1..9 {
        let y = area.top() + area.height() * i as f32 / 9.0;
        painter.line_segment([pos2(area.left(), y), pos2(area.right(), y)], grid);
    }
    let white = Stroke::new(2.0, Color32::WHITE);
    painter.rect_stroke(area.shrink(1.0), 0.0, white, egui::StrokeKind::Inside);
    painter.line_segment([area.left_top(), area.right_bottom()], grid);
    painter.line_segment([area.right_top(), area.left_bottom()], grid);
    let center = area.center();
    painter.circle_stroke(center, area.height() * 0.42, white);
    painter.line_segment([center - vec2(20.0, 0.0), center + vec2(20.0, 0.0)], white);
    painter.line_segment([center - vec2(0.0, 20.0), center + vec2(0.0, 20.0)], white);
    let colors = [
        Color32::WHITE,
        Color32::from_rgb(255, 255, 0),
        Color32::from_rgb(0, 255, 255),
        Color32::from_rgb(0, 255, 0),
        Color32::from_rgb(255, 0, 255),
        Color32::from_rgb(255, 0, 0),
        Color32::from_rgb(0, 0, 255),
        Color32::from_gray(40),
    ];
    let bar = area.height() / 9.0;
    let width = area.width() * 0.5 / colors.len() as f32;
    let left = center.x - area.width() * 0.25;
    for (i, color) in colors.iter().enumerate() {
        let x = left + width * i as f32;
        painter.rect_filled(Rect::from_min_size(pos2(x, center.y + bar * 1.2), vec2(width, bar)), 0.0, *color);
    }
    let size = (area.height() / 18.0).clamp(10.0, 64.0);
    painter.text(center - vec2(0.0, bar * 1.5), egui::Align2::CENTER_CENTER, label, FontId::proportional(size), Color32::WHITE);
}
