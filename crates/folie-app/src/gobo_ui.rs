//! Vignettes de gobos à l'écran : textures créées à la première demande, gardées ensuite
//! (une par image, quelle que soit la fiche qui la porte).

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{self, Color32, Sense, Stroke, vec2};
use folie_fixture::gobo;

use crate::theme;

#[derive(Clone, Default)]
struct Textures(HashMap<u64, Option<egui::TextureHandle>>);

/// Texture d'une vignette ; `None` si l'image est illisible. `light` : la lumière seule
/// (le métal transparent), pour la projeter.
pub fn texture(ctx: &egui::Context, image: &gobo::Image, light: bool) -> Option<egui::TextureHandle> {
    let mut hasher = DefaultHasher::new();
    image.hash(&mut hasher);
    light.hash(&mut hasher);
    let hash = hasher.finish();
    let id = egui::Id::unique("gobo_textures");
    if let Some(texture) = ctx.data(|d| d.get_temp::<Textures>(id).and_then(|t| t.0.get(&hash).cloned())) {
        return texture;
    }
    let texture = gobo::decode(image).map(|(width, height, mut rgba)| {
        if light {
            for pixel in rgba.as_chunks_mut::<4>().0 {
                let level = pixel[0].max(pixel[1]).max(pixel[2]);
                pixel[3] = (u16::from(pixel[3]) * u16::from(level) / 255) as u8;
            }
        }
        let pixels = egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
        ctx.load_texture(format!("gobo-{hash:016x}"), pixels, egui::TextureOptions::LINEAR)
    });
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Textures>(id).0.insert(hash, texture.clone()));
    texture
}

/// Dessine la vignette dans `rect`, cerclée.
pub fn paint(ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect, image: &gobo::Image, tint: Color32) {
    let Some(texture) = texture(ctx, image, false) else { return };
    painter.image(texture.id(), rect, FULL, tint);
    // Le métal est noir : un cercle gris détache la vignette du fond sombre.
    painter.circle_stroke(rect.center(), rect.width() / 2.0, Stroke::new(1.0, theme::DEFAULT));
}

/// Le gobo projeté : la lumière seule, teintée de la couleur du faisceau. `false` si l'image
/// est illisible (le faisceau garde alors son disque plein).
pub fn paint_light(ctx: &egui::Context, painter: &egui::Painter, rect: egui::Rect, image: &gobo::Image, tint: Color32) -> bool {
    let Some(texture) = texture(ctx, image, true) else { return false };
    painter.image(texture.id(), rect, FULL, tint);
    true
}

const FULL: egui::Rect = egui::Rect { min: egui::pos2(0.0, 0.0), max: egui::pos2(1.0, 1.0) };

/// Vignette ronde de `size` points ; au survol, la même en grand.
pub fn thumb(ui: &mut egui::Ui, image: &gobo::Image, size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint(ui.ctx(), ui.painter(), rect, image, Color32::WHITE);
    response.on_hover_ui(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(96.0, 96.0), Sense::hover());
        paint(ui.ctx(), ui.painter(), rect, image, Color32::WHITE);
    })
}
