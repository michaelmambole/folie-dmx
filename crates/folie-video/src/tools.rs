//! Où trouver FFmpeg et FFprobe, et ce qu'un clip contient.
//!
//! Folie lance FFmpeg comme un programme à part : il lit presque tous les formats et sait
//! utiliser le décodage matériel. On le cherche, dans l'ordre :
//! - dans le dossier donné par `FOLIE_FFMPEG_DIR` ;
//! - à côté de l'exécutable de Folie (app Mac : `Contents/MacOS`), ou dans son sous-dossier
//!   `ffmpeg` (zip Windows) ;
//! - dans le `PATH`, puis dans les dossiers d'Homebrew et de `/usr/local/bin` (une app
//!   lancée depuis le Finder n'a pas le `PATH` du Terminal).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Ce qu'on sait d'un clip avant de le jouer.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipInfo {
    /// Taille de l'image telle qu'elle s'affiche (rotation comprise).
    pub width: u32,
    pub height: u32,
    /// Durée, en secondes.
    pub duration: f64,
    /// Images par seconde.
    pub fps: f64,
    /// Le clip a une piste son.
    pub has_audio: bool,
    /// Nom du codec vidéo (`h264`, `hevc`, `prores`…).
    pub codec: String,
    /// Une photo (PNG, JPEG, HEIC…) : une seule image, tenue jusqu'à l'arrêt. Durée et
    /// cadence à 0.
    pub still: bool,
}

