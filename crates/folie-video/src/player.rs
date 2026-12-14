//! Lecteur : les clips en cours, calés sur l'horloge. Un clip qui part fait descendre celui
//! d'avant pendant son fondu d'entrée (fondu enchaîné) ; l'affichage reçoit les images à
//! montrer, de la plus ancienne à la plus récente, avec leur opacité.
//!
//! L'heure est donnée par l'appelant (`now`), si bien que le lecteur se teste sans attendre.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::decoder::{Decoder, Frame, fit};
use crate::tools::ClipInfo;

/// Comment jouer un clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaySettings {
    /// Point d'entrée, en secondes depuis le début du fichier.
    pub start: f64,
    /// Point de sortie ; `None` : la fin du fichier.
    pub end: Option<f64>,
    /// Fondu d'entrée et de sortie depuis le noir, en secondes.
    pub fade_in: f32,
    pub fade_out: f32,
    pub looped: bool,
}

impl Default for PlaySettings {
    fn default() -> Self {
        Self { start: 0.0, end: None, fade_in: 0.0, fade_out: 0.0, looped: false }
    }
}

/// Une image à afficher.
#[derive(Debug, Clone)]
pub struct Picture {
    /// Numéro du clip.
    pub id: u32,
    pub frame: Frame,
    /// 0 : invisible (noir), 1 : pleine.
    pub opacity: f32,
}

/// Écart toléré entre l'horloge du clip et celle de son son avant de recaler l'image.
const DRIFT: f64 = 0.04;
/// Le décodeur du tour suivant d'une boucle part tant de secondes avant la fin.
const PRELOAD: f64 = 1.0;

struct Layer {
    id: u32,
    path: PathBuf,
    info: ClipInfo,
    settings: PlaySettings,
    decoder: Decoder,
    /// Décodeur prêt pour le tour suivant de la boucle.
    next: Option<Decoder>,
    shown: Option<Frame>,
    started: Instant,
    /// Arrêt en cours : depuis quand, en combien de secondes.
    stop: Option<(Instant, f32)>,
    lap: u64,
}

impl Layer {
    fn end(&self) -> f64 {
        // Photo : tenue jusqu'à l'arrêt, ou pendant la durée donnée.
        if self.info.still {
            return self.settings.end.unwrap_or(f64::INFINITY).max(0.01);
        }
        self.settings.end.unwrap_or(self.info.duration).min(self.info.duration).max(self.settings.start + 0.01)
    }

    fn elapsed(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.started).as_secs_f64()
    }

    /// Tour de boucle et position dans le fichier.
    fn position(&self, now: Instant) -> (u64, f64) {
        let elapsed = self.elapsed(now);
        let length = self.end() - self.settings.start;
        if self.settings.looped {
            let lap = (elapsed / length).floor();
            (lap as u64, self.settings.start + (elapsed - lap * length))
        } else {
            (0, self.settings.start + elapsed)
        }
    }

    fn opacity(&self, now: Instant, position: f64) -> f32 {
        let mut opacity = 1.0f32;
        let fade_in = self.settings.fade_in;
        if fade_in > 0.0 {
            opacity = opacity.min(self.elapsed(now) as f32 / fade_in);
        }
        let fade_out = self.settings.fade_out;
        if fade_out > 0.0 && !self.settings.looped {
            opacity = opacity.min((self.end() - position) as f32 / fade_out);
        }
        if let Some((at, fade)) = self.stop {
            let gone = now.saturating_duration_since(at).as_secs_f32();
            opacity = opacity.min(if fade > 0.0 { 1.0 - gone / fade } else { 0.0 });
        }
        opacity.clamp(0.0, 1.0)
    }

    /// Avance jusqu'à `now`. `false` : le clip est fini.
    fn advance(&mut self, now: Instant, size: (u32, u32)) -> bool {
        let (lap, position) = self.position(now);
        if !self.settings.looped && position >= self.end() {
            return false;
        }
        if self.stop.is_some() && self.opacity(now, position) <= 0.0 {
            return false;
        }
        if self.settings.looped {
            if lap > self.lap {
                self.decoder = match self.next.take() {
                    Some(decoder) => decoder,
                    None => match Decoder::start(&self.path, &self.info, self.settings.start, fit(&self.info, size)) {
                        Ok(decoder) => decoder,
                        Err(e) => {
                            log::warn!("{e}");
                            return false;
                        }
                    },
                };
                self.lap = lap;
            } else if self.next.is_none() && self.end() - position < PRELOAD {
                match Decoder::start(&self.path, &self.info, self.settings.start, fit(&self.info, size)) {
                    Ok(decoder) => self.next = Some(decoder),
                    Err(e) => log::warn!("{e}"),
                }
            }
        }
        if let Some(frame) = self.decoder.take_until(position) {
            self.shown = Some(frame);
        }
        // Fichier plus court qu'annoncé : fini quand la dernière image a fait son temps.
        if !self.settings.looped && !self.info.still && self.decoder.ended() {
            let last = self.shown.as_ref().map_or(self.settings.start, |f| f.time);
            if position > last + 2.0 / self.info.fps {
                return false;
            }
        }
        true
    }
}

