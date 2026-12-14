//! Sons du show : un pool de fichiers avec leurs réglages de lecture. Les fichiers sont
//! rangés à côté du show (`concert.folie` -> dossier `concert-sons`), si bien que le
//! show et ses sons se déplacent ensemble. Les clips vidéo de même, dans `concert-videos`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Un son du pool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    pub name: String,
    /// Fichier : chemin complet en mémoire, relatif au dossier du show dans le fichier.
    pub file: PathBuf,
    /// Point d'entrée, en secondes depuis le début du fichier.
    pub start: f64,
    /// Point de sortie ; `None` : la fin du fichier.
    pub end: Option<f64>,
    /// Volume, en dB.
    pub gain_db: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub looped: bool,
    /// Groupe d'exclusion, comme sur un sampleur : un son qui part coupe ceux de son
    /// groupe. 0 : aucun.
    pub group: u32,
    /// Paire de sorties de la carte son : 0 pour 1-2, 1 pour 3-4…
    pub pair: u32,
    /// Son qui part quand celui-ci arrive à sa fin (pas s'il est arrêté).
    pub then: Option<u32>,
    pub transition: Transition,
    /// Moments du son qui font partir une commande, rangés par temps.
    pub markers: Vec<Marker>,
}

/// Un clip vidéo du pool, projeté en plein écran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Video {
    pub name: String,
    /// Fichier : chemin complet en mémoire, relatif au dossier du show dans le fichier.
    pub file: PathBuf,
    /// Point d'entrée, en secondes depuis le début du fichier.
    pub start: f64,
    /// Point de sortie ; `None` : la fin du fichier.
    pub end: Option<f64>,
    /// Fondus depuis et vers le noir, en secondes. Le fondu d'entrée fait aussi descendre
    /// le clip d'avant (fondu enchaîné).
    pub fade_in: f32,
    pub fade_out: f32,
    pub looped: bool,
    /// Volume du son du clip, en dB.
    pub gain_db: f32,
    /// Moments du clip qui font partir une commande, rangés par temps.
    pub markers: Vec<Marker>,
}

impl Default for Video {
    fn default() -> Self {
        Self {
            name: String::new(),
            file: PathBuf::new(),
            start: 0.0,
            end: None,
            fade_in: 0.0,
            fade_out: 0.0,
            looped: false,
            gain_db: 0.0,
            markers: Vec::new(),
        }
    }
}

/// Extensions des photos qu'on peut projeter (une image tenue jusqu'à l'arrêt).
pub const PHOTO_EXTENSIONS: [&str; 10] = ["png", "jpg", "jpeg", "heic", "heif", "avif", "tif", "tiff", "bmp", "webp"];

impl Video {
    pub fn from_file(file: &Path) -> Self {
        let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Self { name, file: file.to_path_buf(), ..Default::default() }
    }

    /// Une photo plutôt qu'un clip, d'après l'extension du fichier. Pour une photo, `end`
    /// est la durée où elle reste (`None` : jusqu'à l'arrêt).
    pub fn is_photo(&self) -> bool {
        self.file.extension().and_then(|e| e.to_str()).is_some_and(|e| PHOTO_EXTENSIONS.contains(&e.to_lowercase().as_str()))
    }
}

/// Un moment d'un son : quand la lecture en salle le passe, sa commande part.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Marker {
    /// En secondes depuis le début du fichier.
    pub time: f64,
    pub name: String,
    /// Une ou plusieurs commandes séparées par « ; » : `Go Executor 2; Macro 3`.
    pub command: String,
}

/// Comment le son suivant prend le relais.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum Transition {
    /// À la fin, sans blanc.
    #[default]
    End,
    /// Après une pause, en secondes.
    Pause(f32),
    /// Fondu croisé, en secondes : le suivant monte pendant que celui-ci descend.
    Crossfade(f32),
}

impl Transition {
    /// Décalage du départ par rapport à la fin, en secondes (négatif : avant la fin).
    pub fn offset(self) -> f64 {
        match self {
            Self::End => 0.0,
            Self::Pause(s) => f64::from(s.max(0.0)),
            Self::Crossfade(s) => -f64::from(s.max(0.0)),
        }
    }
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            name: String::new(),
            file: PathBuf::new(),
            start: 0.0,
            end: None,
            gain_db: 0.0,
            fade_in: 0.0,
            fade_out: 0.0,
            looped: false,
            group: 0,
            pair: 0,
            then: None,
            transition: Transition::End,
            markers: Vec::new(),
        }
    }
}

impl Sound {
    pub fn from_file(file: &Path) -> Self {
        let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Self { name, file: file.to_path_buf(), ..Default::default() }
    }
}

/// Dossier des vidéos d'un show : `concert.folie` -> `concert-videos`, à côté.
pub fn video_dir(show_path: &Path) -> PathBuf {
    let stem = show_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "show".into());
    show_path.with_file_name(format!("{stem}-videos"))
}