fn executable(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

/// Dossiers où chercher, dans l'ordre.
fn candidates() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("FOLIE_FFMPEG_DIR") {
        dirs.push(PathBuf::from(dir));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.to_path_buf());
        // Zip Windows : ffmpeg.exe et ffprobe.exe rangés dans un sous-dossier.
        dirs.push(dir.join("ffmpeg"));
        // App Mac : Contents/MacOS/folie-dmx -> Contents/Resources.
        dirs.push(dir.join("../Resources"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    dirs
}

/// Chemin d'un outil de FFmpeg (`ffmpeg`, `ffprobe`), s'il est trouvé.
pub fn tool(name: &str) -> Option<PathBuf> {
    let file = executable(name);
    candidates().into_iter().map(|dir| dir.join(&file)).find(|p| p.is_file())
}

/// FFmpeg est-il là ? Sinon, la vidéo n'est pas disponible.
pub fn available() -> bool {
    tool("ffmpeg").is_some() && tool("ffprobe").is_some()
}

/// Message pour l'utilisateur quand FFmpeg manque.
pub const MISSING: &str = "FFmpeg introuvable : la vidéo a besoin de ffmpeg et ffprobe (fournis avec Folie, ou installés sur le système)";

/// Lance un outil sans fenêtre de console (Windows).
pub fn command(path: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Ce que contient un clip, d'après FFprobe.
pub fn probe(path: &Path) -> Result<ClipInfo, String> {
    let ffprobe = tool("ffprobe").ok_or(MISSING)?;
    let output = command(&ffprobe)
        .args(["-v", "error", "-print_format", "json", "-show_streams", "-show_format"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffprobe : {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{} : {}", path.display(), error.trim()));
    }
    let mut info = parse_probe(&String::from_utf8_lossy(&output.stdout)).map_err(|e| format!("{} : {e}", path.display()))?;
    if info.still {
        // FFprobe donne mal la taille d'une photo : celle d'une tuile pour un HEIC d'iPhone,
        // sans la rotation EXIF. On la décode : sa vraie taille est celle de l'image sortie.
        let frame = crate::decoder::load_image(path, (u32::MAX, u32::MAX))?;
        (info.width, info.height) = (frame.width, frame.height);
    }
    Ok(info)
}

/// `30000/1001` -> 29,97.
fn rate(text: &str) -> Option<f64> {
    let (a, b) = text.split_once('/').unwrap_or((text, "1"));
    let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
    (b > 0.0 && a > 0.0).then_some(a / b)
}

pub(crate) fn parse_probe(json: &str) -> Result<ClipInfo, String> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("réponse de ffprobe illisible : {e}"))?;
    let streams = value["streams"].as_array().cloned().unwrap_or_default();
    let video = streams
        .iter()
        .find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1)
        .ok_or("pas d'image dans ce fichier")?;
    let has_audio = streams.iter().any(|s| s["codec_type"] == "audio");
    // Photo : lue par un format d'image (`png_pipe`, `image2`…), ou une seule image sans
    // durée (HEIC, AVIF, même en tuiles). Un GIF animé a une durée : c'est un clip.
    let format = value["format"]["format_name"].as_str().unwrap_or_default();
    let no_duration = value["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).is_none_or(|d| d <= 0.0);
    let single = video["nb_frames"].as_str().and_then(|n| n.parse::<u64>().ok()).is_some_and(|n| n <= 1);
    let still = format.ends_with("_pipe")
        || format == "image2"
        || (no_duration && single);
    if still {
        let (width, height) = (video["width"].as_u64().unwrap_or(0) as u32, video["height"].as_u64().unwrap_or(0) as u32);
        let codec = video["codec_name"].as_str().unwrap_or("?").to_string();
        return Ok(ClipInfo { width, height, duration: 0.0, fps: 0.0, has_audio: false, codec, still: true });
    }
    let (mut width, mut height) = (video["width"].as_u64().unwrap_or(0) as u32, video["height"].as_u64().unwrap_or(0) as u32);
    if width == 0 || height == 0 {
        return Err("taille d'image inconnue".into());
    }
    // Vidéo de téléphone tournée : FFmpeg la redresse, la taille s'échange.
    let rotation = video["side_data_list"]
        .as_array()
        .and_then(|list| list.iter().find_map(|d| d["rotation"].as_f64()))
        .or_else(|| video["tags"]["rotate"].as_str().and_then(|r| r.parse().ok()))
        .unwrap_or(0.0);
    if (rotation.abs() - 90.0).abs() < 1.0 || (rotation.abs() - 270.0).abs() < 1.0 {
        std::mem::swap(&mut width, &mut height);
    }
    let fps = ["avg_frame_rate", "r_frame_rate"]
        .iter()
        .find_map(|k| video[*k].as_str().and_then(rate))
        .filter(|f| (1.0..=240.0).contains(f))
        .unwrap_or(25.0);
    let duration = [&video["duration"], &value["format"]["duration"]]
        .iter()
        .find_map(|d| d.as_str().and_then(|s| s.parse::<f64>().ok()))
        .filter(|d| *d > 0.0)
        .ok_or("durée inconnue")?;
    let codec = video["codec_name"].as_str().unwrap_or("?").to_string();
    Ok(ClipInfo { width, height, duration, fps, has_audio, codec, still: false })
}

/// La piste son d'un clip, en stéréo entrelacé à `rate` Hz : pour la jouer par le lecteur
/// de sons, l'image suivant sa position. Vide si le clip n'a pas de son.
pub fn audio(path: &Path, rate: u32) -> Result<Vec<f32>, String> {
    let ffmpeg = tool("ffmpeg").ok_or(MISSING)?;
    let output = command(&ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
        .arg(path)
        .args(["-vn", "-sn", "-dn", "-ac", "2", "-ar", &rate.to_string(), "-f", "f32le", "-"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg : {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        // Pas de piste son : rien à jouer, ce n'est pas une erreur.
        if error.contains("does not contain any stream") || error.contains("Output file is empty") {
            return Ok(Vec::new());
        }
        return Err(format!("{} : {}", path.display(), error.trim()));
    }
    Ok(output.stdout.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_photos() {
        let png = r#"{"streams":[{"codec_type":"video","codec_name":"png","width":640,"height":480}],"format":{"format_name":"png_pipe"}}"#;
        let info = parse_probe(png).unwrap();
        assert!(info.still && !info.has_audio);
        assert_eq!((info.width, info.height, info.duration), (640, 480, 0.0));
        let jpeg = r#"{"streams":[{"codec_type":"video","codec_name":"mjpeg","width":8,"height":8,"duration":"0.04"}],
            "format":{"format_name":"image2","duration":"0.04"}}"#;
        assert!(parse_probe(jpeg).unwrap().still);
        // HEIC d'iPhone : des tuiles d'une image chacune, sans durée.
        let heic = r#"{"streams":[{"codec_type":"video","codec_name":"hevc","width":512,"height":512,"nb_frames":"1"}],
            "format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2"}}"#;
        assert!(parse_probe(heic).unwrap().still);
        // GIF animé : il dure, c'est un clip.
        let gif = r#"{"streams":[{"codec_type":"video","codec_name":"gif","width":8,"height":8,"avg_frame_rate":"10/1","duration":"2.0"}],
            "format":{"format_name":"gif","duration":"2.0"}}"#;
        assert!(!parse_probe(gif).unwrap().still);
    }

    #[test]
    fn reads_ffprobe_answers() {
        let json = r#"{"streams":[
            {"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"avg_frame_rate":"30000/1001","duration":"12.5"},
            {"codec_type":"audio","codec_name":"aac"}],
            "format":{"duration":"12.6"}}"#;
        let info = parse_probe(json).unwrap();
        assert_eq!((info.width, info.height, info.codec.as_str()), (1920, 1080, "h264"));
        assert!((info.fps - 29.97).abs() < 0.01);
        assert_eq!(info.duration, 12.5);
        assert!(info.has_audio);

        let phone = r#"{"streams":[{"codec_type":"video","width":1920,"height":1080,"avg_frame_rate":"0/0","r_frame_rate":"30/1",
            "side_data_list":[{"rotation":-90}]}],"format":{"duration":"3"}}"#;
        let info = parse_probe(phone).unwrap();
        assert_eq!((info.width, info.height, info.fps, info.has_audio), (1080, 1920, 30.0, false));

        assert!(parse_probe(r#"{"streams":[{"codec_type":"audio"}],"format":{"duration":"3"}}"#).is_err());
    }
}
