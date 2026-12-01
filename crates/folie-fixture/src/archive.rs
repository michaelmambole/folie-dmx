//! Bibliothèque Open Fixture Library en archive : un zip qui garde les fiches OFL telles
//! quelles (`<constructeur>/<modèle>.json`) avec un index (`folie-index.json`) : nom,
//! constructeur et modes de chaque fiche. Folie lit l'index au démarrage et n'ouvre une
//! fiche que lorsqu'on s'en sert : la bibliothèque compte des centaines d'appareils.
//!
//! L'archive est fabriquée par [`pack`] à partir d'une copie d'OFL (dossier `fixtures/` du
//! dépôt, ou `download.ofl` du site) : seules les fiches que Folie sait lire y entrent, et un
//! [`Report`] dit lesquelles ont été écartées et pourquoi.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::ofl;

/// Nom de l'archive, dans la bibliothèque livrée comme dans celle de l'utilisateur.
pub const ARCHIVE_FILE: &str = "ofl.zip";
/// Fiches QLC+ converties, livrées avec Folie (même format).
pub const QLC_ARCHIVE_FILE: &str = "qlcplus.zip";
/// Index rangé dans l'archive.
pub const INDEX_FILE: &str = "folie-index.json";
const FORMAT: u32 = 1;

/// Index de l'archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Index {
    pub format: u32,
    /// D'où viennent les fiches : « github.com/OpenLightingProject/open-fixture-library @ d4cc0dd »…
    pub source: String,
    /// Date de la copie, AAAA-MM-JJ : la plus récente des deux archives (livrée,
    /// téléchargée par l'utilisateur) est utilisée.
    pub date: String,
    /// Clé du constructeur -> nom affiché.
    pub manufacturers: BTreeMap<String, String>,
    pub fixtures: Vec<IndexEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexEntry {
    /// "martin/mac-aura"
    pub key: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    pub modes: Vec<ModeSummary>,
}

/// Ce qu'on sait d'un mode sans lire la fiche : son nom et son nombre de canaux.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeSummary {
    pub name: String,
    pub channels: u16,
}

/// Bilan de la fabrication d'une archive.
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub source: String,
    pub date: String,
    /// Fiches retenues.
    pub included: usize,
    /// Fiches illisibles pour Folie : (clé, raison).
    pub failed: Vec<(String, String)>,
    /// Fiches retenues dont certains modes sont écartés : (clé, raisons).
    pub partial: Vec<(String, Vec<String>)>,
    /// Anciennes clés qui renvoient vers une autre fiche (`redirectTo`) : (clé, cible).
    pub redirects: Vec<(String, String)>,
}

impl Report {
    /// Rapport lisible, en Markdown.
    pub fn markdown(&self) -> String {
        let mut out = String::new();
        out.push_str("# Fiches Open Fixture Library : rapport de lecture\n\n");
        out.push_str(&format!("Source : {}  \nDate : {}\n\n", self.source, self.date));
        out.push_str(&format!(
            "- {} fiches retenues, dont {} avec des modes écartés\n- {} fiches illisibles pour Folie\n- {} redirections (anciens noms, non reprises)\n",
            self.included,
            self.partial.len(),
            self.failed.len(),
            self.redirects.len()
        ));
        if !self.failed.is_empty() {
            out.push_str("\n## Fiches écartées\n\n");
            for (key, reason) in &self.failed {
                out.push_str(&format!("- `{key}` : {reason}\n"));
            }
        }
        if !self.partial.is_empty() {
            out.push_str("\n## Modes écartés\n\n");
            for (key, reasons) in &self.partial {
                out.push_str(&format!("- `{key}` : {}\n", reasons.join(" ; ")));
            }
        }
        if !self.redirects.is_empty() {
            out.push_str("\n## Redirections\n\n");
            for (key, target) in &self.redirects {
                out.push_str(&format!("- `{key}` → `{target}`\n"));
            }
        }
        out
    }
}

