//! Essai du lecteur vidéo, seul : `cargo run -p folie-app --example video -- clip.mp4`.
//!
//! Joue le clip dans une fenêtre, avec son son par la carte son du système ; l'image se cale
//! sur le son. Espace : rejouer depuis le début (fondu enchaîné) ; Échap : arrêt en fondu.
//! `--loop` : en boucle ; `--fade 2` : fondus d'entrée et de sortie.

#[path = "../src/video_screen.rs"]
mod video_screen;

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui;
use folie_audio::player::{self, Clip, Player};
use folie_video::{ClipInfo, PlaySettings, VideoPlayer};

struct Trial {
    path: PathBuf,
    info: ClipInfo,
    settings: PlaySettings,
    video: VideoPlayer,
    screen: video_screen::VideoScreen,
    sound: Option<(Player, Clip)>,
}

impl Trial {
    fn play(&mut self) {
        let now = Instant::now();
        if let Err(e) = self.video.play(1, &self.path, self.info.clone(), self.settings, now) {
            eprintln!("{e}");
        }
        if let Some((player, clip)) = &self.sound {
            let settings = player::PlaySettings {
                start: self.settings.start,
                fade_in: self.settings.fade_in,
                fade_out: self.settings.fade_out,
                looped: self.settings.looped,
                ..Default::default()
            };
            player.send(player::Command::Play { id: 1, clip: clip.clone(), settings });
        }
    }
}

impl eframe::App for Trial {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            self.play();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.video.stop_all(1.0, now);
            if let Some((player, _)) = &self.sound {
                player.send(player::Command::StopAll { fade: 1.0 });
            }
        }
        if let Some((player, _)) = &self.sound
            && let Some(position) = player.positions().get(&1)
        {
            self.video.sync(1, *position, now);
        }
        let pictures = self.video.update(now);
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            let area = ui.max_rect();
            let painter = ui.painter().clone();
            self.screen.paint(&ctx, &painter, area, &pictures);
        });
        ctx.request_repaint();
    }
}

fn main() -> Result<(), String> {
    env_logger::init();
    let mut args = std::env::args().skip(1);
    let (mut path, mut settings) = (None, PlaySettings::default());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--loop" => settings.looped = true,
            "--fade" => {
                let fade: f32 = args.next().and_then(|f| f.parse().ok()).ok_or("--fade attend des secondes")?;
                (settings.fade_in, settings.fade_out) = (fade, fade);
            }
            _ => path = Some(PathBuf::from(arg)),
        }
    }
    let path = path.ok_or("usage : video <clip> [--loop] [--fade s]")?;
    let info = folie_video::probe(&path)?;
    println!("{} : {}x{}, {:.2} s, {:.2} im/s, {}{}", path.display(), info.width, info.height, info.duration, info.fps, info.codec,
        if info.has_audio { ", avec son" } else { "" });
    let sound = if info.has_audio {
        let player = Player::start(None, None)?;
        let samples = folie_video::audio(&path, player.rate())?;
        let clip = Clip { samples: std::sync::Arc::new(samples), rate: player.rate() };
        Some((player, clip))
    } else {
        None
    };
    let mut trial = Trial { path, info, settings, video: VideoPlayer::new((1920, 1080)), screen: Default::default(), sound };
    trial.play();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([960.0, 540.0]).with_title("Folie — essai vidéo"),
        ..Default::default()
    };
    eframe::run_native("folie-video", options, Box::new(|_| Ok(Box::new(trial)))).map_err(|e| e.to_string())
}
