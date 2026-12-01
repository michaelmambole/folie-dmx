use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::FixtureType;
use crate::gobo;
use crate::archive::{ARCHIVE_FILE, Archive, ModeSummary, QLC_ARCHIVE_FILE};
use crate::ofl;

/// D'où vient une fiche. Une fiche de Folie remplace la fiche OFL de même clé, une fiche
/// de l'utilisateur remplace les deux.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// Fiche de Q Light Controller Plus convertie, pour un appareil absent d'OFL
    /// (`qlcplus.zip`, livrée avec Folie).
    Qlc,
    /// Open Fixture Library, lue dans l'archive.
    Ofl,
    /// Écrite pour Folie, livrée avec lui (`library/<constructeur>/<modèle>.json`).
    Folie,
    /// Bibliothèque de l'utilisateur (fiches importées ou modifiées).
    User,
}

/// Une fiche de la bibliothèque. Son résumé (nom, constructeur, modes) est connu d'avance ;
/// la fiche complète n'est lue qu'à la première demande.
#[derive(Debug)]
pub struct Entry {
    /// "constructeur/modèle"
    pub key: String,
    pub manufacturer: String,
    pub name: String,
    pub categories: Vec<String>,
    pub modes: Vec<ModeSummary>,
    pub origin: Origin,
    /// Texte de recherche : constructeur et nom, en minuscules sans accents.
    search: String,
    archive: Option<Arc<Archive>>,
    /// Images livrées, ajoutées à la fiche quand on la lit.
    gobos: Option<Arc<gobo::Archive>>,
    fixture: OnceLock<Result<Arc<FixtureType>, String>>,
}

impl Entry {
    fn loaded(fixture: FixtureType, origin: Origin) -> Self {
        Self {
            key: fixture.key.clone(),
            manufacturer: fixture.manufacturer.clone(),
            name: fixture.name.clone(),
            categories: fixture.categories.clone(),
            modes: fixture.modes.iter().map(|m| ModeSummary { name: m.name.clone(), channels: m.footprint }).collect(),
            origin,
            search: search_text(&fixture.manufacturer, &fixture.name, &fixture.short_name),
            archive: None,
            gobos: None,
            fixture: OnceLock::from(Ok(Arc::new(fixture))),
        }
    }

    pub fn display_name(&self) -> String {
        format!("{} {}", self.manufacturer, self.name)
    }