/// Dossier des sons d'un show : `concert.folie` -> `concert-sons`, à côté.
pub fn media_dir(show_path: &Path) -> PathBuf {
    let stem = show_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "show".into());
    show_path.with_file_name(format!("{stem}-sons"))
}

/// Range dans le dossier du show les sons qui n'y sont pas encore (copie), et met à jour
/// leur chemin. Rend les problèmes rencontrés (fichier introuvable…), sans s'arrêter.
pub fn gather(sounds: &mut std::collections::BTreeMap<u32, Sound>, show_path: &Path) -> Vec<String> {
    let files = sounds.iter_mut().map(|(n, s)| (*n, &mut s.file));
    gather_files(files, &media_dir(show_path), "son")
}

/// Range de même les clips vidéo, dans `concert-videos`.
pub fn gather_videos(videos: &mut std::collections::BTreeMap<u32, Video>, show_path: &Path) -> Vec<String> {
    let files = videos.iter_mut().map(|(n, v)| (*n, &mut v.file));
    gather_files(files, &video_dir(show_path), "vidéo")
}

/// Deux fichiers au même contenu (la taille d'abord : les vidéos sont lourdes).
fn same_content(a: &Path, b: &Path) -> bool {
    use std::io::Read;
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else { return false };
    if ma.len() != mb.len() {
        return false;
    }
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else { return false };
    let (mut ba, mut bb) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let (Ok(na), Ok(nb)) = (fa.read(&mut ba), fb.read(&mut bb)) else { return false };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            return true;
        }
    }
}

fn gather_files<'a>(files: impl Iterator<Item = (u32, &'a mut PathBuf)>, dir: &Path, label: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for (number, file) in files {
        if file.as_os_str().is_empty() || file.starts_with(dir) {
            continue;
        }
        if !file.is_file() {
            problems.push(format!("{label} {number} : fichier introuvable ({})", file.display()));
            continue;
        }
        if let Err(e) = std::fs::create_dir_all(dir) {
            problems.push(format!("{} : {e}", dir.display()));
            break;
        }
        let file_name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| format!("{label}-{number}"));
        // Même nom, contenu différent : on numérote la copie.
        let mut target = dir.join(&file_name);
        let mut n = 2;
        while target.exists() && !same_content(&target, file) {
            let path = Path::new(&file_name);
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            target = dir.join(format!("{stem} {n}{ext}"));
            n += 1;
        }
        if !target.exists()
            && let Err(e) = std::fs::copy(&*file, &target)
        {
            problems.push(format!("{label} {number} : copie impossible ({e})"));
            continue;
        }
        *file = target;
    }
    problems
}

/// Chemin écrit dans le fichier : relatif au dossier du show quand il y est, toujours avec
/// des « / » (que Windows comprend aussi), pour qu'un show passe d'un système à l'autre.
pub(crate) fn relative(file: &Path, show_dir: Option<&Path>) -> PathBuf {
    match show_dir.and_then(|dir| file.strip_prefix(dir).ok()) {
        Some(rel) => {
            let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            PathBuf::from(parts.join("/"))
        }
        None => file.to_path_buf(),
    }
}

/// Chemin en mémoire : complet, à partir du dossier du show. Un chemin relatif peut venir
/// d'un autre système : « / » et « \ » séparent tous deux les dossiers.
pub(crate) fn absolute(file: &Path, show_dir: Option<&Path>) -> PathBuf {
    let text = file.to_string_lossy();
    let relative = !text.is_empty() && !text.starts_with(['/', '\\']) && !file.is_absolute() && text.chars().nth(1) != Some(':');
    match show_dir {
        Some(dir) if relative => text.split(['/', '\\']).filter(|p| !p.is_empty()).fold(dir.to_path_buf(), |path, part| path.join(part)),
        _ => file.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un show enregistré sous Windows s'ouvre sur Mac, et l'inverse.
    #[test]
    fn relative_paths_cross_systems() {
        let dir = Path::new("/tournee");
        assert_eq!(relative(&dir.join("concert-sons").join("pluie.wav"), Some(dir)), PathBuf::from("concert-sons/pluie.wav"));
        assert_eq!(relative(Path::new("/ailleurs/pluie.wav"), Some(dir)), PathBuf::from("/ailleurs/pluie.wav"), "hors du dossier : tel quel");
        let expected = dir.join("concert-sons").join("pluie.wav");
        assert_eq!(absolute(Path::new("concert-sons/pluie.wav"), Some(dir)), expected);
        assert_eq!(absolute(Path::new("concert-sons\\pluie.wav"), Some(dir)), expected, "écrit sous Windows");
        assert_eq!(absolute(Path::new("/sons/pluie.wav"), Some(dir)), PathBuf::from("/sons/pluie.wav"));
        assert_eq!(absolute(Path::new("C:\\sons\\pluie.wav"), Some(dir)), PathBuf::from("C:\\sons\\pluie.wav"), "absolu Windows");
    }
}
