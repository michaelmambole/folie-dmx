//! Dossier de données de l'application : réglages et sauvegarde automatique.

use std::path::{Path, PathBuf};

use folie_show::Show;
use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;

use crate::workspace::{Layout, Workspace};

const SETTINGS_FILE: &str = "settings.json";
const AUTOSAVE_FILE: &str = "autosave.folie";
/// Dossier des copies de secours, dans le dossier de données : un sous-dossier par show.
const BACKUP_DIR: &str = "copies";
/// Copies gardées par show.
pub const BACKUPS_KEPT: usize = 10;

/// Une copie de secours d'un show, faite à un enregistrement.
#[derive(Debug, Clone, PartialEq)]
pub struct Backup {
    pub path: PathBuf,
    /// « 30/11/2026 14:03:12 ».
    pub label: String,
}

/// Horodatage d'un nom de copie : « 2026-11-30 14-03-12 » (heure locale, triable, sans « : »).
fn stamp(now: &jiff::Zoned) -> String {
    now.strftime("%Y-%m-%d %H-%M-%S").to_string()
}

/// « 2026-11-30 14-03-12 » -> « 30/11/2026 14:03:12 ».
fn stamp_label(stamp: &str) -> Option<String> {
    let (date, time) = stamp.split_once(' ')?;
    let [y, m, d]: [&str; 3] = date.split('-').collect::<Vec<_>>().try_into().ok()?;
    let [h, min, s]: [&str; 3] = time.split('-').collect::<Vec<_>>().try_into().ok()?;
    Some(format!("{d}/{m}/{y} {h}:{min}:{s}"))
}

#[derive(Default, Serialize, Deserialize)]
struct Settings {
    /// Show ouvert à la dernière fermeture, rouvert au démarrage.
    last_show: Option<PathBuf>,
    /// Show dont la sauvegarde automatique contient les modifications non enregistrées.
    autosave_of: Option<PathBuf>,
    /// Fenêtres telles qu'elles étaient à la dernière fermeture.
    #[serde(default)]
    workspace: Option<Workspace>,
    /// Dispositions enregistrées, par case (1 à 9).
    #[serde(default)]
    layouts: BTreeMap<u8, Layout>,
    /// Sortie Art-Net, en plus de la sortie choisie.
    #[serde(default)]
    artnet: ArtNetSettings,
    /// Sortie sACN, en plus de la sortie choisie.
    #[serde(default)]
    sacn: SacnSettings,
    /// Univers de Folie (base 0) envoyé par l'interface USB (un seul univers).
    #[serde(default)]
    usb_universe: usize,
    /// Type d'interface choisi pour chaque port série (USB Pro, Open DMX, DMX4ALL).
    #[serde(default)]
    serial_interfaces: BTreeMap<String, String>,
    /// Télécommande web.
    #[serde(default)]
    remote: RemoteSettings,
    /// Pilotage OSC.
    #[serde(default)]
    osc: OscSettings,
    /// Entrée audio pour la réaction au son.
    #[serde(default)]
    sound: SoundSettings,
    /// Contrôleurs et messages MIDI.
    #[serde(default)]
    midi: folie_remote::midi::MidiSettings,
    /// Sortie audio des sons ; vide : celle du système.
    #[serde(default)]
    sound_output: String,
    /// Sortie de pré-écoute (casque) ; vide : aucune.
    #[serde(default)]
    sound_preview_output: String,
    /// Paire de sorties de la pré-écoute : 0 pour 1-2, 1 pour 3-4…
    #[serde(default)]
    sound_preview_pair: u32,
    /// Écran de la sortie vidéo (vidéoprojecteur), par son nom ; vide : aucun.
    #[serde(default)]
    video_display: String,
    /// Grand Master (0 à 1) ; absent : 100 %. Gardé avec la machine, pas dans le show.
    #[serde(default)]
    grand_master: Option<f32>,
}

