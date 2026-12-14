//! Fichier de show Folie-DMX (`.folie`).
//!
//! Un show est un document JSON lisible et versionné. Il embarque une copie de
//! chaque fiche de fixture qu'il utilise : il s'ouvre donc à l'identique sur
//! une machine dont la bibliothèque est différente ou incomplète.
//!
//! La lecture est tolérante : une fixture qui ne peut pas être restaurée est
//! écartée avec un avertissement, le reste du show est chargé.

pub mod cues;
pub mod sound;
pub mod effects;
pub mod spreading;
pub mod media;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use folie_fixture::{Attribute, FeatureGroup, FixtureId, FixtureType, Library, Orientation, Patch, PatchedFixture, Target, gobo, ofl};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

pub use cues::{
    ChaserDirection, ChaserSettings, Cue, CueNumber, CueTrigger, CueValue, DEFAULT_FADE, Executor, ExecutorMode, ExecutorOptions, FaderFunction,
    MAX_EXTRA_FADERS, MAX_PAGE, ParamTiming, Priority, RestartMode, SLOTS_PER_PAGE, Sequence, executor_id, executor_label, executor_place,
    format_timecode, parse_timecode, trim_seconds,
};
pub use effects::{Effect, EffectLine, EffectRate, Step, Waveform};

use effects::EffectEntry;

/// Tempo d'un nouveau show.
pub const DEFAULT_TEMPO: f32 = 120.0;

pub const FORMAT: &str = "folie-show";
/// Version du format écrite par ce programme. À incrémenter à chaque changement
/// incompatible, avec une conversion depuis les versions précédentes.
pub const VERSION: u32 = 1;
pub const EXTENSION: &str = "folie";

#[derive(Debug, Error)]
pub enum ShowError {
    #[error("{path} : {source}")]
    Io { path: PathBuf, source: std::io::Error },
    #[error("fichier illisible : {0}")]
    Json(#[from] serde_json::Error),
    #[error("ce fichier n'est pas un show Folie-DMX")]
    NotAShow,
    #[error("show enregistré par une version plus récente de Folie-DMX (format {0})")]
    TooNew(u32),
}

/// Contenu d'un show.
#[derive(Debug, Clone, PartialEq)]
pub struct Show {
    pub patch: Patch,
    /// Groupes par numéro dans le pool.
    pub groups: BTreeMap<u32, Group>,
    /// Presets par (famille, numéro) : `Preset 4.1` = (Couleur, 1).
    pub presets: BTreeMap<(FeatureGroup, u32), Preset>,
    /// Séquences (listes de cues) par numéro.
    pub sequences: BTreeMap<u32, Sequence>,
    /// Executors par numéro (voir [`executor_id`]) : sur chaque page, 1 à 10 avec fader,
    /// 11 à 20 en boutons.
    pub executors: BTreeMap<u32, Executor>,
    /// Noms des pages d'executors, par numéro de page.
    pub pages: BTreeMap<u32, String>,
    /// Battements par minute, pour les effets calés sur le tempo.
    pub tempo: f32,
    /// Effets enregistrés par l'utilisateur (« Mes effets »), sans cibles : on les relance
    /// sur la sélection du moment.
    pub effect_pool: BTreeMap<u32, Effect>,
    /// Place des projecteurs dans la fenêtre Scène ; les autres sont alignés sur une perche.
    pub stage: BTreeMap<FixtureId, StagePlace>,
    /// Macros par numéro : des lignes de commande jouées l'une après l'autre.
    pub macros: BTreeMap<u32, Macro>,
    /// Executors qui lancent une macro au lieu de jouer une séquence : executor -> macro.
    pub macro_executors: BTreeMap<u32, u32>,
    /// Destinations OSC nommées, pour la commande `Osc "Reaper" "/play"` : nom -> « adresse:port ».
    pub osc_destinations: BTreeMap<String, String>,
    /// Réaction au son : tempo suivi, executors qui réagissent.
    pub sound: sound::SoundSetup,
    /// Sons à jouer, par numéro.
    pub sounds: BTreeMap<u32, media::Sound>,
    /// Clips vidéo, par numéro.
    pub videos: BTreeMap<u32, media::Video>,
    /// Tempos des masters de vitesse, en BPM : un executor peut en suivre un au lieu du tempo
    /// du show (voir [`ExecutorOptions::speed_master`]).
    pub speed_masters: [f32; SPEED_MASTERS],
    /// Park : paramètres figés à la sortie, par fixture et par nom de paramètre.
    pub parked: BTreeMap<FixtureId, BTreeMap<String, u16>>,
}

/// Nombre de masters de vitesse.
pub const SPEED_MASTERS: usize = 4;

/// Une macro : des lignes de commande jouées dans l'ordre ; `Wait 2` attend 2 secondes.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Macro {
    pub name: String,
    pub lines: Vec<String>,
}

/// Place d'un projecteur sur scène, en mètres : `x` vers cour, `y` la hauteur, `z` vers le public.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StagePlace {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// Posé au sol, faisceau vers le haut (sinon suspendu, faisceau vers le bas).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub floor: bool,
}

impl Default for Show {
    fn default() -> Self {
        Self {
            patch: Patch::default(),
            groups: BTreeMap::new(),
            presets: BTreeMap::new(),
            sequences: BTreeMap::new(),
            executors: BTreeMap::new(),
            pages: BTreeMap::new(),
            tempo: DEFAULT_TEMPO,
            effect_pool: BTreeMap::new(),
            stage: BTreeMap::new(),
            macros: BTreeMap::new(),
            macro_executors: BTreeMap::new(),
            osc_destinations: BTreeMap::new(),
            sounds: BTreeMap::new(),
            videos: BTreeMap::new(),
            sound: sound::SoundSetup::default(),
            speed_masters: [DEFAULT_TEMPO; SPEED_MASTERS],
            parked: BTreeMap::new(),
        }
    }
}

/// Sélection enregistrée, dans l'ordre où elle a été faite (utile aux effets).
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub targets: Vec<Target>,
}

/// Valeurs enregistrées pour une famille d'attributs, fixture par fixture.
/// Les paramètres sont désignés par leur nom, plus stable que leur position.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Preset {
    pub name: String,
    pub values: BTreeMap<FixtureId, BTreeMap<String, u16>>,
    /// Preset en éventail : par attribut (clé d'`Attribute`), 2 à 5 points en pourcentage,
    /// étalés sur la sélection au moment de l'appliquer. Vide : preset ordinaire.
    pub fan: BTreeMap<String, Vec<f32>>,
}

/// Points au plus d'un preset en éventail.
pub const FAN_POINTS: usize = 5;

/// Valeur d'une suite de points à la place `t` (0 à 1), en ligne droite de l'un à l'autre.
pub fn fan_at(points: &[f32], t: f32) -> Option<f32> {
    match points {
        [] => None,
        [only] => Some(*only),
        _ => {
            let x = t.clamp(0.0, 1.0) * (points.len() - 1) as f32;
            let index = (x.floor() as usize).min(points.len() - 2);
            let within = x - index as f32;
            Some(points[index] + (points[index + 1] - points[index]) * within)
        }
    }
}