/// Fabrique l'archive à partir des fichiers d'une copie d'OFL : (chemin relatif, texte).
/// `manufacturers.json` donne les noms des constructeurs ; les autres fichiers sont rangés
/// sous `<constructeur>/<modèle>.json`, tout le reste est ignoré.
pub fn pack(
    files: impl IntoIterator<Item = (String, String)>,
    source: &str,
    date: &str,
) -> Result<(Vec<u8>, Report), String> {
    let mut manufacturers = BTreeMap::new();
    let mut fixtures = BTreeMap::new();
    for (path, text) in files {
        let path = path.replace('\\', "/");
        let path = path.trim_start_matches("./");
        if path == "manufacturers.json" {
            let map: serde_json::Map<String, serde_json::Value> =
                serde_json::from_str(&text).map_err(|e| format!("manufacturers.json illisible : {e}"))?;
            manufacturers = map
                .into_iter()
                .filter_map(|(key, v)| Some((key, v.get("name")?.as_str()?.to_string())))
                .collect();
            continue;
        }
        let Some(stem) = path.strip_suffix(".json") else { continue };
        let parts: Vec<&str> = stem.split('/').collect();
        if let [manufacturer, model] = parts[..]
            && !manufacturer.is_empty()
            && !model.is_empty()
        {
            fixtures.insert(format!("{manufacturer}/{model}"), text);
        }
    }
    if fixtures.is_empty() {
        return Err("aucune fiche trouvée dans la copie d'Open Fixture Library".into());
    }

    let mut report = Report { source: source.into(), date: date.into(), ..Report::default() };
    let mut index = Index {
        format: FORMAT,
        source: source.into(),
        date: date.into(),
        manufacturers: BTreeMap::new(),
        fixtures: Vec::new(),
    };
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (key, text) in &fixtures {
        let manufacturer_key = key.split('/').next().unwrap_or_default();
        let manufacturer = manufacturers
            .get(manufacturer_key)
            .cloned()
            .unwrap_or_else(|| crate::library::manufacturer_name(manufacturer_key));
        if let Some(target) = redirect(text) {
            report.redirects.push((key.clone(), target));
            continue;
        }
        let fixture = match ofl::parse(text, key, &manufacturer) {
            Ok(fixture) => fixture,
            Err(err) => {
                report.failed.push((key.clone(), err.to_string()));
                continue;
            }
        };
        if !fixture.warnings.is_empty() {
            report.partial.push((key.clone(), fixture.warnings.clone()));
        }
        index.manufacturers.insert(manufacturer_key.to_string(), manufacturer);
        index.fixtures.push(IndexEntry {
            key: key.clone(),
            name: fixture.name.clone(),
            categories: fixture.categories.clone(),
            modes: fixture
                .modes
                .iter()
                .map(|m| ModeSummary { name: m.name.clone(), channels: m.footprint })
                .collect(),
        });
        zip.start_file(format!("{key}.json"), options).map_err(|e| e.to_string())?;
        zip.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        report.included += 1;
    }
    let index_text = serde_json::to_string(&index).map_err(|e| e.to_string())?;
    zip.start_file(INDEX_FILE, options).map_err(|e| e.to_string())?;
    zip.write_all(index_text.as_bytes()).map_err(|e| e.to_string())?;
    let bytes = zip.finish().map_err(|e| e.to_string())?.into_inner();
    Ok((bytes, report))
}

/// Fiche de redirection d'OFL : `{"name": …, "redirectTo": "autre/fiche", "reason": …}`.
fn redirect(text: &str) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Redirect {
        redirect_to: String,
    }
    serde_json::from_str::<Redirect>(text).ok().map(|r| r.redirect_to)
}

/// Archive à partir d'un dossier : le dossier `fixtures/` du dépôt OFL.
pub fn pack_dir(root: &Path, source: &str, date: &str) -> Result<(Vec<u8>, Report), String> {
    let mut files = Vec::new();
    let manufacturers = std::fs::read_dir(root).map_err(|e| format!("{} : {e}", root.display()))?;
    for entry in manufacturers.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_file() && name == "manufacturers.json" {
            files.push((name, std::fs::read_to_string(&path).map_err(|e| format!("{} : {e}", path.display()))?));
        } else if path.is_dir() {
            for file in std::fs::read_dir(&path).map_err(|e| e.to_string())?.flatten() {
                let file_name = file.file_name().to_string_lossy().into_owned();
                if file_name.ends_with(".json") {
                    let text = std::fs::read_to_string(file.path()).map_err(|e| format!("{file_name} : {e}"))?;
                    files.push((format!("{name}/{file_name}"), text));
                }
            }
        }
    }
    pack(files, source, date)
}

/// Archive à partir d'un zip d'OFL : `https://open-fixture-library.org/download.ofl`.
pub fn pack_zip(bytes: &[u8], source: &str, date: &str) -> Result<(Vec<u8>, Report), String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("archive OFL illisible : {e}"))?;
    let mut files = Vec::new();
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = file.name().map_err(|e| e.to_string())?.to_string();
        if !file.is_file() || !name.ends_with(".json") {
            continue;
        }
        let mut text = String::new();
        file.read_to_string(&mut text).map_err(|e| format!("{name} : {e}"))?;
        files.push((name, text));
    }
    pack(files, source, date)
}