    /// La fiche complète, lue à la première demande.
    pub fn fixture(&self) -> Result<&Arc<FixtureType>, &str> {
        self.fixture
            .get_or_init(|| {
                let archive = self.archive.as_ref().ok_or("fiche absente")?;
                let json = archive.read(&self.key)?;
                let json = with_gobos(json, self.gobos.as_deref());
                ofl::parse(&json, &self.key, &self.manufacturer).map(Arc::new).map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(String::as_str)
    }

    /// La fiche répond-elle à tous les mots de la recherche ? Un nombre désigne un nombre
    /// de canaux (« 12 », « 12ch », « 12c ») ou un morceau du nom (« 600 » de « Robin 600 »).
    pub fn matches(&self, words: &[String]) -> bool {
        words.iter().all(|word| {
            let digits = word.strip_suffix("ch").or_else(|| word.strip_suffix('c')).unwrap_or(word);
            let channels = digits.parse::<u16>().ok();
            self.search.contains(word.as_str()) || channels.is_some_and(|n| self.modes.iter().any(|m| m.channels == n))
        })
    }
}

/// Mots d'une recherche, dans la même forme que le texte de recherche des fiches.
pub fn search_words(query: &str) -> Vec<String> {
    query.split_whitespace().map(fold).filter(|w| !w.is_empty()).collect()
}

fn search_text(manufacturer: &str, name: &str, short_name: &str) -> String {
    let mut text = format!("{} {}", fold(manufacturer), fold(name));
    if !short_name.is_empty() && short_name != name {
        text.push(' ');
        text.push_str(&fold(short_name));
    }
    // « Générique » se trouve aussi en tapant « generic ».
    if text.starts_with("generique ") {
        text.push_str(" generic");
    }
    text
}

/// Minuscules, sans accents ; les séparateurs deviennent des espaces.
fn fold(text: &str) -> String {
    slug(text).replace('-', " ")
}

/// Origine de l'archive OFL utilisée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OflInfo {
    pub source: String,
    pub date: String,
    pub fixtures: usize,
    /// Archive téléchargée par l'utilisateur (sinon, celle livrée avec Folie).
    pub downloaded: bool,
}

/// Ensemble des types de fixtures disponibles, triés par constructeur puis par nom
/// (le constructeur « Générique » en tête).
#[derive(Debug, Default, Clone)]
pub struct Library {
    entries: Vec<Arc<Entry>>,
    by_key: HashMap<String, usize>,
    ofl: Option<OflInfo>,
    /// Images de gobos livrées (`gobos.zip`).
    gobos: Option<Arc<gobo::Archive>>,
}

/// Fichier qui n'a pas pu être importé, avec la raison.
#[derive(Debug, Clone)]
pub struct LoadError {
    pub path: PathBuf,
    pub message: String,
}

/// Noms des constructeurs, au format OFL : `{"martin": {"name": "Martin"}, …}`.
const MANUFACTURERS_FILE: &str = "manufacturers.json";

/// Constructeur des fiches génériques de Folie, en tête de liste.
pub const GENERIC: &str = "Générique";

impl Library {
    /// Charge `<dossier>/<constructeur>/<modèle>.json`, et l'archive OFL du dossier s'il y en a
    /// une. Un fichier invalide n'empêche pas de charger les autres : il est signalé dans la
    /// liste d'erreurs.
    pub fn load_dir(root: &Path) -> (Self, Vec<LoadError>) {
        Self::load(root, None)
    }

    /// Bibliothèque livrée, puis celle de l'utilisateur. Par priorité croissante : l'archive
    /// OFL (la plus récente de celle livrée et de celle téléchargée par l'utilisateur), les
    /// fiches de Folie, puis celles de l'utilisateur : une fiche de l'utilisateur remplace la
    /// fiche livrée de même clé (c'est ainsi qu'on corrige une fiche).
    pub fn load(builtin: &Path, user: Option<&Path>) -> (Self, Vec<LoadError>) {
        let mut errors = Vec::new();
        let user = user.filter(|dir| dir.is_dir());
        let mut by_key: BTreeMap<String, Entry> = BTreeMap::new();

        let gobos_path = builtin.join(gobo::ARCHIVE_FILE);
        let gobos = gobos_path.is_file().then(|| gobo::Archive::open_file(&gobos_path)).and_then(|r| match r {
            Ok(archive) => Some(Arc::new(archive)),
            Err(message) => {
                errors.push(LoadError { path: gobos_path.clone(), message });
                None
            }
        });

        // Fiches QLC+ converties : les moins prioritaires.
        let qlc_path = builtin.join(QLC_ARCHIVE_FILE);
        if qlc_path.is_file() {
            match Archive::open_file(&qlc_path) {
                Ok(archive) => add_archive(Arc::new(archive), Origin::Qlc, &gobos, &mut by_key),
                Err(message) => errors.push(LoadError { path: qlc_path, message }),
            }
        }

        let mut ofl = None;
        let mut archives = Vec::new();
        for (dir, downloaded) in [(Some(builtin), false), (user, true)] {
            let Some(path) = dir.map(|d| d.join(ARCHIVE_FILE)).filter(|p| p.is_file()) else { continue };
            match Archive::open_file(&path) {
                Ok(archive) => archives.push((archive, downloaded)),
                Err(message) => errors.push(LoadError { path, message }),
            }
        }
        // La plus récente ; à date égale, celle de l'utilisateur.
        if let Some((archive, downloaded)) = archives.into_iter().max_by(|a, b| a.0.index.date.cmp(&b.0.index.date)) {
            let archive = Arc::new(archive);
            add_archive(archive.clone(), Origin::Ofl, &gobos, &mut by_key);
            ofl = Some(OflInfo {
                source: archive.index.source.clone(),
                date: archive.index.date.clone(),
                fixtures: archive.index.fixtures.len(),
                downloaded,
            });
        }

        load_into(builtin, Origin::Folie, gobos.as_deref(), &mut by_key, &mut errors);
        if let Some(user) = user {
            load_into(user, Origin::User, gobos.as_deref(), &mut by_key, &mut errors);
        }
        let mut entries: Vec<_> = by_key.into_values().map(Arc::new).collect();
        entries.sort_by_cached_key(|e| (e.manufacturer != GENERIC, e.manufacturer.to_lowercase(), e.name.to_lowercase()));
        let by_key = entries.iter().enumerate().map(|(i, e)| (e.key.clone(), i)).collect();
        (Self { entries, by_key, ofl, gobos }, errors)
    }