/// Réglages de la sortie Art-Net : chaque univers utilisé par le patch part sur sa
/// propre adresse de port.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArtNetSettings {
    pub enabled: bool,
    /// Adresse d'un node ou de diffusion, pour les univers qui n'en ont pas d'autre.
    pub destination: String,
    /// Réglages par univers de Folie (en base 0) ; un univers absent suit [`ArtNetRoute::default_for`].
    pub routes: BTreeMap<usize, ArtNetRoute>,
    /// Ancien réglage (une seule sortie) : l'adresse de port de l'univers 1, reprise à la lecture.
    #[serde(rename = "universe", skip_serializing)]
    legacy_universe: Option<u16>,
}

impl Default for ArtNetSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            destination: folie_dmx::artnet::BROADCAST.to_string(),
            routes: BTreeMap::new(),
            legacy_universe: None,
        }
    }
}

impl ArtNetSettings {
    /// Réglage d'un univers de Folie (base 0).
    pub fn route(&self, universe: usize) -> ArtNetRoute {
        self.routes.get(&universe).cloned().unwrap_or_else(|| ArtNetRoute::default_for(universe))
    }

    /// Reprend l'ancien réglage à une seule sortie.
    fn migrate(mut self) -> Self {
        if let Some(port_address) = self.legacy_universe.take() {
            self.routes.entry(0).or_insert(ArtNetRoute { port_address, ..ArtNetRoute::default_for(0) });
        }
        self
    }
}

/// Envoi Art-Net d'un univers de Folie.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArtNetRoute {
    pub enabled: bool,
    /// Adresse de port Art-Net (net, sous-réseau, univers sur 15 bits).
    pub port_address: u16,
    /// Vide : la destination commune.
    pub destination: String,
    /// Fusion avec une autre console (HTP) : seuls les canaux que Folie pilote partent,
    /// 0 ailleurs, pour que l'autre console garde la main sur le reste.
    pub guest: bool,
}

impl Default for ArtNetRoute {
    fn default() -> Self {
        Self::default_for(0)
    }
}

impl ArtNetRoute {
    /// Comme la grandMA2 : l'univers 1 part en 0:0:0, l'univers 2 en 0:0:1…
    pub fn default_for(universe: usize) -> Self {
        let port_address = (universe as u16).min(folie_dmx::artnet::MAX_UNIVERSE);
        Self { enabled: true, port_address, destination: String::new(), guest: false }
    }
}

/// Réglages de la sortie sACN (E1.31).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SacnSettings {
    pub enabled: bool,
    /// Univers sACN, 1 à 63999.
    pub universe: u16,
    /// Adresse d'un node ; vide : multicast (tous les récepteurs de l'univers).
    pub destination: String,
    pub priority: u8,
}

impl Default for SacnSettings {
    fn default() -> Self {
        Self { enabled: false, universe: 1, destination: String::new(), priority: folie_dmx::sacn::DEFAULT_PRIORITY }
    }
}

/// Réglages de la télécommande web. Coupée tant qu'on ne l'active pas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteSettings {
    pub enabled: bool,
    pub port: u16,
    /// Code « régie » (tout permis), tiré au hasard à la première activation.
    pub pin: String,
    /// Code « lecture » : GO, Back et touches des executors seulement.
    pub playback_pin: String,
    /// Le code lecture peut aussi lancer et arrêter les sons.
    pub playback_sounds: bool,
}

impl Default for RemoteSettings {
    fn default() -> Self {
        Self { enabled: false, port: 8090, pin: String::new(), playback_pin: String::new(), playback_sounds: false }
    }
}

/// Réglages de l'OSC. Coupé tant qu'on ne l'active pas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OscSettings {
    pub enabled: bool,
    /// Port d'écoute (TouchOSC envoie vers 8000 par défaut).
    pub port: u16,
    /// Port où les clients attendent le retour d'état (9000 chez TouchOSC) ; 0 : celui d'où ils écrivent.
    pub reply_port: u16,
    /// Adresses autorisées, séparées par des virgules ou des espaces ; vide : tout le réseau local.
    pub allowed: String,
    /// Les marqueurs de Reaper font Goto Cue (marqueur 3 : cue 3).
    pub reaper_markers: bool,
}