/// Réduit des valeurs prises dans l'ordre de sélection à `FAN_POINTS` points au plus,
/// régulièrement espacés et toujours avec la première et la dernière.
pub fn fan_points(values: &[f32]) -> Vec<f32> {
    if values.len() <= FAN_POINTS {
        return values.to_vec();
    }
    let last = (values.len() - 1) as f32;
    (0..FAN_POINTS).map(|i| values[(last * i as f32 / (FAN_POINTS - 1) as f32).round() as usize]).collect()
}

impl Preset {
    pub fn is_fan(&self) -> bool {
        !self.fan.is_empty()
    }

    /// Valeur du preset pour un paramètre d'une fixture, à la manière de grandMA2 :
    /// - **sélectif** : la fixture a ses propres valeurs dans le preset ;
    /// - **global** : sinon, celles d'un appareil du même type enregistré dans le preset ;
    /// - **universel** : sinon, pour un paramètre continu (dimmer, pan, tilt, mélange de
    ///   couleurs, zoom…), la valeur du même attribut sur n'importe quel appareil du preset.
    ///
    /// Un projecteur ajouté au patch profite ainsi des presets existants.
    pub fn value_for(&self, patch: &Patch, fixture: FixtureId, parameter: &str) -> Option<u16> {
        if let Some(own) = self.values.get(&fixture) {
            return own.get(parameter).copied();
        }
        let patched = patch.get(fixture)?;
        let same_type = self
            .values
            .iter()
            .find(|(id, _)| patch.get(**id).is_some_and(|f| f.fixture_type.key == patched.fixture_type.key));
        if let Some((_, values)) = same_type {
            return values.get(parameter).copied();
        }
        let wanted = patched.mode().parameters.iter().find(|p| p.name == parameter).and_then(universal_key)?;
        self.values.iter().find_map(|(id, values)| {
            let source = patch.get(*id)?;
            source
                .mode()
                .parameters
                .iter()
                .filter(|p| universal_key(p).as_deref() == Some(wanted.as_str()))
                .find_map(|p| values.get(&p.name).copied())
        })
    }

    /// D'où viennent les valeurs d'une fixture : `None` si le preset ne la touche pas.
    pub fn reach(&self, patch: &Patch, fixture: FixtureId) -> Option<PresetReach> {
        if self.values.contains_key(&fixture) {
            return Some(PresetReach::Selective);
        }
        let patched = patch.get(fixture)?;
        if self.values.keys().any(|id| patch.get(*id).is_some_and(|f| f.fixture_type.key == patched.fixture_type.key)) {
            return Some(PresetReach::Global);
        }
        let reached = patched.mode().parameters.iter().any(|p| self.value_for(patch, fixture, &p.name).is_some());
        reached.then_some(PresetReach::Universal)
    }
}

/// Comment un preset atteint une fixture (voir [`Preset::value_for`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetReach {
    Selective,
    Global,
    Universal,
}

/// Attribut partagé par tous les appareils, pour les presets universels. Les paramètres à
/// plages (roues, gobos, shutter, macros) n'ont de sens que pour leur propre fiche.
fn universal_key(parameter: &folie_fixture::Parameter) -> Option<String> {
    use folie_fixture::Attribute as A;
    match parameter.attribute {
        A::Dimmer | A::Pan | A::Tilt | A::ColorMix(_) | A::ColorTemperature | A::Zoom | A::Focus | A::Iris => {
            Some(parameter.attribute.key())
        }
        _ => None,
    }
}

/// Show lu, avec ce qui n'a pas pu être restauré.
#[derive(Debug)]
pub struct Loaded {
    pub show: Show,
    pub warnings: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct ShowFile {
    format: String,
    version: u32,
    #[serde(default)]
    saved_with: String,
    #[serde(default)]
    fixture_types: BTreeMap<String, EmbeddedType>,
    #[serde(default)]
    patch: Vec<PatchEntry>,
    #[serde(default)]
    groups: Vec<GroupEntry>,
    #[serde(default)]
    presets: Vec<PresetEntry>,
    #[serde(default)]
    sequences: Vec<SequenceEntry>,
    /// Executor (en texte, clé JSON) -> {"sequence": 1, "mode": "go"}.
    /// Un simple numéro de séquence (anciens shows) est accepté aussi.
    #[serde(default)]
    executors: BTreeMap<String, Value>,
    /// Page -> nom.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pages: BTreeMap<String, String>,
    #[serde(default = "default_tempo")]
    tempo: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    effect_pool: Vec<PoolEffectEntry>,
    /// Fixture -> place sur scène.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    stage: BTreeMap<String, StagePlace>,
    /// Numéro -> macro.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    macros: BTreeMap<String, Macro>,
    /// Executor -> macro qu'il lance.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    macro_executors: BTreeMap<String, u32>,
    /// Nom -> « adresse:port ».
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    osc_destinations: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "sound::SoundSetup::is_empty")]
    sound: sound::SoundSetup,
    /// Numéro -> son ; chemins relatifs au dossier du show quand ils y sont.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sounds: BTreeMap<String, media::Sound>,
    /// Numéro -> clip vidéo ; chemins relatifs au dossier du show quand ils y sont.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    videos: BTreeMap<String, media::Video>,
    /// BPM des masters de vitesse ; absent : tous au tempo par défaut.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    speed_masters: Vec<f32>,
    /// Fixture -> paramètre -> valeur parquée.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    parked: BTreeMap<String, BTreeMap<String, u16>>,
}

#[derive(Serialize, Deserialize)]
struct PoolEffectEntry {
    number: u32,
    effect: EffectEntry,
}

fn default_tempo() -> f32 {
    DEFAULT_TEMPO
}

#[derive(Serialize, Deserialize)]
struct SequenceEntry {
    number: u32,
    name: String,
    cues: Vec<CueEntry>,
    /// Son dont la lecture fait partir les cues au temps TC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    follows_sound: Option<u32>,
    /// Clip vidéo dont la projection fait partir les cues au temps TC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    follows_video: Option<u32>,
}

#[derive(Serialize, Deserialize)]
struct CueEntry {
    /// "1", "1.5"…
    number: String,
    name: String,
    fade: f32,
    #[serde(default)]
    delay: f32,
    /// Fixture -> paramètre -> valeur : un nombre, "preset 4.1" ou "release".
    values: BTreeMap<String, BTreeMap<String, Value>>,
    /// Absent : les effets précédents continuent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effects: Option<Vec<EffectEntry>>,
    /// Famille ("position"…) -> temps propres.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    family_times: BTreeMap<String, TimingEntry>,
    /// Fixture -> paramètre -> temps propres.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    param_times: BTreeMap<String, BTreeMap<String, TimingEntry>>,
    /// Effets suivis arrêtés dans cette cue : la cue qui les a lancés et leur place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    stopped_effects: Vec<StoppedEffectEntry>,
    /// Commande jouée au départ de la cue.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    command: String,
    /// Départ au timecode, en secondes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    timecode: Option<f64>,
    /// Départ après la précédente : absent (Go), "follow" ou {"wait": secondes}.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trigger: Option<TriggerEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TriggerEntry {
    Follow,
    Wait(f32),
}

#[derive(Serialize, Deserialize)]
struct StoppedEffectEntry {
    cue: String,
    index: usize,
}

/// Temps propres dans le fichier ; un temps absent est celui de la cue.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct TimingEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    fade: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    delay: Option<f32>,
}