    /// Toutes les fiches, dans l'ordre d'affichage.
    pub fn entries(&self) -> &[Arc<Entry>] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entry(&self, key: &str) -> Option<&Arc<Entry>> {
        self.by_key.get(key).map(|&i| &self.entries[i])
    }

    /// Rang de la fiche dans [`Self::entries`].
    pub fn position(&self, key: &str) -> Option<usize> {
        self.by_key.get(key).copied()
    }

    /// Rangs des fiches qui répondent à la recherche (constructeur, modèle, nombre de canaux).
    pub fn search(&self, query: &str) -> Vec<usize> {
        let words = search_words(query);
        (0..self.entries.len()).filter(|&i| self.entries[i].matches(&words)).collect()
    }

    /// La fiche vient-elle de la bibliothèque de l'utilisateur ?
    pub fn is_user(&self, key: &str) -> bool {
        self.entry(key).is_some_and(|e| e.origin == Origin::User)
    }

    /// Nombre de fiches d'une origine.
    pub fn count(&self, origin: Origin) -> usize {
        self.entries.iter().filter(|e| e.origin == origin).count()
    }

    /// Archive OFL utilisée, s'il y en a une.
    pub fn ofl(&self) -> Option<&OflInfo> {
        self.ofl.as_ref()
    }

    /// Constructeurs connus (noms affichés), pour proposer un choix à l'import.
    pub fn manufacturers(&self) -> Vec<String> {
        let names: BTreeSet<&str> = self.entries.iter().map(|f| f.manufacturer.as_str()).collect();
        names.into_iter().map(str::to_string).collect()
    }

    /// Image de gobo livrée avec Folie (`gobos.zip`), d'après sa clé.
    pub fn gobo(&self, key: &str) -> Option<gobo::Image> {
        self.gobos.as_ref()?.get(key)
    }