impl Default for OscSettings {
    fn default() -> Self {
        Self { enabled: false, port: 8000, reply_port: 9000, allowed: String::new(), reaper_markers: false }
    }
}

impl OscSettings {
    /// Adresses autorisées, ou la première qui est illisible.
    pub fn allowed_ips(&self) -> Result<Vec<std::net::IpAddr>, String> {
        self.allowed
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse().map_err(|_| s.to_string()))
            .collect()
    }
}

/// Entrée audio de la réaction au son (les réactions, elles, sont dans le show).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundSettings {
    pub enabled: bool,
    /// Nom de l'appareil ; `None` : l'entrée par défaut du système.
    pub device: Option<String>,
    /// Canal suivi, à partir de 0 ; `None` : le mélange de tous.
    pub channel: Option<u16>,
    pub gain: f32,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self { enabled: false, device: None, channel: None, gain: 1.0 }
    }
}

/// Sauvegarde automatique trouvée au démarrage.
pub struct Recovery {
    pub path: PathBuf,
    /// Show d'origine, `None` s'il n'avait jamais été enregistré.
    pub original: Option<PathBuf>,
}

pub struct Storage {
    /// `None` : rien n'est lu ni écrit (tests, ou dossier de données introuvable).
    dir: Option<PathBuf>,
}

impl Storage {
    /// `~/Library/Application Support/Folie-DMX` sur macOS, `%APPDATA%\Folie-DMX` sous
    /// Windows, `$XDG_DATA_HOME/Folie-DMX` (par défaut `~/.local/share/Folie-DMX`) sous Linux.
    pub fn for_user() -> Self {
        Self { dir: dirs::data_dir().map(|d| d.join("Folie-DMX")) }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        Self { dir: None }
    }

    #[cfg(test)]
    pub fn at(dir: &Path) -> Self {
        Self { dir: Some(dir.to_path_buf()) }
    }