/// Les clips en cours.
pub struct VideoPlayer {
    /// Taille maximale des images décodées (celle de la sortie).
    size: (u32, u32),
    layers: Vec<Layer>,
}

impl VideoPlayer {
    pub fn new(size: (u32, u32)) -> Self {
        Self { size, layers: Vec::new() }
    }

    /// Taille maximale des images : celle de l'écran de sortie. Vaut pour les clips suivants.
    pub fn set_size(&mut self, size: (u32, u32)) {
        self.size = size;
    }

    /// Joue un clip ; celui qui passait descend pendant le fondu d'entrée du nouveau. Un clip
    /// déjà en cours sous ce numéro repart du début.
    pub fn play(&mut self, id: u32, path: &Path, info: ClipInfo, mut settings: PlaySettings, now: Instant) -> Result<(), String> {
        if info.still {
            // Une photo n'a ni entrée ni boucle : sa sortie est la durée où elle reste.
            settings.start = 0.0;
            settings.looped = false;
        }
        let decoder = Decoder::start(path, &info, settings.start, fit(&info, self.size))?;
        self.layers.retain(|l| l.id != id);
        for layer in &mut self.layers {
            if layer.stop.is_none() {
                layer.stop = Some((now, settings.fade_in));
            }
        }
        self.layers.push(Layer {
            id,
            path: path.to_path_buf(),
            info,
            settings,
            decoder,
            next: None,
            shown: None,
            started: now,
            stop: None,
            lap: 0,
        });
        Ok(())
    }

    /// Arrête un clip, en fondu au noir de `fade` secondes.
    pub fn stop(&mut self, id: u32, fade: f32, now: Instant) {
        for layer in self.layers.iter_mut().filter(|l| l.id == id && l.stop.is_none()) {
            layer.stop = Some((now, fade.max(0.0)));
        }
        self.layers.retain(|l| fade > 0.0 || l.id != id);
    }

    /// Arrête tout, en fondu au noir de `fade` secondes.
    pub fn stop_all(&mut self, fade: f32, now: Instant) {
        if fade <= 0.0 {
            self.layers.clear();
        }
        for layer in self.layers.iter_mut().filter(|l| l.stop.is_none()) {
            layer.stop = Some((now, fade));
        }
    }

    /// Le son du clip est à `position` secondes dans le fichier : l'image s'y recale si elle
    /// s'en écarte (le son garde le tempo, l'image suit).
    pub fn sync(&mut self, id: u32, position: f64, now: Instant) {
        let Some(layer) = self.layers.iter_mut().find(|l| l.id == id && l.stop.is_none()) else {
            return;
        };
        let (_, own) = layer.position(now);
        if (own - position).abs() > DRIFT && !layer.settings.looped {
            let elapsed = (position - layer.settings.start).max(0.0);
            layer.started = now.checked_sub(std::time::Duration::from_secs_f64(elapsed)).unwrap_or(now);
        }
    }

    /// Avance jusqu'à `now` et rend les images à montrer, de dessous à dessus.
    pub fn update(&mut self, now: Instant) -> Vec<Picture> {
        let size = self.size;
        self.layers.retain_mut(|layer| layer.advance(now, size));
        self.layers
            .iter()
            .filter_map(|layer| {
                let frame = layer.shown.clone()?;
                let (_, position) = layer.position(now);
                Some(Picture { id: layer.id, frame, opacity: layer.opacity(now, position) })
            })
            .collect()
    }

