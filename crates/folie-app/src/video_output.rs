//! Sortie vidéo : le lecteur de clips, l'écran choisi (le vidéoprojecteur), et ce qu'on y
//! montre : les clips en cours sur du noir, ou une mire pour régler le projecteur.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, FontId, Rect, Stroke, pos2, vec2};
use folie_audio::player::Clip;
use folie_control::videos::VideoRequest;
use folie_show::media::Video;
use folie_video::{ClipInfo, Picture, PlaySettings, VideoPlayer};

use crate::playback_sound::SoundPlayback;

use crate::screens::{self, Display};
use crate::video_screen::VideoScreen;

/// Plus grande image décodée, quel que soit l'écran.
const MAX_PIXELS: (u32, u32) = (3840, 2160);
/// Les écrans sont relus de temps en temps : un projecteur branché en cours de route apparaît.
const RESCAN: Duration = Duration::from_secs(3);

/// Ce qu'on sait d'un fichier, lu en arrière-plan.
#[derive(Clone)]
pub enum ClipState {
    Probing,
    Ready(ClipInfo),
    Failed(String),
}

/// Son d'un clip, extrait à la fréquence de la carte son.
#[derive(Clone)]
pub enum SoundState {
    Loading,
    Ready(Clip),
    /// Pas de son, ou illisible : l'image passe seule.
    None,
}

enum Prepared {
    Info(PathBuf, ClipState),
    Sound((PathBuf, u32), SoundState),
}