impl TimingEntry {
    fn from_timing(t: &ParamTiming) -> Self {
        Self { fade: t.fade, delay: t.delay }
    }

    fn into_timing(self) -> ParamTiming {
        let clamp = |t: Option<f32>| t.map(|t| t.clamp(0.0, 3600.0));
        ParamTiming { fade: clamp(self.fade), delay: clamp(self.delay) }
    }
}

/// Options d'un executor dans le fichier ; tout champ absent prend sa valeur par défaut.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct OptionsEntry {
    wrap: bool,
    auto_start: bool,
    auto_stop: bool,
    /// Faders en plus du principal : leurs fonctions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    extra_faders: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    fade_all: bool,
    fader: String,
    off_time: f32,
    back_time: Option<f32>,
    priority: String,
    protected: bool,
    fixed: bool,
    chaser: bool,
    chaser_bpm: f32,
    chaser_follow_tempo: bool,
    /// Fondu entre pas, en fraction du pas.
    chaser_step_fade: f32,
    chaser_direction: String,
    restart: String,
    ooo: bool,
    mib: bool,
    swop_protect: bool,
    kill_protect: bool,
    /// Couleur de repère, « #rrggbb ».
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    /// Master de vitesse suivi, de 1 à 4.
    #[serde(skip_serializing_if = "Option::is_none")]
    speed_master: Option<u8>,
}

impl Default for OptionsEntry {
    fn default() -> Self {
        Self::from_options(&ExecutorOptions::default())
    }
}

impl OptionsEntry {
    fn from_options(o: &ExecutorOptions) -> Self {
        Self {
            wrap: o.wrap,
            auto_start: o.auto_start,
            auto_stop: o.auto_stop,
            fader: o.fader.key().into(),
            extra_faders: o.extras().map(|f| f.key().to_string()).collect(),
            fade_all: o.fade_all,
            off_time: o.off_time,
            back_time: o.back_time,
            priority: o.priority.key().into(),
            protected: o.protected,
            fixed: o.fixed,
            chaser: o.chaser,
            chaser_bpm: o.chaser_settings.bpm,
            chaser_follow_tempo: o.chaser_settings.follow_tempo,
            chaser_step_fade: o.chaser_settings.step_fade,
            chaser_direction: o.chaser_settings.direction.key().into(),
            restart: o.restart.key().into(),
            ooo: o.ooo,
            mib: o.mib,
            swop_protect: o.swop_protect,
            kill_protect: o.kill_protect,
            color: o.color.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}")),
            speed_master: o.speed_master,
        }
    }

    fn into_options(self) -> ExecutorOptions {
        let mut extra_faders = [None; cues::MAX_EXTRA_FADERS];
        for (slot, key) in extra_faders.iter_mut().zip(&self.extra_faders) {
            *slot = FaderFunction::from_key(key);
        }
        let mut options = ExecutorOptions {
            extra_faders,
            fade_all: self.fade_all,
            wrap: self.wrap,
            auto_start: self.auto_start,
            auto_stop: self.auto_stop,
            fader: FaderFunction::from_key(&self.fader).unwrap_or_default(),
            off_time: self.off_time.clamp(0.0, 3600.0),
            back_time: self.back_time.map(|t| t.clamp(0.0, 3600.0)),
            priority: Priority::from_key(&self.priority).unwrap_or_default(),
            protected: self.protected,
            fixed: self.fixed,
            chaser: self.chaser,
            chaser_settings: ChaserSettings {
                bpm: if self.chaser_bpm.is_finite() { self.chaser_bpm.clamp(1.0, 999.0) } else { 120.0 },
                follow_tempo: self.chaser_follow_tempo,
                step_fade: if self.chaser_step_fade.is_finite() { self.chaser_step_fade.clamp(0.0, 1.0) } else { 0.0 },
                direction: ChaserDirection::from_key(&self.chaser_direction).unwrap_or_default(),
            },
            restart: RestartMode::from_key(&self.restart).unwrap_or_default(),
            ooo: self.ooo,
            mib: self.mib,
            swop_protect: self.swop_protect,
            kill_protect: self.kill_protect,
            color: self.color.as_deref().and_then(parse_color),
            speed_master: self.speed_master.filter(|m| (1..=SPEED_MASTERS as u8).contains(m)),
        };
        options.normalize_faders();
        options
    }
}

