//! Fabrique les vignettes de gobos livrées avec Folie (voir `scripts/gobos-sync.sh`) :
//! les images que désignent les fiches de la bibliothèque, rasterisées et réduites.
//!
//! `gobo_pack <resources/gobos d'OFL> <resources/gobos de QLC+> <dossier library> <gobos.zip> [planche.png]`
//!
//! Clés : « gobos/<nom> » -> `<OFL>/<nom>.svg|png` ; « qlcplus/<dossier>/<nom> » ->
//! `<QLC+>/<dossier>/<nom>.svg|png`. La planche, facultative, montre toutes les vignettes
//! sur fond gris pour les vérifier d'un coup d'œil.

use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use folie_fixture::gobo;

/// Clés « resource » d'un texte de fiche.
fn resources(text: &str, out: &mut BTreeSet<String>) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else { return };
    let mut stack = vec![&value];
    while let Some(value) = stack.pop() {
        match value {
            serde_json::Value::Object(map) => {
                for (key, child) in map {
                    match (key.as_str(), child) {
                        ("resource", serde_json::Value::String(r)) => {
                            out.insert(r.clone());
                        }
                        ("resource", serde_json::Value::Object(o)) if !o.contains_key("image") => {
                            out.extend(o.get("key").and_then(|k| k.as_str()).map(String::from));
                        }
                        _ => stack.push(child),
                    }
                }
            }
            serde_json::Value::Array(items) => stack.extend(items),
            _ => {}
        }
    }
}

fn zip_resources(path: &Path, out: &mut BTreeSet<String>) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| e.to_string())?;
        let mut text = String::new();
        if file.read_to_string(&mut text).is_ok() {
            resources(&text, out);
        }
    }
    Ok(())
}

fn dir_resources(dir: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            dir_resources(&path, out);
        } else if path.extension().is_some_and(|e| e == "json")
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            resources(&text, out);
        }
    }
}

/// Fichier source d'une clé.
fn source(key: &str, ofl: &Path, qlc: &Path) -> Option<PathBuf> {
    let (root, rest) = match key.strip_prefix("gobos/") {
        Some(rest) => (ofl, rest),
        None => (qlc, key.strip_prefix("qlcplus/")?),
    };
    if rest.contains("..") {
        return None;
    }
    // « gobos/aliases/qlcplus/Chauvet/gobo00045.svg » : renvoi vers une image d'OFL.
    if let Some((list, name)) = rest.strip_prefix("aliases/").and_then(|r| r.split_once('/')) {
        let aliases: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(ofl.join(format!("aliases/{list}.json"))).ok()?).ok()?;
        return source(&format!("gobos/{}", aliases.get(name)?.as_str()?), ofl, qlc);
    }
    ["svg", "png"].iter().map(|ext| root.join(format!("{rest}.{ext}"))).find(|p| p.is_file())
}

fn rasterize(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if path.extension().is_some_and(|e| e == "png") {
        return gobo::thumbnail(&bytes);
    }
    let tree = resvg::usvg::Tree::from_data(&bytes, &resvg::usvg::Options::default()).map_err(|e| e.to_string())?;
    // Rendu à 4 fois la taille finale, réduit ensuite : bords propres.
    let side = gobo::SIZE * 4;
    let size = tree.size();
    let scale = side as f32 / size.width().max(size.height());
    let (width, height) = ((size.width() * scale).ceil() as u32, (size.height() * scale).ceil() as u32);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width.max(1), height.max(1)).ok_or("image vide")?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    gobo::thumbnail_rgba(pixmap.width(), pixmap.height(), rgba)
}

/// Planche de contrôle : vignettes côte à côte sur fond gris.
fn sheet(images: &[(String, Vec<u8>)], path: &Path) -> Result<(), String> {
    let columns = 16u32;
    let cell = gobo::SIZE + 8;
    let rows = (images.len() as u32).div_ceil(columns).max(1);
    let mut out = image::RgbaImage::from_pixel(columns * cell, rows * cell, image::Rgba([90, 90, 90, 255]));
    for (i, (_, png)) in images.iter().enumerate() {
        let thumb = image::load_from_memory(png).map_err(|e| e.to_string())?.into_rgba8();
        let (x, y) = ((i as u32 % columns) * cell + 4, (i as u32 / columns) * cell + 4);
        image::imageops::overlay(&mut out, &thumb, i64::from(x), i64::from(y));
    }
    out.save(path).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (ofl, qlc, library, output, sheet_path) = match &args[..] {
        [a, b, c, d] => (a, b, c, d, None),
        [a, b, c, d, e] => (a, b, c, d, Some(e)),
        _ => {
            eprintln!("usage : gobo_pack <gobos OFL> <gobos QLC+> <library> <gobos.zip> [planche.png]");
            return ExitCode::FAILURE;
        }
    };
    let (ofl, qlc, library) = (Path::new(ofl), Path::new(qlc), Path::new(library));

    let mut keys = BTreeSet::new();
    for archive in [folie_fixture::archive::ARCHIVE_FILE, folie_fixture::archive::QLC_ARCHIVE_FILE] {
        if let Err(e) = zip_resources(&library.join(archive), &mut keys) {
            eprintln!("{archive} : {e}");
            return ExitCode::FAILURE;
        }
    }
    dir_resources(library, &mut keys);

    let mut images = Vec::new();
    let mut missing = Vec::new();
    for key in &keys {
        match source(key, ofl, qlc).ok_or_else(|| "fichier introuvable".to_string()).and_then(|p| rasterize(&p)) {
            Ok(png) => images.push((key.clone(), png)),
            Err(e) => missing.push(format!("{key} : {e}")),
        }
    }
    for line in &missing {
        eprintln!("écarté : {line}");
    }
    let bytes = match gobo::pack(images.clone()) {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = std::fs::write(output, &bytes) {
        eprintln!("{output} : {e}");
        return ExitCode::FAILURE;
    }
    if let Some(path) = sheet_path
        && let Err(e) = sheet(&images, Path::new(path))
    {
        eprintln!("{path} : {e}");
    }
    println!("{} images ({} Ko), {} écartées", images.len(), bytes.len() / 1024, missing.len());
    ExitCode::SUCCESS
}