    /// Clips en cours (pas ceux qui s'éteignent), et leur position dans le fichier.
    pub fn positions(&self, now: Instant) -> HashMap<u32, f64> {
        self.layers.iter().filter(|l| l.stop.is_none()).map(|l| (l.id, l.position(now).1)).collect()
    }

    pub fn is_playing(&self, id: u32) -> bool {
        self.layers.iter().any(|l| l.id == id && l.stop.is_none())
    }

    /// Rien à l'écran.
    pub fn is_idle(&self) -> bool {
        self.layers.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::tools;

    /// Un clip de test fabriqué par FFmpeg : 2 s, 10 images par seconde, 64 x 48.
    fn test_clip(dir: &Path) -> Option<PathBuf> {
        let ffmpeg = tools::tool("ffmpeg")?;
        let path = dir.join("mire.mp4");
        let status = tools::command(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=64x48:rate=10:duration=2"])
            .args(["-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .ok()?;
        status.success().then_some(path)
    }

    /// Une photo de test, écrite à la main (PPM, que FFmpeg lit) : 64 x 32, blanche.
    fn test_photo(dir: &Path) -> PathBuf {
        let path = dir.join("photo.ppm");
        let mut data = b"P6\n64 32\n255\n".to_vec();
        data.extend(std::iter::repeat_n(255u8, 64 * 32 * 3));
        std::fs::write(&path, data).unwrap();
        path
    }

    #[test]
    fn holds_a_photo() {
        let dir = tempfile::tempdir().unwrap();
        if tools::tool("ffmpeg").is_none() {
            return;
        }
        let path = test_photo(dir.path());
        let info = tools::probe(&path).unwrap();
        assert!(info.still, "{info:?}");
        assert_eq!((info.width, info.height, info.duration), (64, 32, 0.0));

        let mut player = VideoPlayer::new((32, 32));
        let t0 = Instant::now();
        let at = |s: f64| t0 + Duration::from_secs_f64(s);
        // Entrée et boucle sans effet sur une photo.
        let settings = PlaySettings { start: 5.0, looped: true, fade_in: 1.0, ..Default::default() };
        player.play(1, &path, info.clone(), settings, t0).unwrap();
        let shown = |player: &mut VideoPlayer, now| {
            for _ in 0..300 {
                let pictures = player.update(now);
                if !pictures.is_empty() {
                    return pictures;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Vec::new()
        };
        let pictures = shown(&mut player, at(0.5));
        assert_eq!(pictures.len(), 1);
        let frame = &pictures[0].frame;
        assert_eq!((frame.width, frame.height), (32, 16), "réduite, proportions gardées");
        assert_eq!(frame.rgba[..4], [255, 255, 255, 255]);
        assert!((pictures[0].opacity - 0.5).abs() < 0.01);
        // Tenue tant qu'on ne l'arrête pas.
        let pictures = player.update(at(3600.0));
        assert_eq!((pictures.len(), pictures[0].opacity), (1, 1.0));
        player.stop(1, 2.0, at(3600.0));
        assert!((player.update(at(3601.0))[0].opacity - 0.5).abs() < 0.01);
        assert!(player.update(at(3602.1)).is_empty());

        // Une durée : elle part seule, après son fondu de sortie.
        let timed = PlaySettings { end: Some(2.0), fade_out: 1.0, ..Default::default() };
        player.play(2, &path, info, timed, t0).unwrap();
        assert_eq!(shown(&mut player, at(0.1)).len(), 1);
        assert!((player.update(at(1.5))[0].opacity - 0.5).abs() < 0.01);
        assert!(player.update(at(2.1)).is_empty());
    }

    /// Attend que le décodeur ait l'image voulue : `update` ne bloque jamais.
    fn settle(player: &mut VideoPlayer, now: Instant, count: usize) -> Vec<Picture> {
        for _ in 0..300 {
            let pictures = player.update(now);
            // Le décodeur a rattrapé l'heure : l'image du dessus a moins d'une image de retard.
            let caught_up = pictures.last().is_some_and(|p| player.positions(now).get(&p.id).is_none_or(|t| p.frame.time > t - 0.11));
            if pictures.len() >= count && caught_up {
                return pictures;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        player.update(now)
    }

    #[test]
    fn extracts_the_sound_track() {
        let dir = tempfile::tempdir().unwrap();
        let Some(ffmpeg) = tools::tool("ffmpeg") else {
            return;
        };
        let path = dir.path().join("son.mp4");
        let ok = tools::command(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=64x48:rate=10:duration=1"])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=1", "-pix_fmt", "yuv420p", "-shortest"])
            .arg(&path)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        assert!(tools::probe(&path).unwrap().has_audio);
        let samples = tools::audio(&path, 48_000).unwrap();
        let seconds = samples.len() as f64 / 2.0 / 48_000.0;
        assert!((seconds - 1.0).abs() < 0.1, "{seconds} s");
        assert!(samples.iter().any(|s| s.abs() > 0.05), "un vrai signal (la sinusoïde de test est à 1/8)");
        let silent = test_clip(dir.path()).unwrap();
        assert!(tools::audio(&silent, 48_000).unwrap().is_empty());
    }

    #[test]
    fn plays_fades_loops_and_ends() {
        let dir = tempfile::tempdir().unwrap();
        let Some(path) = test_clip(dir.path()) else {
            eprintln!("FFmpeg absent : test vidéo sauté");
            return;
        };
        let info = tools::probe(&path).unwrap();
        assert_eq!((info.width, info.height), (64, 48));
        assert!((info.duration - 2.0).abs() < 0.1, "{info:?}");

        let mut player = VideoPlayer::new((32, 32));
        let t0 = Instant::now();
        let at = |s: f64| t0 + Duration::from_secs_f64(s);
        let settings = PlaySettings { fade_in: 1.0, fade_out: 0.5, ..Default::default() };
        player.play(1, &path, info.clone(), settings, t0).unwrap();

        // Réduit pour tenir dans 32 x 32, proportions gardées.
        let pictures = settle(&mut player, at(0.5), 1);
        assert_eq!(pictures.len(), 1);
        let frame = &pictures[0].frame;
        assert_eq!((frame.width, frame.height), (32, 24));
        assert_eq!(frame.rgba.len(), 32 * 24 * 4);
        assert!(frame.time <= 0.5 + 1e-9 && frame.time >= 0.3, "{frame:?}");
        assert!((pictures[0].opacity - 0.5).abs() < 0.01, "à mi-fondu d'entrée");

        let pictures = settle(&mut player, at(1.75), 1);
        assert!((pictures[0].opacity - 0.5).abs() < 0.05, "à mi-fondu de sortie");
        assert!(player.update(at(2.1)).is_empty(), "fini au point de sortie");
        assert!(player.is_idle());

        // Boucle sur une partie : la position revient au point d'entrée.
        let looped = PlaySettings { start: 0.5, end: Some(1.0), looped: true, ..Default::default() };
        player.play(2, &path, info.clone(), looped, t0).unwrap();
        settle(&mut player, at(0.2), 1);
        let position = player.positions(at(0.7))[&2];
        assert!((position - 0.7).abs() < 1e-6, "{position}");
        let pictures = settle(&mut player, at(0.7), 1);
        assert!(pictures[0].frame.time >= 0.5, "{:?}", pictures[0].frame);

        // Un autre clip : fondu enchaîné, le premier s'éteint.
        let crossfade = PlaySettings { fade_in: 1.0, ..Default::default() };
        player.play(3, &path, info, crossfade, at(0.7)).unwrap();
        assert!(!player.is_playing(2) && player.is_playing(3));
        let pictures = settle(&mut player, at(1.2), 2);
        let ids: Vec<u32> = pictures.iter().map(|p| p.id).collect();
        assert_eq!(ids, [2, 3], "l'ancien dessous, le nouveau dessus");
        player.update(at(1.8));
        assert_eq!(player.positions(at(1.8)).keys().copied().collect::<Vec<_>>(), [3]);
        player.stop_all(0.0, at(1.8));
        assert!(player.is_idle());
    }
}