    /// Dossier des réglages, s'il y en a un.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    fn file(&self, name: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join(name))
    }

    fn settings(&self) -> Settings {
        self.file(SETTINGS_FILE)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    fn update_settings(&self, change: impl FnOnce(&mut Settings)) {
        let (Some(dir), Some(path)) = (&self.dir, self.file(SETTINGS_FILE)) else { return };
        let mut settings = self.settings();
        change(&mut settings);
        let result = std::fs::create_dir_all(dir)
            .and_then(|_| std::fs::write(&path, serde_json::to_string_pretty(&settings).unwrap_or_default()));
        if let Err(err) = result {
            log::warn!("réglages non enregistrés ({}) : {err}", path.display());
        }
    }

    pub fn last_show(&self) -> Option<PathBuf> {
        self.settings().last_show.filter(|p| p.exists())
    }

    pub fn set_last_show(&self, path: Option<&Path>) {
        self.update_settings(|s| s.last_show = path.map(Path::to_path_buf));
    }

    pub fn workspace(&self) -> Option<Workspace> {
        self.settings().workspace
    }

    pub fn set_workspace(&self, workspace: &Workspace) {
        self.update_settings(|s| s.workspace = Some(workspace.clone()));
    }

    pub fn artnet(&self) -> ArtNetSettings {
        self.settings().artnet.migrate()
    }

    pub fn set_artnet(&self, artnet: &ArtNetSettings) {
        self.update_settings(|s| s.artnet = artnet.clone());
    }

    pub fn usb_universe(&self) -> usize {
        self.settings().usb_universe
    }

    pub fn set_usb_universe(&self, universe: usize) {
        self.update_settings(|s| s.usb_universe = universe);
    }

    /// Type d'interface choisi pour chaque port série ; un type inconnu est ignoré.
    pub fn serial_interfaces(&self) -> BTreeMap<String, folie_dmx::SerialInterface> {
        self.settings()
            .serial_interfaces
            .into_iter()
            .filter_map(|(path, id)| Some((path, folie_dmx::SerialInterface::from_id(&id)?)))
            .collect()
    }

    pub fn set_serial_interfaces(&self, kinds: &BTreeMap<String, folie_dmx::SerialInterface>) {
        let kinds = kinds.iter().map(|(path, kind)| (path.clone(), kind.id().to_string())).collect();
        self.update_settings(|s| s.serial_interfaces = kinds);
    }

    pub fn sacn(&self) -> SacnSettings {
        self.settings().sacn
    }

    pub fn set_sacn(&self, sacn: &SacnSettings) {
        self.update_settings(|s| s.sacn = sacn.clone());
    }

    pub fn remote(&self) -> RemoteSettings {
        self.settings().remote
    }

    pub fn set_remote(&self, remote: &RemoteSettings) {
        self.update_settings(|s| s.remote = remote.clone());
    }

    pub fn osc(&self) -> OscSettings {
        self.settings().osc
    }

    pub fn set_osc(&self, osc: &OscSettings) {
        self.update_settings(|s| s.osc = osc.clone());
    }

    pub fn sound(&self) -> SoundSettings {
        self.settings().sound
    }

    pub fn video_display(&self) -> String {
        self.settings().video_display
    }

    pub fn set_video_display(&self, display: &str) {
        self.update_settings(|s| s.video_display = display.to_string());
    }

    pub fn sound_output(&self) -> String {
        self.settings().sound_output
    }

    pub fn set_sound_output(&self, device: &str) {
        self.update_settings(|s| s.sound_output = device.to_string());
    }

    pub fn sound_preview_output(&self) -> String {
        self.settings().sound_preview_output
    }

    pub fn set_sound_preview_output(&self, device: &str) {
        self.update_settings(|s| s.sound_preview_output = device.to_string());
    }

    pub fn sound_preview_pair(&self) -> u32 {
        self.settings().sound_preview_pair
    }

    pub fn set_sound_preview_pair(&self, pair: u32) {
        self.update_settings(|s| s.sound_preview_pair = pair);
    }

    /// Grand Master à la dernière fermeture, de 0 à 1.
    pub fn grand_master(&self) -> f32 {
        self.settings().grand_master.filter(|g| g.is_finite()).map_or(1.0, |g| g.clamp(0.0, 1.0))
    }

    pub fn set_grand_master(&self, level: f32) {
        self.update_settings(|s| s.grand_master = (level < 1.0).then_some(level));
    }

    pub fn midi(&self) -> folie_remote::midi::MidiSettings {
        self.settings().midi
    }

    pub fn set_midi(&self, midi: &folie_remote::midi::MidiSettings) {
        self.update_settings(|s| s.midi = midi.clone());
    }

    pub fn set_sound(&self, sound: &SoundSettings) {
        self.update_settings(|s| s.sound = sound.clone());
    }

    pub fn layouts(&self) -> BTreeMap<u8, Layout> {
        self.settings().layouts
    }

    pub fn set_layouts(&self, layouts: &BTreeMap<u8, Layout>) {
        self.update_settings(|s| s.layouts = layouts.clone());
    }

    pub fn write_autosave(&self, show: &Show, original: Option<&Path>) -> Result<(), String> {
        let (Some(dir), Some(path)) = (&self.dir, self.file(AUTOSAVE_FILE)) else { return Ok(()) };
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        folie_show::save(show, &path).map_err(|e| e.to_string())?;
        self.update_settings(|s| s.autosave_of = original.map(Path::to_path_buf));
        Ok(())
    }

    pub fn recovery(&self) -> Option<Recovery> {
        let path = self.file(AUTOSAVE_FILE).filter(|p| p.exists())?;
        Some(Recovery { path, original: self.settings().autosave_of })
    }

    /// Dossier des copies de secours d'un show (par son nom de fichier).
    fn backup_dir(&self, show: &Path) -> Option<PathBuf> {
        let stem = show.file_stem()?.to_string_lossy().into_owned();
        Some(self.dir.as_ref()?.join(BACKUP_DIR).join(stem))
    }

    /// Copie horodatée du show qu'on vient d'enregistrer ; seules les
    /// [`BACKUPS_KEPT`] plus récentes restent. Les sons y gardent leur chemin complet :
    /// une copie se rouvre telle quelle.
    pub fn write_backup(&self, show: &Show, path: &Path, now: &jiff::Zoned) -> Result<Option<PathBuf>, String> {
        let Some(dir) = self.backup_dir(path) else { return Ok(None) };
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let file = dir.join(format!("{stem} {}.{}", stamp(now), folie_show::EXTENSION));
        folie_show::save(show, &file).map_err(|e| e.to_string())?;
        for old in self.backups(path).into_iter().skip(BACKUPS_KEPT) {
            if let Err(err) = std::fs::remove_file(&old.path) {
                log::warn!("ancienne copie non supprimée : {err}");
            }
        }
        Ok(Some(file))
    }

    /// Copies de secours d'un show, la plus récente d'abord.
    pub fn backups(&self, show: &Path) -> Vec<Backup> {
        let Some(dir) = self.backup_dir(show) else { return Vec::new() };
        let stem = show.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
        let mut backups: Vec<Backup> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == folie_show::EXTENSION))
            .filter_map(|path| {
                let name = path.file_stem()?.to_string_lossy().into_owned();
                let label = stamp_label(name.strip_prefix(&stem)?.trim())?;
                Some(Backup { path, label })
            })
            .collect();
        backups.sort_by(|a, b| b.path.cmp(&a.path));
        backups
    }

    /// À appeler dès que plus rien n'est à récupérer (show enregistré, ou modifications abandonnées).
    pub fn clear_autosave(&self) {
        if let Some(path) = self.file(AUTOSAVE_FILE)
            && path.exists()
            && let Err(err) = std::fs::remove_file(&path)
        {
            log::warn!("sauvegarde automatique non supprimée : {err}");
        }
        self.update_settings(|s| s.autosave_of = None);
    }
}