/// « #rrggbb » -> couleur ; illisible : aucune.
fn parse_color(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn cue_value_to_json(value: &CueValue) -> Value {
    match value {
        CueValue::Value(v) => Value::from(*v),
        CueValue::Preset(family, number) => Value::from(format!("preset {}.{number}", family.preset_number())),
        CueValue::Release => Value::from("release"),
    }
}

fn cue_value_from_json(value: &Value) -> Option<CueValue> {
    match value {
        Value::Number(n) => n.as_u64().and_then(|v| u16::try_from(v).ok()).map(CueValue::Value),
        Value::String(s) if s == "release" => Some(CueValue::Release),
        Value::String(s) => {
            let (family, number) = s.strip_prefix("preset ")?.split_once('.')?;
            let family = FeatureGroup::from_preset_number(family.parse().ok()?)?;
            Some(CueValue::Preset(family, number.parse().ok()?))
        }
        _ => None,
    }
}

#[derive(Serialize, Deserialize)]
struct GroupEntry {
    number: u32,
    name: String,
    /// "5" ou "5.3", dans l'ordre de sélection.
    targets: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct PresetEntry {
    family: String,
    number: u32,
    name: String,
    /// Numéro de fixture (en texte, clé JSON) -> paramètre -> valeur 16 bits.
    values: BTreeMap<String, BTreeMap<String, u16>>,
    /// Preset en éventail : attribut -> points en pourcentage.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    fan: BTreeMap<String, Vec<f32>>,
}

#[derive(Serialize, Deserialize)]
struct EmbeddedType {
    manufacturer: String,
    /// Fiche OFL d'origine, telle quelle.
    ofl: Value,
}

#[derive(Serialize, Deserialize)]
struct PatchEntry {
    id: u32,
    name: String,
    #[serde(rename = "type")]
    fixture_type: String,
    /// Nom du mode plutôt que son index : il reste valable si la fiche évolue.
    mode: String,
    /// Univers en base 1, comme dans l'interface.
    universe: usize,
    address: u16,
    /// Montage d'un asservi : pan et tilt inversés ou échangés à la sortie.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    invert_pan: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    invert_tilt: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    swap_pan_tilt: bool,
}

pub fn to_json(show: &Show) -> String {
    let mut fixture_types = BTreeMap::new();
    for f in show.patch.fixtures() {
        let t = &f.fixture_type;
        fixture_types.entry(t.key.clone()).or_insert_with(|| EmbeddedType {
            manufacturer: t.manufacturer.clone(),
            ofl: serde_json::from_str(&t.ofl_source).unwrap_or(Value::Null),
        });
    }
    let patch = show
        .patch
        .fixtures()
        .iter()
        .map(|f| {
            let orientation = show.patch.orientation(f.id);
            PatchEntry {
                id: f.id.0,
                name: f.name.clone(),
                fixture_type: f.fixture_type.key.clone(),
                mode: f.mode().name.clone(),
                universe: f.universe + 1,
                address: f.address,
                invert_pan: orientation.invert_pan,
                invert_tilt: orientation.invert_tilt,
                swap_pan_tilt: orientation.swap_pan_tilt,
            }
        })
        .collect();
    let groups = show
        .groups
        .iter()
        .map(|(number, g)| GroupEntry {
            number: *number,
            name: g.name.clone(),
            targets: g.targets.iter().map(Target::to_string).collect(),
        })
        .collect();
    let presets = show
        .presets
        .iter()
        .map(|((family, number), p)| PresetEntry {
            family: family.key().into(),
            number: *number,
            name: p.name.clone(),
            values: p.values.iter().map(|(id, v)| (id.to_string(), v.clone())).collect(),
            fan: p.fan.clone(),
        })
        .collect();
    let sequences = show
        .sequences
        .iter()
        .map(|(number, sequence)| SequenceEntry {
            number: *number,
            name: sequence.name.clone(),
            follows_sound: sequence.follows_sound,
            follows_video: sequence.follows_video,
            cues: sequence
                .cues
                .iter()
                .map(|(n, cue)| CueEntry {
                    number: n.to_string(),
                    name: cue.name.clone(),
                    fade: cue.fade,
                    delay: cue.delay,
                    values: cue
                        .values
                        .iter()
                        .map(|(id, params)| {
                            (id.to_string(), params.iter().map(|(p, v)| (p.clone(), cue_value_to_json(v))).collect())
                        })
                        .collect(),
                    effects: cue.effects.as_ref().map(|e| e.iter().map(EffectEntry::from_effect).collect()),
                    family_times: cue
                        .family_times
                        .iter()
                        .map(|(family, t)| (family.key().to_string(), TimingEntry::from_timing(t)))
                        .collect(),
                    param_times: cue
                        .param_times
                        .iter()
                        .map(|(id, params)| {
                            (id.to_string(), params.iter().map(|(p, t)| (p.clone(), TimingEntry::from_timing(t))).collect())
                        })
                        .collect(),
                    stopped_effects: cue
                        .stopped_effects
                        .iter()
                        .map(|(origin, index)| StoppedEffectEntry { cue: origin.to_string(), index: *index })
                        .collect(),
                    command: cue.command.clone(),
                    timecode: cue.timecode,
                    trigger: match cue.trigger {
                        CueTrigger::Go => None,
                        CueTrigger::Follow => Some(TriggerEntry::Follow),
                        CueTrigger::Wait(seconds) => Some(TriggerEntry::Wait(seconds)),
                    },
                })
                .collect(),
        })
        .collect();
    let executors = show
        .executors
        .iter()
        .map(|(e, x)| {
            let options = serde_json::to_value(OptionsEntry::from_options(&x.options)).unwrap_or_default();
            (e.to_string(), serde_json::json!({ "sequence": x.sequence, "mode": x.mode.key(), "options": options }))
        })
        .collect();
    let file = ShowFile {
        format: FORMAT.into(),
        version: VERSION,
        saved_with: concat!("Folie-DMX ", env!("CARGO_PKG_VERSION")).into(),
        fixture_types,
        patch,
        groups,
        presets,
        sequences,
        executors,
        pages: show.pages.iter().map(|(n, name)| (n.to_string(), name.clone())).collect(),
        tempo: show.tempo,
        effect_pool: show
            .effect_pool
            .iter()
            .map(|(number, effect)| PoolEffectEntry { number: *number, effect: EffectEntry::from_effect(effect) })
            .collect(),
        stage: show.stage.iter().map(|(id, place)| (id.to_string(), *place)).collect(),
        macros: show.macros.iter().map(|(n, m)| (n.to_string(), m.clone())).collect(),
        macro_executors: show.macro_executors.iter().map(|(e, m)| (e.to_string(), *m)).collect(),
        osc_destinations: show.osc_destinations.clone(),
        sounds: show.sounds.iter().map(|(n, s)| (n.to_string(), s.clone())).collect(),
        videos: show.videos.iter().map(|(n, v)| (n.to_string(), v.clone())).collect(),
        sound: show.sound.clone(),
        speed_masters: if show.speed_masters == [DEFAULT_TEMPO; SPEED_MASTERS] { Vec::new() } else { show.speed_masters.to_vec() },
        parked: show.parked.iter().map(|(id, values)| (id.to_string(), values.clone())).collect(),
    };
    serde_json::to_string_pretty(&file).expect("un show se sérialise toujours")
}

pub fn from_json(json: &str, library: &Library) -> Result<Loaded, ShowError> {
    // Vérifie l'en-tête avant tout le reste, pour un message d'erreur clair.
    let header: Value = serde_json::from_str(json)?;
    if header.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(ShowError::NotAShow);
    }
    let version = header.get("version").and_then(Value::as_u64).unwrap_or(0) as u32;
    if version > VERSION {
        return Err(ShowError::TooNew(version));
    }
    let file: ShowFile = serde_json::from_value(header)?;

    let mut warnings = Vec::new();
    let types = resolve_types(&file.fixture_types, library, &mut warnings);

    let mut patch = Patch::default();
    for entry in file.patch {
        let what = format!("Fixture {} ({})", entry.id, entry.name);
        // Un show écrit à la main peut omettre les fiches : la bibliothèque complète.
        let Some(fixture_type) = types.get(&entry.fixture_type).or_else(|| library.get(&entry.fixture_type)) else {
            warnings.push(format!("{what} : fiche « {} » introuvable", entry.fixture_type));
            continue;
        };
        let Some(mode) = fixture_type.modes.iter().position(|m| m.name == entry.mode) else {
            warnings.push(format!("{what} : mode « {} » introuvable", entry.mode));
            continue;
        };
        let orientation = Orientation {
            invert_pan: entry.invert_pan,
            invert_tilt: entry.invert_tilt,
            swap_pan_tilt: entry.swap_pan_tilt,
        };
        let fixture = PatchedFixture {
            id: FixtureId(entry.id),
            name: entry.name,
            fixture_type: fixture_type.clone(),
            mode,
            universe: entry.universe.saturating_sub(1),
            address: entry.address,
        };
        let id = fixture.id;
        match patch.add(fixture) {
            Ok(()) => patch.set_orientation(id, orientation).expect("fixture à l'instant patchée"),
            Err(err) => warnings.push(format!("{what} : {err}")),
        }
    }
    let mut groups = BTreeMap::new();
    for entry in file.groups {
        let mut targets = Vec::new();
        for text in &entry.targets {
            match text.parse::<Target>() {
                Ok(t) if patch.contains(t) => targets.push(t),
                _ => warnings.push(format!("Groupe {} : « {text} » n'est pas patché, retiré", entry.number)),
            }
        }
        groups.insert(entry.number, Group { name: entry.name, targets });
    }

    let mut presets = BTreeMap::new();
    for entry in file.presets {
        let Some(family) = FeatureGroup::from_key(&entry.family) else {
            warnings.push(format!("Preset « {} » : famille inconnue « {} »", entry.name, entry.family));
            continue;
        };
        let mut values = BTreeMap::new();
        for (id, parameters) in entry.values {
            match id.parse::<u32>().map(FixtureId) {
                Ok(id) if patch.get(id).is_some() => {
                    values.insert(id, parameters);
                }
                _ => warnings.push(format!(
                    "Preset {}.{} : fixture {id} absente du patch, valeurs retirées",
                    family.preset_number(),
                    entry.number
                )),
            }
        }
        let fan: BTreeMap<String, Vec<f32>> = entry
            .fan
            .into_iter()
            .filter(|(attribute, points)| Attribute::from_key(attribute).is_some() && !points.is_empty())
            .map(|(attribute, points)| (attribute, fan_points(&points).into_iter().map(|p| p.clamp(0.0, 100.0)).collect()))
            .collect();
        presets.insert((family, entry.number), Preset { name: entry.name, values, fan });
    }

    let mut sequences = BTreeMap::new();
    for entry in file.sequences {
        let mut cues = BTreeMap::new();
        for cue_entry in entry.cues {
            let what = format!("Séquence {}, cue {}", entry.number, cue_entry.number);
            let Ok(number) = cue_entry.number.parse::<CueNumber>() else {
                warnings.push(format!("{what} : numéro illisible, cue retirée"));
                continue;
            };
            let effects = cue_entry.effects.map(|entries| {
                entries.into_iter().filter_map(|e| e.into_effect(|t| patch.contains(t))).collect()
            });
            let mut cue = Cue {
                name: cue_entry.name,
                fade: cue_entry.fade.max(0.0),
                delay: cue_entry.delay.max(0.0),
                values: BTreeMap::new(),
                effects,
                family_times: BTreeMap::new(),
                param_times: BTreeMap::new(),
                stopped_effects: cue_entry
                    .stopped_effects
                    .iter()
                    .filter_map(|s| Some((s.cue.parse::<CueNumber>().ok()?, s.index)))
                    .collect(),
                command: cue_entry.command,
                timecode: cue_entry.timecode.filter(|t| t.is_finite() && *t >= 0.0),
                trigger: match cue_entry.trigger {
                    None => CueTrigger::Go,
                    Some(TriggerEntry::Follow) => CueTrigger::Follow,
                    Some(TriggerEntry::Wait(seconds)) if seconds.is_finite() => CueTrigger::Wait(seconds.clamp(0.0, 3600.0)),
                    Some(TriggerEntry::Wait(_)) => CueTrigger::Go,
                },
            };
            for (family, timing) in cue_entry.family_times {
                match FeatureGroup::from_key(&family) {
                    Some(family) => {
                        cue.family_times.insert(family, timing.into_timing());
                    }
                    None => warnings.push(format!("{what} : famille « {family} » inconnue, temps ignorés")),
                }
            }
            for (id, params) in cue_entry.param_times {
                match id.parse::<u32>().ok().map(FixtureId).filter(|id| patch.get(*id).is_some()) {
                    Some(id) => {
                        let times = params.into_iter().map(|(p, t)| (p, t.into_timing())).collect();
                        cue.param_times.insert(id, times);
                    }
                    None => warnings.push(format!("{what} : fixture {id} absente du patch, temps retirés")),
                }
            }
            for (id, params) in cue_entry.values {
                let Some(id) = id.parse::<u32>().ok().map(FixtureId).filter(|id| patch.get(*id).is_some()) else {
                    warnings.push(format!("{what} : fixture {id} absente du patch, valeurs retirées"));
                    continue;
                };
                let mut values = BTreeMap::new();
                for (param, raw) in params {
                    match cue_value_from_json(&raw) {
                        Some(v) => {
                            values.insert(param, v);
                        }
                        None => warnings.push(format!("{what} : valeur illisible pour {param}")),
                    }
                }
                cue.values.insert(id, values);
            }
            cues.insert(number, cue);
        }
        sequences.insert(entry.number, Sequence { name: entry.name, cues, follows_sound: entry.follows_sound, follows_video: entry.follows_video });
    }
    let mut executors = BTreeMap::new();
    for (executor, raw) in file.executors {
        let (sequence, mode, options) = match &raw {
            Value::Number(n) => (n.as_u64(), Some(ExecutorMode::Go), ExecutorOptions::default()),
            Value::Object(o) => (
                o.get("sequence").and_then(Value::as_u64),
                o.get("mode").and_then(Value::as_str).map_or(Some(ExecutorMode::Go), ExecutorMode::from_key),
                o.get("options")
                    .and_then(|v| serde_json::from_value::<OptionsEntry>(v.clone()).ok())
                    .map(OptionsEntry::into_options)
                    .unwrap_or_default(),
            ),
            _ => (None, None, ExecutorOptions::default()),
        };
        match (executor.parse::<u32>(), sequence.map(|s| s as u32), mode) {
            (Ok(executor), Some(sequence), Some(mode)) if sequences.contains_key(&sequence) => {
                executors.insert(executor, Executor { sequence, mode, options });
            }
            _ => warnings.push(format!("Executor {executor} : illisible ou séquence introuvable, retiré")),
        }
    }

    let mut pages = BTreeMap::new();
    for (page, name) in file.pages {
        match page.parse::<u32>() {
            Ok(n) if (1..=MAX_PAGE).contains(&n) => {
                pages.insert(n, name);
            }
            _ => warnings.push(format!("Page « {page} » : numéro invalide, nom ignoré")),
        }
    }

    let mut effect_pool = BTreeMap::new();
    for entry in file.effect_pool {
        match entry.effect.into_template() {
            Some(effect) => {
                effect_pool.insert(entry.number, effect);
            }
            None => warnings.push(format!("Effet {} du pool : illisible, retiré", entry.number)),
        }
    }

    let mut stage = BTreeMap::new();
    for (id, place) in file.stage {
        match id.parse::<u32>().ok().map(FixtureId).filter(|id| patch.get(*id).is_some()) {
            Some(id) => {
                stage.insert(id, place);
            }
            None => warnings.push(format!("Scène : fixture {id} absente du patch, place retirée")),
        }
    }

    let mut macros = BTreeMap::new();
    for (number, m) in file.macros {
        match number.parse::<u32>() {
            Ok(n) => {
                macros.insert(n, m);
            }
            Err(_) => warnings.push(format!("Macro « {number} » : numéro illisible, retirée")),
        }
    }
    let mut macro_executors = BTreeMap::new();
    for (executor, number) in file.macro_executors {
        match executor.parse::<u32>() {
            Ok(e) if macros.contains_key(&number) => {
                macro_executors.insert(e, number);
            }
            _ => warnings.push(format!("Executor {executor} : macro {number} introuvable, retirée")),
        }
    }

    let tempo = file.tempo.clamp(1.0, 999.0);
    let osc_destinations = file.osc_destinations;
    let mut sounds = BTreeMap::new();
    for (number, sound) in file.sounds {
        match number.parse::<u32>() {
            Ok(n) if n > 0 => {
                sounds.insert(n, sound);
            }
            _ => warnings.push(format!("son « {number} » : numéro invalide, ignoré")),
        }
    }
    let mut videos = BTreeMap::new();
    for (number, video) in file.videos {
        match number.parse::<u32>() {
            Ok(n) if n > 0 => {
                videos.insert(n, video);
            }
            _ => warnings.push(format!("vidéo « {number} » : numéro invalide, ignorée")),
        }
    }
    let sound = file.sound;
    let mut speed_masters = [DEFAULT_TEMPO; SPEED_MASTERS];
    for (slot, bpm) in speed_masters.iter_mut().zip(file.speed_masters) {
        *slot = if bpm.is_finite() { bpm.clamp(1.0, 999.0) } else { DEFAULT_TEMPO };
    }
    let mut parked = BTreeMap::new();
    for (id, values) in file.parked {
        match id.parse::<u32>().ok().map(FixtureId).filter(|id| patch.get(*id).is_some()) {
            Some(id) => {
                parked.insert(id, values);
            }
            None => warnings.push(format!("Park : fixture {id} absente du patch, libérée")),
        }
    }
    let show = Show {
        patch,
        groups,
        presets,
        sequences,
        executors,
        pages,
        tempo,
        effect_pool,
        stage,
        macros,
        macro_executors,
        osc_destinations,
        sounds,
        videos,
        sound,
        speed_masters,
        parked,
    };
    Ok(Loaded { show, warnings })
}

/// Fiche à utiliser pour chaque type du show : la copie embarquée en priorité,
/// la bibliothèque en secours.
fn resolve_types(
    embedded: &BTreeMap<String, EmbeddedType>,
    library: &Library,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, Arc<FixtureType>> {
    let mut types = BTreeMap::new();
    for (key, e) in embedded {
        let in_library = library.get(key);
        // Images de gobos que la fiche du show désigne sans les porter (show enregistré
        // avant qu'elles existent) : celles livrées avec Folie.
        let parsed = (!e.ofl.is_null())
            .then(|| {
                let text = e.ofl.to_string();
                let text = gobo::embed(&text, |k| library.gobo(k)).unwrap_or(text);
                ofl::parse(&text, key, &e.manufacturer)
            })
            .transpose();
        let fixture_type = match (parsed, in_library) {
            (Ok(Some(t)), library_type) => {
                // Images de gobos mises à part.
                let library_ofl = library_type.and_then(|l| serde_json::from_str::<Value>(&l.ofl_source).ok());
                let same = library_ofl.as_ref().is_none_or(|l| gobo::strip(l) == gobo::strip(&e.ofl));
                if !same {
                    warnings.push(format!(
                        "La fiche « {key} » du show diffère de la bibliothèque : la version du show est utilisée"
                    ));
                }
                Arc::new(t)
            }
            (Ok(None), Some(l)) => l.clone(),
            (Err(err), Some(l)) => {
                warnings.push(format!("Fiche « {key} » du show illisible ({err}) : version de la bibliothèque utilisée"));
                l.clone()
            }
            (Ok(None), None) => continue,
            (Err(err), None) => {
                warnings.push(format!("Fiche « {key} » du show illisible : {err}"));
                continue;
            }
        };
        types.insert(key.clone(), fixture_type);
    }
    types
}

/// Écrit le show de façon atomique : un fichier temporaire est écrit puis
/// renommé, si bien qu'une coupure ne laisse jamais un show à moitié écrit.
pub fn save(show: &Show, path: &Path) -> Result<(), ShowError> {
    let io = |source| ShowError::Io { path: path.to_path_buf(), source };
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);

    // Sons rangés à côté du show : chemins relatifs, pour que tout se déplace ensemble.
    let dir = path.parent();
    let mut written = show.clone();
    for sound in written.sounds.values_mut() {
        sound.file = media::relative(&sound.file, dir);
    }
    for video in written.videos.values_mut() {
        video.file = media::relative(&video.file, dir);
    }
    let mut file = std::fs::File::create(&tmp).map_err(io)?;
    file.write_all(to_json(&written).as_bytes()).map_err(io)?;
    file.sync_all().map_err(io)?;
    drop(file);
    std::fs::rename(&tmp, path).map_err(io)
}

pub fn load(path: &Path, library: &Library) -> Result<Loaded, ShowError> {
    let json = std::fs::read_to_string(path)
        .map_err(|source| ShowError::Io { path: path.to_path_buf(), source })?;
    let mut loaded = from_json(&json, library)?;
    let dir = path.parent();
    for (number, sound) in loaded.show.sounds.iter_mut() {
        sound.file = media::absolute(&sound.file, dir);
        if !sound.file.is_file() {
            loaded.warnings.push(format!("son {number} « {} » : fichier introuvable ({})", sound.name, sound.file.display()));
        }
    }
    for (number, video) in loaded.show.videos.iter_mut() {
        video.file = media::absolute(&video.file, dir);
        if !video.file.is_file() {
            loaded.warnings.push(format!("vidéo {number} « {} » : fichier introuvable ({})", video.name, video.file.display()));
        }
    }
    Ok(loaded)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un son pris n'importe où : copié à côté du show, chemin relatif dans le fichier,
    /// retrouvé quand on déplace le dossier du show.
    #[test]
    fn sounds_travel_with_the_show() {
        let root = std::env::temp_dir().join(format!("folie-media-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (elsewhere, tour) = (root.join("ailleurs"), root.join("tournee"));
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir_all(&tour).unwrap();
        std::fs::write(elsewhere.join("pluie.wav"), b"RIFF son 1").unwrap();
        let other = root.join("autre");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("pluie.wav"), b"RIFF son 2, autre contenu").unwrap();

        let mut show = Show::default();
        show.sounds.insert(1, media::Sound { gain_db: -3.0, ..media::Sound::from_file(&elsewhere.join("pluie.wav")) });
        show.sounds.insert(2, media::Sound::from_file(&other.join("pluie.wav")));
        show.sounds.insert(3, media::Sound::from_file(&root.join("absent.wav")));
        std::fs::write(elsewhere.join("ciel.mp4"), b"pas vraiment une video").unwrap();
        show.videos.insert(4, media::Video { looped: true, ..media::Video::from_file(&elsewhere.join("ciel.mp4")) });
        let path = tour.join("concert.folie");
        assert!(media::gather_videos(&mut show.videos, &path).is_empty());
        let problems = media::gather(&mut show.sounds, &path);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("son 3"));
        assert_eq!(show.sounds[&1].file, tour.join("concert-sons/pluie.wav"));
        assert_eq!(show.sounds[&2].file, tour.join("concert-sons/pluie 2.wav"), "même nom, autre contenu");
        assert!(show.sounds[&1].file.is_file() && elsewhere.join("pluie.wav").is_file(), "copié, pas déplacé");
        save(&show, &path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"concert-sons/pluie.wav\""), "relatif dans le fichier");

        // Le dossier part en tournée ailleurs : les sons suivent.
        let moved = root.join("ailleurs-encore");
        std::fs::rename(&tour, &moved).unwrap();
        let loaded = load(&moved.join("concert.folie"), &library()).unwrap();
        assert_eq!(loaded.show.sounds[&1].file, moved.join("concert-sons/pluie.wav"));
        assert_eq!(loaded.show.videos[&4].file, moved.join("concert-videos/ciel.mp4"));
        assert!(loaded.show.videos[&4].looped);
        assert_eq!(loaded.show.sounds[&1].gain_db, -3.0);
        assert!(loaded.warnings.iter().any(|w| w.contains("son 3")), "{:?}", loaded.warnings);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn library() -> Library {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let (library, errors) = Library::load_dir(root);
        assert!(errors.is_empty());
        library
    }

    fn sample(library: &Library) -> Show {
        let mut patch = Patch::default();
        let mut add = |id, key: &str, mode, address| {
            let fixture_type = library.get(key).unwrap().clone();
            let name = format!("{} {id}", fixture_type.name);
            patch
                .add(PatchedFixture { id: FixtureId(id), name, fixture_type, mode, universe: 0, address })
                .unwrap();
        };
        add(1, "martin/rush-mh-6-wash", 0, 1);
        add(2, "martin/rush-mh-6-wash", 0, 15);
        add(10, "showtec/sunstrip-active-mkii", 3, 101);
        let groups = BTreeMap::from([(
            3,
            Group { name: "Cour".into(), targets: vec!["2".parse().unwrap(), "10.4".parse().unwrap()] },
        )]);
        let values = BTreeMap::from([(FixtureId(1), BTreeMap::from([("Red".to_string(), 65_535)]))]);
        let presets = BTreeMap::from([((FeatureGroup::Color, 1), Preset { name: "Rouge".into(), values, fan: BTreeMap::new() })]);
        let mut cue = Cue::new("Entrée".into());
        cue.fade = 4.5;
        cue.values.insert(
            FixtureId(1),
            BTreeMap::from([
                ("Dimmer".to_string(), CueValue::Value(65_535)),
                ("Red".to_string(), CueValue::Preset(FeatureGroup::Color, 1)),
                ("Pan".to_string(), CueValue::Release),
            ]),
        );
        let mut wave = effects::templates()[2].clone();
        wave.targets = vec!["1".parse().unwrap(), "10.2".parse().unwrap()];
        let mut circle = effects::templates()[3].clone();
        circle.targets = vec!["1".parse().unwrap()];
        assert!(circle.lines.iter().all(|l| l.relative), "le cercle tourne autour de la position");
        let mut chaser = effects::templates()[1].clone();
        chaser.lines[0].duty = 20.0;
        chaser.fade_in = 2.0;
        chaser.fade_out = 3.5;
        chaser.targets = vec!["1".parse().unwrap()];
        let mut sparkle = effects::templates()[6].clone();
        assert_eq!(sparkle.lines[0].waveform, Waveform::Random);
        sparkle.targets = vec!["1".parse().unwrap()];
        cue.effects = Some(vec![wave, circle, chaser, sparkle]);
        cue.family_times.insert(FeatureGroup::Position, ParamTiming { fade: Some(4.0), delay: None });
        cue.param_times
            .entry(FixtureId(1))
            .or_default()
            .insert("Pan".into(), ParamTiming { fade: Some(6.0), delay: Some(1.0) });
        cue.command = r#"Osc "Reaper" "/marker/1"; Osc "Reaper" "/play""#.into();
        cue.timecode = Some(83.4);
        let mut cues = BTreeMap::from([(CueNumber::whole(1), cue)]);
        let mut black = Cue::new("Noir".into());
        black.stopped_effects.insert((CueNumber::whole(1), 1)); // le cercle s'arrête, la vague continue
        black.trigger = CueTrigger::Wait(1.5);
        let mut follow = Cue::new("Suite".into());
        follow.trigger = CueTrigger::Follow;
        cues.insert("1.5".parse().unwrap(), black);
        cues.insert(CueNumber::whole(2), follow);
        let sequences = BTreeMap::from([(1, Sequence { name: "Spectacle".into(), cues, follows_sound: Some(2), follows_video: None })]);
        let executors = BTreeMap::from([
            (1, Executor::new(1)),
            (11, Executor { sequence: 1, mode: ExecutorMode::Flash, options: ExecutorOptions::default() }),
            (
                3,
                Executor {
                    sequence: 1,
                    mode: ExecutorMode::Swop,
                    options: ExecutorOptions {
                        chaser: true,
                        chaser_settings: ChaserSettings {
                            bpm: 90.0,
                            follow_tempo: true,
                            step_fade: 0.5,
                            direction: ChaserDirection::Bounce,
                        },
                        fader: FaderFunction::Crossfade,
                        speed_master: Some(2),
                        restart: RestartMode::Current,
                        ooo: true,
                        mib: true,
                        swop_protect: true,
                        kill_protect: true,
                        ..Default::default()
                    },
                },
            ),
            (
                2,
                Executor {
                    sequence: 1,
                    mode: ExecutorMode::Go,
                    options: ExecutorOptions {
                        wrap: true,
                        fader: FaderFunction::Temp,
                        color: Some([0x3c, 0x82, 0xe6]),
                        off_time: 3.0,
                        back_time: Some(1.5),
                        priority: Priority::High,
                        protected: true,
                        ..Default::default()
                    },
                },
            ),
            (
                executor_id(2, 1),
                Executor {
                    sequence: 1,
                    mode: ExecutorMode::Go,
                    options: ExecutorOptions { fixed: true, ..Default::default() },
                },
            ),
        ]);
        let pages = BTreeMap::from([(2, "Acte 2".to_string())]);
        let hanging = Orientation { invert_pan: true, swap_pan_tilt: true, ..Default::default() };
        patch.set_orientation(FixtureId(1), hanging).unwrap();
        let mut ballet = effects::templates()[3].clone();
        ballet.name = "Ballet".into();
        ballet.spread = 180.0;
        let effect_pool = BTreeMap::from([(2, ballet)]);
        let stage = BTreeMap::from([(FixtureId(1), StagePlace { x: -2.5, y: 0.0, z: 3.0, floor: true })]);
        let lines = vec!["Fixture 1 Thru 4".to_string(), "At 100".into(), "Wait 2".into(), "Go Executor 2".into()];
        let macros = BTreeMap::from([(3, Macro { name: "Ouverture".into(), lines })]);
        let macro_executors = BTreeMap::from([(7, 3)]);
        let osc_destinations = BTreeMap::from([("Reaper".to_string(), "127.0.0.1:8000".to_string())]);
        Show {
            patch,
            groups,
            presets,
            sequences,
            executors,
            pages,
            tempo: 98.0,
            effect_pool,
            stage,
            macros,
            macro_executors,
            osc_destinations,
            sounds: BTreeMap::from([(
                2,
                media::Sound {
                    name: "Pluie".into(),
                    // Absolu sur chaque système (sous Windows, « /sons » n'en est pas un).
                    file: if cfg!(windows) { "C:\\sons\\pluie.wav".into() } else { "/sons/pluie.wav".into() },
                    start: 1.5,
                    end: Some(30.0),
                    gain_db: -6.0,
                    fade_in: 2.0,
                    fade_out: 3.0,
                    looped: true,
                    group: 4,
                    pair: 2,
                    then: Some(2),
                    transition: media::Transition::Crossfade(1.5),
                    markers: vec![media::Marker { time: 12.5, name: "Tonnerre".into(), command: "Go Executor 2; Sound 3".into() }],
                },
            )]),
            videos: BTreeMap::from([(2, media::Video { name: "Ciel".into(), fade_in: 2.0, end: Some(8.5), ..media::Video::from_file(Path::new("/clips/ciel.mov")) })]),
            sound: sound::SoundSetup {
                tempo: true,
                reactions: vec![
                    sound::SoundReaction { executor: 1, reaction: sound::Reaction::Step { every: 2 } },
                    sound::SoundReaction {
                        executor: 11,
                        reaction: sound::Reaction::Fader { band: sound::Band::Bass, min: 0.2, max: 1.0 },
                    },
                ],
            },
            speed_masters: [120.0, 96.0, 120.0, 140.0],
            parked: BTreeMap::from([(FixtureId(2), BTreeMap::from([("Dimmer".to_string(), 32_768)]))]),
        }
    }

    fn summary(show: &Show) -> Vec<(u32, String, String, u16)> {
        show.patch
            .fixtures()
            .iter()
            .map(|f| (f.id.0, f.fixture_type.key.clone(), f.mode().name.clone(), f.address))
            .collect()
    }

    #[test]
    fn round_trip_through_a_file() {
        let library = library();
        let show = sample(&library);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("concert.folie");

        save(&show, &path).unwrap();
        let loaded = load(&path, &library).unwrap();
        // Seuls avertissements : le son et le clip de l'exemple n'existent pas sur le disque.
        let (missing, clip) = (show.sounds[&2].file.display(), show.videos[&2].file.display());
        assert_eq!(
            loaded.warnings,
            [format!("son 2 « Pluie » : fichier introuvable ({missing})"), format!("vidéo 2 « Ciel » : fichier introuvable ({clip})")]
        );
        assert_eq!(loaded.show.sounds, show.sounds, "réglages des sons relus");
        assert_eq!(loaded.show.videos, show.videos, "réglages des clips relus");
        assert_eq!(summary(&loaded.show), summary(&show));
        for f in show.patch.fixtures() {
            assert_eq!(loaded.show.patch.orientation(f.id), show.patch.orientation(f.id), "montage des asservis");
        }
        assert!(loaded.show.patch.orientation(FixtureId(1)).swap_pan_tilt);
        assert_eq!(loaded.show.patch.fixtures()[2].mode().name, "Individual");
        assert_eq!(loaded.show.groups, show.groups);
        assert_eq!(loaded.show.presets, show.presets);
        assert_eq!(loaded.show.sequences, show.sequences);
        assert_eq!(loaded.show.executors, show.executors);
        assert_eq!(loaded.show.pages, show.pages);
        assert_eq!(loaded.show.effect_pool, show.effect_pool);
        assert_eq!(loaded.show.stage, show.stage);
        assert_eq!(loaded.show.macros, show.macros);
        assert_eq!(loaded.show.macro_executors, show.macro_executors);
        assert_eq!(loaded.show.tempo, 98.0);
        assert_eq!(loaded.show.speed_masters, show.speed_masters);
        assert_eq!(loaded.show.parked, show.parked);
        // L'écriture atomique ne laisse rien derrière elle.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn opens_without_the_library_thanks_to_embedded_types() {
        let library = library();
        let json = to_json(&sample(&library));
        let loaded = from_json(&json, &Library::default()).unwrap();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(summary(&loaded.show), summary(&sample(&library)));
    }

    #[test]
    fn tolerates_damaged_entries() {
        let library = library();
        let mut file: Value = serde_json::from_str(&to_json(&sample(&library))).unwrap();
        file["patch"][0]["mode"] = "Mode disparu".into();
        file["patch"][1]["address"] = 600.into();
        let loaded = from_json(&file.to_string(), &library).unwrap();
        assert_eq!(loaded.show.patch.fixtures().len(), 1);
        // 2 fixtures écartées, puis le groupe, le preset, la cue (valeurs et temps propres) et
        // la place sur scène et le park qui les utilisaient sont nettoyés.
        assert_eq!(loaded.warnings.len(), 8, "{:?}", loaded.warnings);
        assert!(loaded.warnings.iter().any(|w| w == "Park : fixture 2 absente du patch, libérée"));
        assert!(loaded.warnings.iter().any(|w| w == "Scène : fixture 1 absente du patch, place retirée"));
        assert!(loaded.warnings.iter().any(|w| w.ends_with("fixture 1 absente du patch, temps retirés")));
    }

    #[test]
    fn drops_group_and_preset_entries_for_missing_fixtures() {
        let library = library();
        let mut file: Value = serde_json::from_str(&to_json(&sample(&library))).unwrap();
        file["groups"][0]["targets"] = serde_json::json!(["2", "99", "10.40"]);
        file["presets"][0]["values"]["99"] = serde_json::json!({ "Red": 1 });
        let loaded = from_json(&file.to_string(), &library).unwrap();
        assert_eq!(loaded.show.groups[&3].targets, ["2".parse().unwrap()]);
        assert_eq!(loaded.show.presets[&(FeatureGroup::Color, 1)].values.len(), 1);
        assert_eq!(loaded.warnings.len(), 3, "{:?}", loaded.warnings);
    }

    #[test]
    fn reads_executors_of_older_shows() {
        let library = library();
        let mut file: Value = serde_json::from_str(&to_json(&sample(&library))).unwrap();
        file["executors"] = serde_json::json!({ "1": 1, "2": { "sequence": 1, "mode": "toggle" }, "3": 99 });
        let loaded = from_json(&file.to_string(), &library).unwrap();
        assert_eq!(loaded.show.executors[&1], Executor::new(1));
        assert_eq!(loaded.show.executors[&2].mode, ExecutorMode::Toggle);
        assert_eq!(loaded.show.executors[&2].options, ExecutorOptions::default(), "options absentes : valeurs par défaut");
        assert!(!loaded.show.executors.contains_key(&3), "séquence 99 inexistante");
    }

    #[test]
    fn refuses_foreign_and_newer_files() {
        let library = library();
        assert!(matches!(from_json("{}", &library), Err(ShowError::NotAShow)));
        let newer = r#"{ "format": "folie-show", "version": 99 }"#;
        assert!(matches!(from_json(newer, &library), Err(ShowError::TooNew(99))));
    }

    #[test]
    fn warns_when_embedded_type_differs_from_library() {
        let library = library();
        let mut file: Value = serde_json::from_str(&to_json(&sample(&library))).unwrap();
        file["fixture_types"]["martin/rush-mh-6-wash"]["ofl"]["comment"] = "modifiée".into();
        let loaded = from_json(&file.to_string(), &library).unwrap();
        assert_eq!(loaded.show.patch.fixtures().len(), 3);
        assert!(loaded.warnings[0].contains("diffère"), "{:?}", loaded.warnings);
    }

    /// Les images de gobos voyagent avec la fiche dans le show ; un show enregistré sans
    /// elles (avant qu'elles existent) reprend celles de la bibliothèque, sans avertissement.
    #[test]
    fn gobo_images_travel_with_the_show() {
        let library = library();
        let mut show = sample(&library);
        let spot = library.get("varytec/hero-spot-230").unwrap().clone();
        assert!(!spot.gobos.is_empty());
        show.patch
            .add(PatchedFixture { id: FixtureId(20), name: "Spot".into(), fixture_type: spot.clone(), mode: 0, universe: 0, address: 200 })
            .unwrap();
        let json = to_json(&show);

        let alone = from_json(&json, &Library::default()).unwrap();
        let fixture = alone.show.patch.fixtures().iter().find(|f| f.id == FixtureId(20)).unwrap();
        assert_eq!(fixture.fixture_type.gobos, spot.gobos, "sans bibliothèque, images du show");

        let mut old: Value = serde_json::from_str(&json).unwrap();
        let ofl = &mut old["fixture_types"]["varytec/hero-spot-230"]["ofl"];
        *ofl = gobo::strip(ofl);
        let loaded = from_json(&old.to_string(), &library).unwrap();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        let fixture = loaded.show.patch.fixtures().iter().find(|f| f.id == FixtureId(20)).unwrap();
        assert_eq!(fixture.fixture_type.gobos, spot.gobos, "ancien show : images de la bibliothèque");
    }
}