/// Range une archive dans la bibliothèque de l'utilisateur (`<dossier>/ofl.zip`), après
/// avoir vérifié qu'elle s'ouvre. Les fiches personnelles, à côté, ne sont pas touchées.
pub fn install(user_root: &Path, bytes: Vec<u8>) -> Result<Index, String> {
    let index = Archive::open(bytes.clone())?.index;
    std::fs::create_dir_all(user_root).map_err(|e| format!("{} : {e}", user_root.display()))?;
    let path = user_root.join(ARCHIVE_FILE);
    let tmp = path.with_extension("zip.tmp");
    std::fs::write(&tmp, bytes)
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("{} : {e}", path.display()))?;
    Ok(index)
}

/// Archive ouverte : l'index est lu une fois, les fiches à la demande.
pub struct Archive {
    pub index: Index,
    zip: Mutex<zip::ZipArchive<Cursor<Vec<u8>>>>,
}

impl std::fmt::Debug for Archive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Archive").field("source", &self.index.source).field("date", &self.index.date).finish()
    }
}

impl Archive {
    pub fn open(bytes: Vec<u8>) -> Result<Self, String> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("archive illisible : {e}"))?;
        let text = read_entry(&mut zip, INDEX_FILE)?;
        let index: Index = serde_json::from_str(&text).map_err(|e| format!("index illisible : {e}"))?;
        if index.format > FORMAT {
            return Err(format!("archive faite par une version plus récente de Folie (format {})", index.format));
        }
        Ok(Self { index, zip: Mutex::new(zip) })
    }

    pub fn open_file(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{} : {e}", path.display()))?;
        Self::open(bytes).map_err(|e| format!("{} : {e}", path.display()))
    }

    /// Texte OFL de la fiche.
    pub fn read(&self, key: &str) -> Result<String, String> {
        let mut zip = self.zip.lock().unwrap_or_else(|e| e.into_inner());
        read_entry(&mut zip, &format!("{key}.json"))
    }
}

fn read_entry(zip: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Result<String, String> {
    let mut file = zip.by_name(name).map_err(|e| format!("{name} : {e}"))?;
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(|e| format!("{name} : {e}"))?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAR: &str = r#"{
        "name": "Par RGB",
        "categories": ["Color Changer"],
        "availableChannels": {
            "Red": {"capability": {"type": "ColorIntensity", "color": "Red"}},
            "Green": {"capability": {"type": "ColorIntensity", "color": "Green"}},
            "Blue": {"capability": {"type": "ColorIntensity", "color": "Blue"}}
        },
        "modes": [{"name": "3-channel", "channels": ["Red", "Green", "Blue"]}]
    }"#;

    #[test]
    fn packs_readable_fixtures_and_reports_the_others() {
        let files = vec![
            ("manufacturers.json".to_string(), r#"{"acme": {"name": "ACME Light"}, "$schema": "x"}"#.to_string()),
            ("acme/par-rgb.json".to_string(), PAR.to_string()),
            ("acme/cassee.json".to_string(), r#"{"name": "Cassée", "modes": []}"#.to_string()),
            ("acme/ancien.json".to_string(), r#"{"name": "Ancien", "redirectTo": "acme/par-rgb", "reason": "SameAsDifferentBrand"}"#.to_string()),
            ("README.md".to_string(), "rien".to_string()),
        ];
        let (bytes, report) = pack(files, "essai", "2026-12-01").unwrap();
        assert_eq!(report.included, 1);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(report.redirects, vec![("acme/ancien".to_string(), "acme/par-rgb".to_string())]);
        assert!(report.markdown().contains("`acme/cassee`"));

        let archive = Archive::open(bytes).unwrap();
        assert_eq!(archive.index.date, "2026-12-01");
        assert_eq!(archive.index.manufacturers["acme"], "ACME Light");
        let entry = &archive.index.fixtures[0];
        assert_eq!((entry.key.as_str(), entry.name.as_str()), ("acme/par-rgb", "Par RGB"));
        assert_eq!(entry.modes, vec![ModeSummary { name: "3-channel".into(), channels: 3 }]);
        assert_eq!(archive.read("acme/par-rgb").unwrap(), PAR, "fiche gardée telle quelle");
        assert!(archive.read("acme/cassee").is_err());
    }
}
