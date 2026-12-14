//! Affichage des clips : les images du lecteur vidéo posées sur du noir, à la taille de la
//! surface sans déformer (bandes noires sur les côtés ou en haut et en bas), chacune avec son
//! opacité pour les fondus. Sert à la sortie plein écran et à l'aperçu.

use std::collections::HashMap;

use eframe::egui::{self, Color32, Rect, TextureHandle, TextureOptions};
use folie_video::Picture;

/// Les textures des clips à l'écran : une par clip, rechargée quand son image change.
#[derive(Default)]
pub struct VideoScreen {
    textures: HashMap<u32, (u64, TextureHandle)>,
}

/// Rectangle de l'image dans `area`, proportions gardées.
pub fn fitted(area: Rect, width: u32, height: u32) -> Rect {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let scale = (area.width() / w).min(area.height() / h);
    Rect::from_center_size(area.center(), egui::vec2(w * scale, h * scale))
}

impl VideoScreen {
    /// Peint `pictures` (de dessous à dessus) dans `area`, sur du noir.
    pub fn paint(&mut self, ctx: &egui::Context, painter: &egui::Painter, area: Rect, pictures: &[Picture]) {
        painter.rect_filled(area, 0.0, Color32::BLACK);
        self.textures.retain(|id, _| pictures.iter().any(|p| p.id == *id));
        for picture in pictures {
            let frame = &picture.frame;
            let size = [frame.width as usize, frame.height as usize];
            let entry = self.textures.entry(picture.id);
            let texture = match entry {
                std::collections::hash_map::Entry::Occupied(mut slot) => {
                    let (serial, texture) = slot.get_mut();
                    if *serial != frame.serial {
                        texture.set(egui::ColorImage::from_rgba_unmultiplied(size, &frame.rgba), TextureOptions::LINEAR);
                        *serial = frame.serial;
                    }
                    texture.id()
                }
                std::collections::hash_map::Entry::Vacant(slot) => {
                    let image = egui::ColorImage::from_rgba_unmultiplied(size, &frame.rgba);
                    let texture = ctx.load_texture(format!("video-{}", picture.id), image, TextureOptions::LINEAR);
                    let id = texture.id();
                    slot.insert((frame.serial, texture));
                    id
                }
            };
            let alpha = (picture.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
            let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(texture, fitted(area, frame.width, frame.height), uv, Color32::from_white_alpha(alpha));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use eframe::egui;
    use egui_kittest::Harness;
    use folie_video::{PlaySettings, VideoPlayer, tools};

    use super::*;

    #[test]
    fn fits_without_distortion() {
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1920.0, 1080.0));
        let square = fitted(area, 100, 100);
        assert_eq!((square.width(), square.height(), square.left()), (1080.0, 1080.0, 420.0));
        let wide = fitted(area, 400, 100);
        assert_eq!((wide.width(), wide.height(), wide.top()), (1920.0, 480.0, 300.0));
    }

    /// Un clip joué s'affiche : mire de test au centre, noir autour, à mi-fondu.
    #[test]
    fn shows_a_playing_clip() {
        let dir = tempfile::tempdir().unwrap();
        let Some(ffmpeg) = tools::tool("ffmpeg") else {
            eprintln!("FFmpeg absent : test vidéo sauté");
            return;
        };
        let path = dir.path().join("mire.mp4");
        let made = tools::command(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=25:duration=2"])
            .args(["-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .unwrap()
            .success();
        assert!(made);
        let info = folie_video::probe(&path).unwrap();
        let mut player = VideoPlayer::new((1280, 720));
        let t0 = Instant::now();
        let now = t0 + Duration::from_millis(1000);
        player.play(1, &path, info, PlaySettings { fade_in: 2.0, ..Default::default() }, t0).unwrap();
        let mut pictures = Vec::new();
        for _ in 0..300 {
            pictures = player.update(now);
            if pictures.first().is_some_and(|p| p.frame.time > 0.9) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(pictures.len(), 1, "une image à 1 s");
        assert!((pictures[0].opacity - 0.5).abs() < 0.01);

        let mut screen = VideoScreen::default();
        let mut harness = Harness::builder().with_size(egui::vec2(640.0, 360.0)).wgpu().build_ui(move |ui| {
            let area = ui.max_rect();
            let painter = ui.painter().clone();
            screen.paint(ui.ctx(), &painter, area, &pictures);
        });
        harness.run();
        let image = harness.render().expect("rendu");
        // Bandes noires à gauche et à droite (4:3 dans du 16:9), image au centre.
        let pixel = |x: u32, y: u32| image.get_pixel(x * image.width() / 640, y * image.height() / 360).0;
        assert_eq!(&pixel(20, 180)[..3], &[0, 0, 0], "bande noire");
        let center = pixel(320, 60);
        assert!(center[..3].iter().any(|c| *c > 20), "la mire se voit : {center:?}");
        assert!(center[..3].iter().all(|c| *c < 200), "à mi-fondu, rien n'est plein : {center:?}");
        if let Some(dir) = std::env::var_os("FOLIE_UI_CAPTURE") {
            image.save(std::path::Path::new(&dir).join("video-screen.png")).expect("écriture de l'image");
        }
    }
}
