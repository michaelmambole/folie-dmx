//! Fabrique l'archive des fiches QLC+ de Folie (voir `scripts/qlcplus-sync.sh`) : les fiches
//! `.qxf` d'appareils absents d'Open Fixture Library, converties au format OFL.
//! `qlc_pack <resources/fixtures de QLC+> <ofl.zip> <qlcplus.zip> <rapport.md> <source> <date>`

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use folie_fixture::archive::{self, Archive};
use folie_fixture::library::slug;

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "qxf") {
            out.push(path);
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, ofl, output, report_path, source, date] = &args[..] else {
        eprintln!("usage : qlc_pack <resources/fixtures> <ofl.zip> <qlcplus.zip> <rapport.md> <source> <date>");
        return ExitCode::FAILURE;
    };
    let ofl = match Archive::open_file(Path::new(ofl)) {
        Ok(archive) => archive.index,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    // Appareils déjà dans OFL : même clé, ou même constructeur et même modèle une fois
    // simplifiés, sans tirets (« MAC250 Krypton » = « Mac 250 Krypton »).
    let compact = |key: &str| key.replace('-', "");
    let mut known: BTreeSet<String> = ofl.fixtures.iter().map(|f| compact(&f.key)).collect();
    for fixture in &ofl.fixtures {
        let manufacturer_key = fixture.key.split('/').next().unwrap_or_default();
        let manufacturer = ofl.manufacturers.get(manufacturer_key).map(String::as_str).unwrap_or(manufacturer_key);
        known.insert(compact(&format!("{}/{}", slug(manufacturer), slug(&fixture.name))));
    }

    let mut files = Vec::new();
    walk(Path::new(input), &mut files);
    files.sort();
    let mut manufacturers: BTreeMap<String, String> = BTreeMap::new();
    let mut packed = Vec::new();
    let (mut in_ofl, mut duplicates, mut without_heads) = (Vec::new(), Vec::new(), 0);
    let mut failed = Vec::new();
    let mut seen = BTreeSet::new();
    for path in &files {
        let name = path.strip_prefix(input).unwrap_or(path).display().to_string();
        let xml = match std::fs::read_to_string(path) {
            Ok(xml) => xml,
            Err(e) => {
                failed.push((name, e.to_string()));
                continue;
            }
        };
        let converted = match folie_fixture::qxf::convert(&xml) {
            Ok(c) => c,
            Err(e) => {
                failed.push((name, e));
                continue;
            }
        };
        let manufacturer_key = slug(&converted.manufacturer);
        let key = format!("{manufacturer_key}/{}", slug(&converted.name));
        if manufacturer_key.is_empty() || key.ends_with('/') {
            failed.push((name, "constructeur ou modèle vide".into()));
            continue;
        }
        if known.contains(&compact(&key)) {
            in_ofl.push(key);
            continue;
        }
        if !seen.insert(compact(&key)) {
            duplicates.push(key);
            continue;
        }
        if !converted.warnings.is_empty() {
            without_heads += 1;
        }
        // Nom du constructeur d'OFL quand il y est déjà : une seule entrée dans les listes.
        let display = ofl.manufacturers.get(&manufacturer_key).cloned().unwrap_or(converted.manufacturer.clone());
        manufacturers.insert(manufacturer_key, display);
        packed.push((format!("{key}.json"), converted.ofl_json));
    }
    let names: serde_json::Map<String, serde_json::Value> =
        manufacturers.into_iter().map(|(k, v)| (k, serde_json::json!({ "name": v }))).collect();
    packed.push(("manufacturers.json".into(), serde_json::Value::Object(names).to_string()));

    let (bytes, report) = match archive::pack(packed, source, date) {
        Ok(result) => result,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let mut text = report.markdown().replacen(
        "# Fiches Open Fixture Library : rapport de lecture",
        "# Fiches QLC+ converties : rapport",
        1,
    );
    text.push_str(&format!(
        "\n## Conversion\n\n- {} fiches QLC+ lues\n- {} déjà dans Open Fixture Library (non reprises)\n- {} en double (même constructeur et même modèle)\n- {} dont les cellules (`Head`) ne sont pas reprises\n- {} non converties\n",
        files.len(),
        in_ofl.len(),
        duplicates.len(),
        without_heads,
        failed.len()
    ));
    for (name, reason) in &failed {
        text.push_str(&format!("  - `{name}` : {reason}\n"));
    }
    if let Err(e) = std::fs::write(output, &bytes).and_then(|_| std::fs::write(report_path, text)) {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    println!(
        "{} fiches QLC+ : {} retenues, {} déjà dans OFL, {} en double, {} écartées ; {} Ko",
        files.len(),
        report.included,
        in_ofl.len(),
        duplicates.len(),
        failed.len() + report.failed.len(),
        bytes.len() / 1024
    );
    ExitCode::SUCCESS
}
