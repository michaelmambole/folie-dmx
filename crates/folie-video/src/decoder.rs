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
    /// FFmpeg, pour un clip (une photo est lue par son fil, d'un coup).
    child: Option<Child>,
    frames: Receiver<Frame>,
    /// Image reçue, pas encore à l'heure.
    pending: Option<Frame>,
    ended: bool,
}

impl Decoder {
    /// Lance FFmpeg sur `path` à partir de `from` secondes, en images de taille `size`
    /// (voir [`fit`]), à la cadence du clip.
    pub fn start(path: &Path, info: &ClipInfo, from: f64, size: (u32, u32)) -> Result<Self, String> {
        if info.still {
            return Self::image(path, size);
        }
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
        Ok(Self { child: Some(child), frames, pending: None, ended: false })
    }

    /// Une photo : décodée une fois en arrière-plan, puis plus rien. Son image est à 0 s.
    fn image(path: &Path, max: (u32, u32)) -> Result<Self, String> {
        let (tx, frames) = bounded(1);
        let path = path.to_path_buf();
        std::thread::Builder::new()
            .name("folie-photo".into())
            .spawn(move || match load_image(&path, max) {
                Ok(frame) => {
                    let _ = tx.send(frame);
                }
                Err(e) => log::warn!("{e}"),
            })
            .map_err(|e| format!("fil de décodage : {e}"))?;
        Ok(Self { child: None, frames, pending: None, ended: false })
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
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Une image du clip à `time` secondes, réduite pour tenir dans `max` : pour l'aperçu.
pub fn still(path: &Path, info: &ClipInfo, time: f64, max: (u32, u32)) -> Result<Frame, String> {
    if info.still {
        return load_image(path, max);
    }
    let mut decoder = Decoder::start(path, info, time.clamp(0.0, (info.duration - 0.05).max(0.0)), fit(info, max))?;
    decoder.first(std::time::Duration::from_secs(10)).ok_or_else(|| format!("{} : pas d'image à {time:.1} s", path.display()))
}

/// Une photo, redressée (rotation EXIF) et réduite pour tenir dans `max`. FFmpeg la sort
/// en PAM : l'en-tête donne la taille réelle, ce que FFprobe ne sait pas toujours (HEIC en
/// tuiles, rotation).
pub fn load_image(path: &Path, max: (u32, u32)) -> Result<Frame, String> {
    let ffmpeg = tools::tool("ffmpeg").ok_or(tools::MISSING)?;
    let output = tools::command(&ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-frames:v", "1", "-an", "-sn", "-dn", "-pix_fmt", "rgba", "-c:v", "pam", "-f", "image2pipe", "-"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg : {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{} : {}", path.display(), error.trim()));
    }
    let (width, height, rgba) = parse_pam(&output.stdout).ok_or_else(|| format!("{} : image illisible", path.display()))?;
    let (width, height, rgba) = shrink(width, height, rgba, max);
    Ok(Frame { time: 0.0, width, height, rgba: Arc::new(rgba), serial: SERIAL.fetch_add(1, Ordering::Relaxed) })
}

/// Image PAM en RGBA : taille et pixels.
fn parse_pam(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    const END: &[u8] = b"ENDHDR\n";
    let header_end = data.windows(END.len()).position(|w| w == END)? + END.len();
    let header = std::str::from_utf8(&data[..header_end]).ok()?;
    let mut lines = header.lines();
    if lines.next()? != "P7" {
        return None;
    }
    let (mut width, mut height, mut depth) = (0u32, 0u32, 0u32);
    for line in lines {
        let mut words = line.split_whitespace();
        let (key, value) = (words.next().unwrap_or_default(), words.next().and_then(|v| v.parse().ok()));
        match key {
            "WIDTH" => width = value?,
            "HEIGHT" => height = value?,
            "DEPTH" => depth = value?,
            "MAXVAL" if value != Some(255) => return None,
            _ => {}
        }
    }
    let size = width as usize * height as usize * 4;
    let pixels = data.get(header_end..header_end + size)?;
    (width > 0 && height > 0 && depth == 4).then(|| (width, height, pixels.to_vec()))
}

/// Réduit une image pour tenir dans `max`, proportions gardées : chaque pixel est la
/// moyenne de ceux qu'il couvre (pas de crénelage sur une photo très fine).
fn shrink(width: u32, height: u32, rgba: Vec<u8>, max: (u32, u32)) -> (u32, u32, Vec<u8>) {
    let scale = (max.0.max(1) as f64 / width as f64).min(max.1.max(1) as f64 / height as f64);
    if scale >= 1.0 {
        return (width, height, rgba);
    }
    let (w, h) = (((width as f64 * scale).round() as u32).max(1), ((height as f64 * scale).round() as u32).max(1));
    let mut out = vec![0u8; w as usize * h as usize * 4];
    let span = |i: u32, n: u32, total: u32| {
        let a = (i as u64 * total as u64 / n as u64) as usize;
        let b = (((i as u64 + 1) * total as u64).div_ceil(n as u64) as usize).max(a + 1);
        a..b
    };
    for y in 0..h {
        let rows = span(y, h, height);
        for x in 0..w {
            let columns = span(x, w, width);
            let mut sum = [0u32; 4];
            for row in rows.clone() {
                let line = &rgba[row * width as usize * 4..];
                for column in columns.clone() {
                    for (c, total) in sum.iter_mut().enumerate() {
                        *total += line[column * 4 + c] as u32;
                    }
                }
            }
            let count = (rows.len() * columns.len()) as u32;
            let at = (y as usize * w as usize + x as usize) * 4;
            for c in 0..4 {
                out[at + c] = ((sum[c] + count / 2) / count) as u8;
            }
        }
    }
    (w, h, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pam_and_shrinks() {
        let mut data = b"P7\nWIDTH 4\nHEIGHT 2\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n".to_vec();
        // Moitié gauche blanche, moitié droite noire.
        for _ in 0..2 {
            for x in 0..4 {
                data.extend(if x < 2 { [255, 255, 255, 255] } else { [0, 0, 0, 255] });
            }
        }
        let (w, h, rgba) = parse_pam(&data).unwrap();
        assert_eq!((w, h, rgba.len()), (4, 2, 32));
        assert!(parse_pam(&data[..data.len() - 1]).is_none(), "image tronquée");
        let (w, h, small) = shrink(w, h, rgba.clone(), (2, 2));
        assert_eq!((w, h), (2, 1));
        assert_eq!(small, [255, 255, 255, 255, 0, 0, 0, 255]);
        assert_eq!(shrink(4, 2, rgba.clone(), (100, 100)).2, rgba, "jamais agrandie");
    }
}