    /// La fiche complète (lue à la première demande ; `None` si elle est illisible).
    pub fn get(&self, key: &str) -> Option<&Arc<FixtureType>> {
        self.entry(key)?.fixture().ok()
    }
}

/// Fiches d'une archive, lues à la demande.
fn add_archive(
    archive: Arc<Archive>,
    origin: Origin,
    gobos: &Option<Arc<gobo::Archive>>,
    by_key: &mut BTreeMap<String, Entry>,
) {
    for item in &archive.index.fixtures {
        let manufacturer_key = item.key.split('/').next().unwrap_or_default();
        let manufacturer = archive
            .index
            .manufacturers
            .get(manufacturer_key)
            .cloned()
            .unwrap_or_else(|| manufacturer_name(manufacturer_key));
        let entry = Entry {
            key: item.key.clone(),
            search: search_text(&manufacturer, &item.name, ""),
            manufacturer,
            name: item.name.clone(),
            categories: item.categories.clone(),
            modes: item.modes.clone(),
            origin,
            archive: Some(archive.clone()),
            gobos: gobos.clone(),
            fixture: OnceLock::new(),
        };
        by_key.insert(item.key.clone(), entry);
    }
}

/// La fiche avec les images livrées qu'elle désigne : elles la suivent ensuite partout
/// (show, copie modifiée).
fn with_gobos(json: String, gobos: Option<&gobo::Archive>) -> String {
    match gobos {
        Some(gobos) => gobo::embed(&json, |key| gobos.get(key)).unwrap_or(json),
        None => json,
    }
}

fn load_into(
    root: &Path,
    origin: Origin,
    gobos: Option<&gobo::Archive>,
    by_key: &mut BTreeMap<String, Entry>,
    errors: &mut Vec<LoadError>,
) {
    let mut fail = |path: &Path, message: String| errors.push(LoadError { path: path.to_path_buf(), message });
    let manufacturers = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(err) => {
            fail(root, err.to_string());
            return;
        }
    };
    let names = manufacturer_names(root);
    for dir in manufacturers.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let manufacturer_key = file_stem(&dir);
        let manufacturer =
            names.get(&manufacturer_key).cloned().unwrap_or_else(|| manufacturer_name(&manufacturer_key));
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        for path in files.flatten().map(|e| e.path()) {
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let key = format!("{manufacturer_key}/{}", file_stem(&path));
            let result = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .map(|json| with_gobos(json, gobos))
                .and_then(|json| ofl::parse(&json, &key, &manufacturer).map_err(|e| e.to_string()));
            match result {
                Ok(fixture) => {
                    by_key.insert(key, Entry::loaded(fixture, origin));
                }
                Err(message) => fail(&path, message),
            }
        }
    }
}

/// `manufacturers.json` du dossier, s'il existe : clé -> nom affiché.
fn manufacturer_names(root: &Path) -> BTreeMap<String, String> {
    let Ok(text) = std::fs::read_to_string(root.join(MANUFACTURERS_FILE)) else { return BTreeMap::new() };
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str(&text) else { return BTreeMap::new() };
    map.into_iter()
        .filter_map(|(key, value)| Some((key, value.get("name")?.as_str()?.to_string())))
        .collect()
}

/// Clé de fichier à partir d'un nom : "Robin LEDWash 600" -> "robin-ledwash-600".
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        let plain = match c {
            'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => "a",
            'é' | 'è' | 'ê' | 'ë' => "e",
            'î' | 'ï' | 'í' | 'ì' => "i",
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' | 'ø' => "o",
            'ù' | 'û' | 'ü' | 'ú' => "u",
            'ç' => "c",
            'ñ' => "n",
            'ÿ' => "y",
            'æ' => "ae",
            'œ' => "oe",
            'ß' => "ss",
            _ => "",
        };
        if !plain.is_empty() {
            out.push_str(plain);
        } else if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Range une fiche OFL dans la bibliothèque de l'utilisateur, après l'avoir validée :
/// `<dossier>/<constructeur>/<modèle>.json`, et le nom du constructeur dans
/// `manufacturers.json`. Rend la clé de la fiche. `replace` : écraser une fiche existante.
pub fn install(user_root: &Path, manufacturer: &str, model: &str, json: &str, replace: bool) -> Result<String, String> {
    let manufacturer = manufacturer.trim();
    let (manufacturer_key, model_key) = (slug(manufacturer), slug(model));
    if manufacturer_key.is_empty() || model_key.is_empty() {
        return Err("constructeur et modèle doivent contenir au moins une lettre ou un chiffre".into());
    }
    let key = format!("{manufacturer_key}/{model_key}");
    ofl::parse(json, &key, manufacturer).map_err(|e| e.to_string())?;
    let dir = user_root.join(&manufacturer_key);
    let path = dir.join(format!("{model_key}.json"));
    if path.exists() && !replace {
        return Err(format!("la fiche {key} existe déjà dans votre bibliothèque"));
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{} : {e}", dir.display()))?;
    write_atomic(&path, json)?;

    let mut names = std::fs::read_to_string(user_root.join(MANUFACTURERS_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&t).ok())
        .unwrap_or_default();
    names.insert(manufacturer_key, serde_json::json!({ "name": manufacturer }));
    let text = serde_json::to_string_pretty(&names).map_err(|e| e.to_string())?;
    write_atomic(&user_root.join(MANUFACTURERS_FILE), &text)?;
    Ok(key)
}

/// Écrit à côté puis renomme : un fichier de bibliothèque n'est jamais à moitié écrit.
fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| format!("{} : {e}", path.display()))
}