#[cfg(test)]
mod tests {
    /// Douze enregistrements : les dix dernières copies restent, la plus récente d'abord,
    /// avec une date lisible ; un autre show a les siennes.
    #[test]
    fn backups_keep_the_last_ten() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::at(dir.path());
        let show_path = dir.path().join("Concert.folie");
        let mut show = Show::default();
        for minute in 0..12 {
            show.tempo = 100.0 + minute as f32;
            let now: jiff::Zoned = format!("2026-11-30T14:{minute:02}:05[Europe/Paris]").parse().unwrap();
            storage.write_backup(&show, &show_path, &now).unwrap();
        }
        let backups = storage.backups(&show_path);
        assert_eq!(backups.len(), BACKUPS_KEPT);
        assert_eq!(backups[0].label, "30/11/2026 14:11:05");
        assert_eq!(backups[9].label, "30/11/2026 14:02:05");
        assert!(backups[0].path.starts_with(dir.path().join("copies").join("Concert")));
        let library = folie_fixture::Library::default();
        assert_eq!(folie_show::load(&backups[0].path, &library).unwrap().show.tempo, 111.0);
        assert!(storage.backups(&dir.path().join("Autre.folie")).is_empty());
        assert!(Storage::disabled().write_backup(&show, &show_path, &jiff::Zoned::now()).unwrap().is_none());
    }

    use super::*;

    #[test]
    fn artnet_routes_and_old_settings() {
        let settings = ArtNetSettings::default();
        assert_eq!(settings.route(0).port_address, 0, "univers 1 : 0:0:0");
        assert_eq!(settings.route(1).port_address, 1);
        assert!(settings.route(5).enabled);

        // Réglage d'avant le multi-univers : l'univers 1 partait sur l'adresse 5.
        let dir = tempfile::tempdir().unwrap();
        let old = r#"{"artnet": {"enabled": true, "destination": "2.0.0.10", "universe": 5}}"#;
        std::fs::write(dir.path().join(SETTINGS_FILE), old).unwrap();
        let storage = Storage::at(dir.path());
        let artnet = storage.artnet();
        assert!(artnet.enabled);
        assert_eq!(artnet.route(0).port_address, 5);
        assert_eq!(artnet.route(1).port_address, 1);
        storage.set_artnet(&artnet);
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap()).unwrap();
        assert!(written["artnet"].get("universe").is_none(), "l'ancien champ n'est plus écrit");
        assert_eq!(storage.artnet(), artnet);
    }
}
