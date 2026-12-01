//! Convertit toutes les fiches QLC+ d'un dossier et dit combien Folie sait lire :
//! `qxf_check <dossier resources/fixtures de QLC+>`.

use std::path::Path;

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "qxf") {
            out.push(path);
        }
    }
}

fn main() {
    let root = std::env::args().nth(1).expect("dossier");
    let mut files = Vec::new();
    walk(Path::new(&root), &mut files);
    let (mut ok, mut partial, mut failed) = (0, 0, 0);
    for path in &files {
        let xml = std::fs::read_to_string(path).unwrap_or_default();
        let result = folie_fixture::qxf::convert(&xml).and_then(|c| {
            folie_fixture::ofl::parse(&c.ofl_json, "qlc/essai", &c.manufacturer).map_err(|e| e.to_string())
        });
        match result {
            Ok(f) if f.warnings.is_empty() => ok += 1,
            Ok(f) => {
                partial += 1;
                println!("PARTIEL {} : {}", path.display(), f.warnings.join(" ; "));
            }
            Err(e) => {
                failed += 1;
                println!("ÉCHEC {} : {e}", path.display());
            }
        }
    }
    println!("{} fiches : {ok} complètes, {partial} avec des modes écartés, {failed} illisibles", files.len());
}