fn file_stem(path: &Path) -> String {
    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// "martin" -> "Martin", "chauvet-dj" -> "Chauvet Dj".
pub(crate) fn manufacturer_name(key: &str) -> String {
    key.split('-')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_project_library() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let (library, errors) = Library::load_dir(root);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(library.get("martin/rush-mh-6-wash").is_some());
        assert_eq!(library.get("martin/rush-mh-2-wash").unwrap().manufacturer, "Martin");
    }

    fn project_library() -> Library {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let (library, errors) = Library::load_dir(root);
        assert!(errors.is_empty(), "{errors:?}");
        library
    }

    /// Chaque fiche de l'archive OFL livrée passe le lecteur de Folie (l'archive ne contient
    /// que celles-là ; ce test signale un lecteur qui aurait régressé).
    #[test]
    fn every_bundled_ofl_fixture_loads() {
        let library = project_library();
        let ofl = library.ofl().expect("archive OFL livrée");
        assert!(ofl.fixtures > 600 && !ofl.downloaded, "{ofl:?}");
        let mut count = 0;
        for entry in library.entries().iter().filter(|e| e.origin == Origin::Ofl) {
            let fixture = entry.fixture().unwrap_or_else(|e| panic!("{} : {e}", entry.key));
            let footprints: Vec<u16> = fixture.modes.iter().map(|m| m.footprint).collect();
            let summary: Vec<u16> = entry.modes.iter().map(|m| m.channels).collect();
            assert_eq!(footprints, summary, "{} : index à jour", entry.key);
            count += 1;
        }
        assert!(count > 600);
    }

    /// Chaque fiche QLC+ convertie livrée se lit, et aucune ne double une fiche d'OFL.
    #[test]
    fn every_bundled_qlcplus_fixture_loads() {
        let library = project_library();
        let mut count = 0;
        for entry in library.entries().iter().filter(|e| e.origin == Origin::Qlc) {
            let fixture = entry.fixture().unwrap_or_else(|e| panic!("{} : {e}", entry.key));
            assert!(!fixture.modes.is_empty());
            count += 1;
        }
        assert!(count > 1500, "{count}");
        assert_eq!(count, library.count(Origin::Qlc));
        let qlc = library.entry("eurolite/tha-100f-cob").expect("appareil absent d'OFL");
        assert_eq!((qlc.origin, qlc.manufacturer.as_str()), (Origin::Qlc, "Eurolite"));
    }

    /// Une fiche OFL remplace la fiche QLC+ de même clé.
    #[test]
    fn ofl_wins_over_qlcplus() {
        let builtin = scratch("qlc-priority");
        std::fs::create_dir_all(&builtin).unwrap();
        let par = std::fs::read_to_string(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library/generique/led-rgb.json")))
            .unwrap();
        let files = |name: &str| vec![("acme/par.json".to_string(), par.replacen("LED RGB", name, 1))];
        let (qlc, _) = crate::archive::pack(files("Par QLC"), "qlc", "2026-01-01").unwrap();
        let (ofl, _) = crate::archive::pack(files("Par OFL"), "ofl", "2026-01-01").unwrap();
        std::fs::write(builtin.join(crate::archive::QLC_ARCHIVE_FILE), qlc).unwrap();
        let (library, errors) = Library::load_dir(&builtin);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(library.entry("acme/par").unwrap().origin, Origin::Qlc);
        std::fs::write(builtin.join(ARCHIVE_FILE), ofl).unwrap();
        let (library, _) = Library::load_dir(&builtin);
        assert_eq!(library.get("acme/par").unwrap().name, "Par OFL");
        let _ = std::fs::remove_dir_all(&builtin);
    }

    /// Fiches de Folie prioritaires sur OFL ; « Générique » en tête de liste.
    #[test]
    fn folie_fixtures_win_over_ofl_and_generic_comes_first() {
        let library = project_library();
        let mh2 = library.entry("martin/rush-mh-2-wash").unwrap();
        assert_eq!(mh2.origin, Origin::Folie, "la copie de Folie remplace celle d'OFL");
        assert_eq!(library.entry("martin/mac-aura").unwrap().origin, Origin::Ofl);
        assert_eq!(library.entries()[0].manufacturer, GENERIC);
        assert_eq!(library.entries().iter().filter(|e| e.key == "martin/rush-mh-2-wash").count(), 1);
        assert!(library.manufacturers().len() > 100);
    }

    #[test]
    fn search_by_manufacturer_model_and_channels() {
        let library = project_library();
        let keys = |query: &str| -> Vec<String> {
            library.search(query).into_iter().map(|i| library.entries()[i].key.clone()).collect()
        };
        assert!(keys("rush mh 6").contains(&"martin/rush-mh-6-wash".to_string()));
        // Nombre de canaux : 14 canaux chez Martin, dont la MH 6.
        let martin14 = keys("martin 14ch");
        assert!(martin14.contains(&"martin/rush-mh-6-wash".to_string()));
        assert!(martin14.iter().all(|k| library.entry(k).unwrap().modes.iter().any(|m| m.channels == 14)));
        // Accents et casse ignorés ; « generic » trouve aussi les fiches génériques.
        assert_eq!(keys("GÉNÉRIQUE rgbw")[0], "generique/led-rgbw");
        assert!(keys("generic gradateur").contains(&"generique/gradateur-8-bits".to_string()));
        assert_eq!(library.search("").len(), library.len());
        assert!(keys("zzz introuvable").is_empty());
    }

    /// Fiches génériques : toutes lisibles, modes et canaux attendus.
    #[test]
    fn generic_fixtures() {
        use crate::{Attribute, FeatureGroup};
        let library = project_library();
        let footprints = |key: &str| -> Vec<u16> {
            library.get(key).unwrap_or_else(|| panic!("{key}")).modes.iter().map(|m| m.footprint).collect()
        };
        assert_eq!(footprints("generique/gradateur-8-bits"), [1]);
        assert_eq!(footprints("generique/gradateur-16-bits"), [2]);
        assert_eq!(footprints("generique/led-rgb"), [3, 4, 4, 5, 5]);
        assert_eq!(footprints("generique/led-rgbw"), [4, 5, 5, 6, 6]);
        assert_eq!(footprints("generique/led-rgba"), [4, 5, 5, 6, 6]);
        assert_eq!(footprints("generique/led-rgbwa-uv"), [6, 7, 7, 8, 8]);
        assert_eq!(footprints("generique/changeur-cmy"), [3, 4, 4]);
        assert_eq!(footprints("generique/lyre-spot"), [10, 12]);
        assert_eq!(footprints("generique/lyre-wash"), [10, 12]);
        for entry in library.entries().iter().filter(|e| e.manufacturer == GENERIC) {
            let fixture = entry.fixture().unwrap();
            assert!(fixture.warnings.is_empty(), "{} : {:?}", entry.key, fixture.warnings);
        }
        let dimmer16 = &library.get("generique/gradateur-16-bits").unwrap().modes[0].parameters[0];
        assert_eq!((dimmer16.attribute.clone(), dimmer16.offsets.clone()), (Attribute::Dimmer, vec![0, 1]));
        let spot = &library.get("generique/lyre-spot").unwrap().modes[1];
        let pan = spot.parameters.iter().find(|p| p.name == "Pan").unwrap();
        assert_eq!((pan.offsets.clone(), pan.default), (vec![0, 1], 32_768));
        let groups: BTreeSet<FeatureGroup> = spot.parameters.iter().map(|p| p.attribute.group()).collect();
        assert!(groups.is_superset(&[FeatureGroup::Position, FeatureGroup::Color, FeatureGroup::Gobo].into()));
        let uv = &library.get("generique/led-rgbwa-uv").unwrap().modes[4];
        let names: Vec<&str> = uv.parameters.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Red", "Green", "Blue", "White", "Amber", "UV", "Dimmer", "Strobe"]);
    }

    /// Archive téléchargée par l'utilisateur : utilisée si elle est plus récente que celle
    /// livrée, sans toucher aux fiches personnelles.
    #[test]
    fn newer_downloaded_archive_replaces_the_bundled_one() {
        let builtin = scratch("archive-builtin");
        let user = scratch("archive-user");
        let par = std::fs::read_to_string(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library/generique/led-rgb.json")))
            .unwrap();
        let files = |name: &str| {
            vec![
                ("manufacturers.json".to_string(), r#"{"acme": {"name": "ACME"}}"#.to_string()),
                ("acme/par.json".to_string(), par.replacen("LED RGB", name, 1)),
            ]
        };
        let (old, _) = crate::archive::pack(files("Par ancien"), "livrée", "2026-01-01").unwrap();
        let (new, _) = crate::archive::pack(files("Par récent"), "site", "2026-06-01").unwrap();
        std::fs::create_dir_all(&builtin).unwrap();
        std::fs::write(builtin.join(ARCHIVE_FILE), &old).unwrap();
        install(&user, "Maison", "Ma fiche", &par, false).unwrap();

        let (library, errors) = Library::load(&builtin, Some(&user));
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(library.get("acme/par").unwrap().name, "Par ancien");

        crate::archive::install(&user, new).unwrap();
        let (library, _) = Library::load(&builtin, Some(&user));
        assert_eq!(library.get("acme/par").unwrap().name, "Par récent");
        assert!(library.ofl().unwrap().downloaded);
        assert!(library.is_user("maison/ma-fiche"), "fiche personnelle gardée");

        // Une version plus récente de Folie livre une archive plus récente : elle l'emporte.
        let (newest, _) = crate::archive::pack(files("Par livré"), "livrée", "2026-09-01").unwrap();
        std::fs::write(builtin.join(ARCHIVE_FILE), &newest).unwrap();
        let (library, _) = Library::load(&builtin, Some(&user));
        assert_eq!(library.get("acme/par").unwrap().name, "Par livré");
        let _ = std::fs::remove_dir_all(&builtin);
        let _ = std::fs::remove_dir_all(&user);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("folie-library-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn user_fixtures_are_installed_and_override_builtin_ones() {
        let builtin = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let user = scratch("override");
        let json = std::fs::read_to_string(builtin.join("starway/suprakolor-hd.json")).unwrap();

        // Une fiche importée sous un nouveau constructeur, nom affiché retenu.
        let key = install(&user, "Ma Boîte Lumière", "SupraKolor perso", &json, false).unwrap();
        assert_eq!(key, "ma-boite-lumiere/suprakolor-perso");
        let (library, errors) = Library::load(builtin, Some(&user));
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(library.get(&key).unwrap().manufacturer, "Ma Boîte Lumière");
        assert!(library.is_user(&key) && !library.is_user("starway/suprakolor-hd"));
        assert!(library.manufacturers().contains(&"Ma Boîte Lumière".to_string()));

        // Même clé qu'une fiche livrée : la fiche de l'utilisateur la remplace.
        let edited = json.replacen("\"name\": \"SupraKolor HD\"", "\"name\": \"SupraKolor corrigé\"", 1);
        assert_ne!(edited, json, "le nom est bien dans la fiche");
        assert!(install(&user, "Starway", "suprakolor-hd", &edited, false).is_ok());
        let (library, _) = Library::load(builtin, Some(&user));
        assert_eq!(library.get("starway/suprakolor-hd").unwrap().name, "SupraKolor corrigé");
        assert!(library.is_user("starway/suprakolor-hd"));
        assert_eq!(library.entries().iter().filter(|f| f.key == "starway/suprakolor-hd").count(), 1);

        // Déjà là sans « remplacer », ou fiche invalide : refusé, rien d'écrit.
        assert!(install(&user, "Starway", "suprakolor-hd", &json, false).unwrap_err().contains("existe déjà"));
        assert!(install(&user, "Starway", "cassée", "{\"name\": 3}", false).is_err());
        assert!(!user.join("starway/cassee.json").exists());
        let _ = std::fs::remove_dir_all(&user);
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Robin LEDWash 600"), "robin-ledwash-600");
        assert_eq!(slug("  Chauvet DJ  "), "chauvet-dj");
        assert_eq!(slug("Projecteur Écran Œil"), "projecteur-ecran-oeil");
        assert_eq!(slug("--"), "");
    }

    /// Vérifié sur l'appareil le 2026-10-26, en valeurs DMX : le manuel annonce « ouvert »
    /// jusqu'à 10, mais le SupraKolor clignote dès 10.
    #[test]
    fn suprakolor_strobe_starts_at_10() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let (library, _) = Library::load_dir(root);
        let tour = &library.get("starway/suprakolor-hd").unwrap().modes[0];
        let strobe = tour.parameters.iter().find(|p| p.name == "Strobe").unwrap();
        let dmx = |v: u16| v >> 8;
        assert_eq!(dmx(*strobe.capabilities[0].range.end()), 9, "ouvert de 0 à 9");
        assert_eq!(dmx(*strobe.capabilities[1].range.start()), 10, "strobe à partir de 10");
        // Blanc par défaut, comme la MH 6 : un simple « At 50 » allume.
        let white = tour.parameters.iter().find(|p| p.name == "White").unwrap();
        assert_eq!(white.default, u16::MAX);
    }

    /// Vérifié sur l'appareil le 2026-10-26 : 250 donne un rouge fixe, la roue virtuelle
    /// défile en avant de 251 à 253 (la fiche OFL plaçait un rouge en double à 251) ; elle
    /// n'agit qu'avec le Blanc à 0.
    #[test]
    fn servocolor_wheel_rotates_from_251_and_needs_white_off() {
        use crate::CapabilityKind;
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let (library, _) = Library::load_dir(root);
        for mode in &library.get("starway/servo-color-4k").unwrap().modes {
            let wheel = mode.parameters.iter().find(|p| p.name == "Virtual Color Wheel").unwrap();
            let at = |dmx: u16| &wheel.capability_at(dmx * 257).unwrap().kind;
            assert!(matches!(at(250), CapabilityKind::ColorPreset { .. }), "250 : rouge fixe");
            assert!(!matches!(at(251), CapabilityKind::ColorPreset { .. }), "251 : défilement");
            // La roue n'agit qu'avec le Blanc à 0, et ses blancs avec RGB à fond.
            let default = |name: &str| mode.parameters.iter().find(|p| p.name == name).unwrap().default;
            assert_eq!((default("White"), default("Red")), (0, u16::MAX));
        }
    }

    /// Les gobos des fiches livrées (OFL, QLC+) ont leur image, rangée dans la fiche lue :
    /// elle la suit dans les shows.
    #[test]
    fn bundled_fixtures_carry_their_gobo_images() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let (library, errors) = Library::load_dir(root);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(library.gobo("gobos/biohazard").is_some(), "gobos.zip livrée");
        for (key, resource) in [("varytec/hero-spot-230", "gobos/"), ("involight/led-mh77s", "qlcplus/")] {
            let fixture = library.get(key).unwrap();
            let gobos: Vec<&crate::Capability> = fixture
                .modes
                .iter()
                .flat_map(|m| &m.parameters)
                .flat_map(|p| &p.capabilities)
                .filter(|c| c.resource.as_deref().is_some_and(|r| r.starts_with(resource)))
                .collect();
            assert!(!gobos.is_empty(), "{key} : des gobos avec image");
            for cap in gobos {
                let image = &fixture.gobos[cap.resource.as_ref().unwrap()];
                let (w, h, _) = gobo::decode(image).unwrap();
                assert_eq!((w, h), (gobo::SIZE, gobo::SIZE));
            }
            assert!(fixture.ofl_source.contains("image/png"), "{key} : images dans le texte de la fiche");
        }
    }
}
