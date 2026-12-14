//! Décodage d'un clip par FFmpeg : un programme à part qui envoie les images brutes (RGBA)
//! sur sa sortie, lues par un fil qui les passe au lecteur. Le canal est court : FFmpeg
//! attend quand le lecteur a assez d'avance, et la mémoire reste petite.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crossbeam_channel::{Receiver, TryRecvError, bounded};

use crate::tools::{self, ClipInfo};

/// Une image décodée.
#[derive(Clone)]
pub struct Frame {
    /// Position dans le fichier, en secondes.
    pub time: f64,
    pub width: u32,
    pub height: u32,
    /// Pixels RGBA, ligne par ligne.
    pub rgba: Arc<Vec<u8>>,
    /// Numéro unique : l'affichage ne recharge une image que si elle a changé.
    pub serial: u64,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame({:.3} s, {}x{}, n° {})", self.time, self.width, self.height, self.serial)
    }
}

static SERIAL: AtomicU64 = AtomicU64::new(1);

/// Taille d'image à demander : celle du clip, réduite pour tenir dans `max` (on ne
/// décode pas du 4K pour un projecteur 1080p), en nombres pairs.
pub fn fit(info: &ClipInfo, max: (u32, u32)) -> (u32, u32) {
    let (w, h) = (info.width.max(2) as f64, info.height.max(2) as f64);
    let scale = (max.0.max(2) as f64 / w).min(max.1.max(2) as f64 / h).min(1.0);
    let even = |v: f64| ((v * scale / 2.0).round() as u32 * 2).max(2);
    (even(w), even(h))
}

/// Un clip en cours de décodage, depuis une position donnée.
pub struct Decoder {
    child: Child,
    frames: Receiver<Frame>,
    /// Image reçue, pas encore à l'heure.
    pending: Option<Frame>,
    ended: bool,
}

impl Decoder {
    /// Lance FFmpeg sur `path` à partir de `from` secondes, en images de taille `size`
    /// (voir [`fit`]), à la cadence du clip.
    pub fn start(path: &Path, info: &ClipInfo, from: f64, size: (u32, u32)) -> Result<Self, String> {
        let ffmpeg = tools::tool("ffmpeg").ok_or(tools::MISSING)?;
        let (width, height) = size;
        let fps = info.fps;
        let mut child = tools::command(&ffmpeg)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
            .args(["-hwaccel", "auto"])
            .args(["-ss", &format!("{:.3}", from.max(0.0))])
            .arg("-i")
            .arg(path)
            .args(["-an", "-sn", "-dn"])
            .args(["-vf", &format!("fps={fps},scale={width}:{height}:flags=bilinear")])
            .args(["-pix_fmt", "rgba", "-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("ffmpeg : {e}"))?;
        let mut stdout = child.stdout.take().ok_or("ffmpeg : pas de sortie")?;
        let (tx, frames) = bounded(3);
        let bytes = width as usize * height as usize * 4;
        std::thread::Builder::new()
            .name("folie-video".into())
            .spawn(move || {
                for n in 0u64.. {
                    let mut rgba = vec![0u8; bytes];
                    if stdout.read_exact(&mut rgba).is_err() {
                        break;
                    }
                    let frame = Frame {
                        time: from + n as f64 / fps,
                        width,
                        height,
                        rgba: Arc::new(rgba),
                        serial: SERIAL.fetch_add(1, Ordering::Relaxed),
                    };
                    // Lecteur parti : on s'arrête.
                    if tx.send(frame).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("fil de décodage : {e}"))?;
        Ok(Self { child, frames, pending: None, ended: false })
    }

    /// La dernière image dont l'heure est passée (`position`, en secondes dans le fichier),
    /// en sautant celles qu'on a manquées. `None` : pas de nouvelle image.
    pub fn take_until(&mut self, position: f64) -> Option<Frame> {
        let mut latest = None;
        loop {
            let frame = match self.pending.take() {
                Some(frame) => frame,
                None => match self.frames.try_recv() {
                    Ok(frame) => frame,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.ended = true;
                        break;
                    }
                },
            };
            if frame.time <= position {
                latest = Some(frame);
            } else {
                self.pending = Some(frame);
                break;
            }
        }
        latest
    }

    /// Plus rien à venir : FFmpeg a fini (ou s'est arrêté) et tout a été montré.
    pub fn ended(&self) -> bool {
        self.ended && self.pending.is_none()
    }

    /// Attend la première image (pour un aperçu), au plus `timeout`.
    pub fn first(&mut self, timeout: std::time::Duration) -> Option<Frame> {
        if let Some(frame) = self.pending.take() {
            return Some(frame);
        }
        self.frames.recv_timeout(timeout).ok()
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Une image du clip à `time` secondes, réduite pour tenir dans `max` : pour l'aperçu.
pub fn still(path: &Path, info: &ClipInfo, time: f64, max: (u32, u32)) -> Result<Frame, String> {
    let mut decoder = Decoder::start(path, info, time.clamp(0.0, (info.duration - 0.05).max(0.0)), fit(info, max))?;
    decoder.first(std::time::Duration::from_secs(10)).ok_or_else(|| format!("{} : pas d'image à {time:.1} s", path.display()))
}