pub struct VideoOutput {
    pub player: VideoPlayer,
    clips: HashMap<PathBuf, ClipState>,
    sounds: HashMap<(PathBuf, u32), SoundState>,
    sender: Sender<Prepared>,
    receiver: Receiver<Prepared>,
    /// Clips demandés pendant que leur fichier est lu : lancés dès qu'il est prêt.
    pending: Vec<u32>,
    /// Clips en cours -> position à l'image précédente, pour les marqueurs.
    pub last: HashMap<u32, f64>,
    /// Clip choisi dans la fenêtre Vidéos.
    pub selected: Option<u32>,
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
        let (sender, receiver) = channel();
        Self {
            player: VideoPlayer::new((1920, 1080)),
            clips: HashMap::new(),
            sounds: HashMap::new(),
            sender,
            receiver,
            pending: Vec::new(),
            last: HashMap::new(),
            selected: None,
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

    /// Avance les clips jusqu'à maintenant ; l'image se recale sur le son de son clip.
    pub fn tick(&mut self, now: Instant, playback: &SoundPlayback) {
        for (number, position) in playback.video_positions() {
            self.player.sync(number, position, now);
        }
        self.pictures = self.player.update(now);
    }

    pub fn clip(&self, video: &Video) -> Option<&ClipState> {
        self.clips.get(&video.file)
    }

    /// Lit en arrière-plan les fichiers pas encore connus (taille, durée, son) et, quand la
    /// carte son est ouverte, prépare leur son. Lance les clips qui attendaient.
    pub fn sync(&mut self, videos: &BTreeMap<u32, Video>, playback: &mut SoundPlayback) -> Vec<String> {
        for prepared in self.receiver.try_iter() {
            match prepared {
                Prepared::Info(path, state) => {
                    self.clips.insert(path, state);
                }
                Prepared::Sound(key, state) => {
                    self.sounds.insert(key, state);
                }
            }
        }
        for video in videos.values() {
            let path = video.file.clone();
            if path.as_os_str().is_empty() || self.clips.contains_key(&path) {
                continue;
            }
            self.clips.insert(path.clone(), ClipState::Probing);
            let sender = self.sender.clone();
            std::thread::spawn(move || {
                let state = match folie_video::probe(&path) {
                    Ok(info) => ClipState::Ready(info),
                    Err(e) => ClipState::Failed(e),
                };
                let _ = sender.send(Prepared::Info(path, state));
            });
        }
        if let Some(rate) = playback.rate() {
            for video in videos.values() {
                let Some(ClipState::Ready(info)) = self.clips.get(&video.file) else { continue };
                let key = (video.file.clone(), rate);
                if self.sounds.contains_key(&key) {
                    continue;
                }
                if !info.has_audio {
                    self.sounds.insert(key, SoundState::None);
                    continue;
                }
                self.sounds.insert(key.clone(), SoundState::Loading);
                let sender = self.sender.clone();
                std::thread::spawn(move || {
                    let state = match folie_video::audio(&key.0, rate) {
                        Ok(samples) if !samples.is_empty() => SoundState::Ready(Clip { samples: std::sync::Arc::new(samples), rate }),
                        Ok(_) => SoundState::None,
                        Err(e) => {
                            log::warn!("son du clip : {e}");
                            SoundState::None
                        }
                    };
                    let _ = sender.send(Prepared::Sound(key, state));
                });
            }
        }
        let mut problems = Vec::new();
        for number in std::mem::take(&mut self.pending) {
            if let Some(problem) = self.play(number, videos, playback) {
                problems.push(problem);
            }
        }
        problems
    }

    /// Passe les demandes de la console. Rend les problèmes à signaler.
    pub fn handle(&mut self, requests: Vec<VideoRequest>, videos: &BTreeMap<u32, Video>, playback: &mut SoundPlayback) -> Vec<String> {
        let mut problems = Vec::new();
        let now = Instant::now();
        for request in requests {
            match request {
                VideoRequest::Play(number) => {
                    if let Some(problem) = self.play(number, videos, playback) {
                        problems.push(problem);
                    }
                }
                VideoRequest::Stop { number, fade } => {
                    self.pending.retain(|n| *n != number);
                    self.player.stop(number, fade, now);
                    playback.stop_video_sound(number, fade);
                }
                VideoRequest::StopAll { fade } => {
                    self.pending.clear();
                    for number in self.player.positions(now).into_keys() {
                        playback.stop_video_sound(number, fade);
                    }
                    self.player.stop_all(fade, now);
                }
            }
        }
        problems
    }

    /// Lance un clip, avec son son s'il est prêt. Fichier encore en lecture : il attend.
    fn play(&mut self, number: u32, videos: &BTreeMap<u32, Video>, playback: &mut SoundPlayback) -> Option<String> {
        let video = videos.get(&number)?;
        let info = match self.clips.get(&video.file) {
            Some(ClipState::Ready(info)) => info.clone(),
            Some(ClipState::Failed(e)) => return Some(format!("Clip {number} : {e}")),
            Some(ClipState::Probing) | None => {
                self.pending.retain(|n| *n != number);
                self.pending.push(number);
                return None;
            }
        };
        // Clip avec du son : on attend que le son soit prêt, pour qu'ils partent ensemble.
        if info.has_audio && playback.open() {
            let rate = playback.rate().unwrap_or_default();
            if !matches!(self.sounds.get(&(video.file.clone(), rate)), Some(SoundState::Ready(_) | SoundState::None)) {
                self.pending.retain(|n| *n != number);
                self.pending.push(number);
                return None;
            }
        }
        let now = Instant::now();
        let settings = PlaySettings {
            start: video.start,
            end: video.end,
            fade_in: video.fade_in,
            fade_out: video.fade_out,
            looped: video.looped,
        };
        // Les autres clips descendent pendant le fondu d'entrée : leur son aussi.
        for other in self.player.positions(now).into_keys().filter(|n| *n != number) {
            playback.stop_video_sound(other, video.fade_in);
        }
        if let Err(e) = self.player.play(number, &video.file, info, settings, now) {
            return Some(format!("Clip {number} : {e}"));
        }
        let sound = playback.rate().and_then(|rate| self.sounds.get(&(video.file.clone(), rate)));
        if let Some(SoundState::Ready(clip)) = sound {
            let settings = folie_audio::player::PlaySettings {
                start: video.start,
                end: video.end,
                gain_db: video.gain_db,
                fade_in: video.fade_in,
                fade_out: video.fade_out,
                looped: video.looped,
                pair: 0,
            };
            playback.play_video_sound(number, clip.clone(), settings);
        }
        None
    }

    /// Le son du clip n'est pas encore prêt (il passera sans).
    pub fn sound_loading(&self, video: &Video, playback: &SoundPlayback) -> bool {
        playback.rate().is_some_and(|rate| matches!(self.sounds.get(&(video.file.clone(), rate)), Some(SoundState::Loading)))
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use folie_audio::player::Command;
    use folie_control::videos::VideoRequest;
    use folie_show::media::Video;

    use super::*;

    /// Le son d'un clip part avec l'image, par la carte son de la salle ; `Sound Off` ne le
    /// coupe pas, `Video Off` si.
    #[test]
    fn clip_sound_follows_the_clip() {
        let Some(ffmpeg) = folie_video::tools::tool("ffmpeg") else {
            eprintln!("FFmpeg absent : test sauté");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("orage.mp4");
        let made = folie_video::tools::command(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=64x48:rate=10:duration=2"])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=2", "-pix_fmt", "yuv420p", "-shortest"])
            .arg(&path)
            .status()
            .unwrap()
            .success();
        assert!(made);
        let videos = BTreeMap::from([(3, Video { gain_db: -6.0, ..Video::from_file(&path) })]);
        let mut playback = SoundPlayback::silent();
        let mut output = VideoOutput::new(String::new());

        // Demandé avant que le fichier soit lu : il attend, puis part avec son son.
        assert!(output.handle(vec![VideoRequest::Play(3)], &videos, &mut playback).is_empty());
        for _ in 0..500 {
            assert!(output.sync(&videos, &mut playback).is_empty());
            if output.player.is_playing(3) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(output.player.is_playing(3), "image partie");
        assert!(playback.video_positions().contains_key(&3), "son parti avec");
        assert!(playback.positions().is_empty(), "pas compté parmi les sons du show");

        let mixer = playback.silent_mixer().unwrap();
        mixer.apply(Command::StopAll { fade: 0.0 });
        assert!(playback.video_positions().contains_key(&3), "Sound Off ne coupe pas le son des clips");

        output.handle(vec![VideoRequest::StopAll { fade: 0.0 }], &videos, &mut playback);
        assert!(!output.player.is_playing(3));
        assert!(playback.video_positions().is_empty(), "Video Off coupe le son");
    }
}
