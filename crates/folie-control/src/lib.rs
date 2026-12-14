//! Couche de contrôle de Folie-DMX.
//!
//! La [`Console`] tient le show et la sélection, et traduit les actions de
//! l'utilisateur en commandes pour le moteur. Toutes les interfaces passent par
//! elle (écran, et plus tard OSC et web), si bien qu'une fonction ajoutée ici est
//! disponible partout à la fois.

pub mod color;
pub mod command;
pub mod completion;
pub mod copy_move;
pub mod cue_copy;
pub mod cue_edit;
pub mod cues;
pub mod dmx;
pub mod effects;
pub mod at_source;
pub mod filters;
pub mod gels;
pub mod highlight;
pub mod macros;
pub mod next_cue;
pub mod oops;
pub mod osc_out;
pub mod park;
pub mod pool_update;
pub mod sounds;
pub mod videos;
pub use folie_show::spreading;
pub mod timecode;
pub mod tracking;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use folie_engine::{Command as EngineCommand, EngineHandle};
use folie_fixture::{
    Attribute, Capability, CapabilityKind, FeatureGroup, FixtureId, Orientation, ParamKey, Parameter, Patch, PatchError, Target,
};
use folie_show::{CueNumber, Effect, Group, ParamTiming, Preset, Show};
use thiserror::Error;

use command::{Command, Item, Object, PageMove, Selection, SyntaxError, Time, Value};

#[derive(Debug, Error)]
pub enum CommandError {
    #[error(transparent)]
    Syntax(#[from] SyntaxError),
    #[error("{0}")]
    Invalid(String),
}

fn invalid<T>(message: impl Into<String>) -> Result<T, CommandError> {
    Err(CommandError::Invalid(message.into()))
}

/// Résultat d'une commande réussie.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub message: String,
    /// Le show a changé (groupes, presets…) : il est à enregistrer.
    pub show_changed: bool,
}

impl Outcome {
    fn info(message: impl Into<String>) -> Self {
        Self { message: message.into(), show_changed: false }
    }

    fn changed(message: impl Into<String>) -> Self {
        Self { message: message.into(), show_changed: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectMode {
    Replace,
    Add,
    Toggle,
}

fn plural(n: usize, word: &str) -> String {
    if n > 1 { format!("{n} {word}s") } else { format!("{n} {word}") }
}

/// Paramètres d'une cible équivalents à `reference` : même fonction, sinon même attribut.
pub fn matching(patch: &Patch, target: Target, reference: &Parameter) -> Vec<usize> {
    let parameters = patch.parameters_of(target);
    let by_name: Vec<usize> =
        parameters.iter().filter(|(_, p)| p.base_name == reference.base_name).map(|(i, _)| *i).collect();
    if !by_name.is_empty() {
        return by_name;
    }
    parameters.iter().filter(|(_, p)| p.attribute == reference.attribute).map(|(i, _)| *i).collect()
}

/// Couleur affichable d'une fixture d'après des valeurs nommées (celles d'un
/// preset) : couleur de roue si elle est choisie, sinon le mélange. Les
/// composantes absentes gardent leur valeur par défaut.
fn fixture_color(fixture: &folie_fixture::PatchedFixture, values: &std::collections::BTreeMap<String, u16>) -> Option<[f32; 3]> {
    let parameters = &fixture.mode().parameters;
    let level = |p: &Parameter| values.get(&p.name).copied().unwrap_or(p.default) as f32 / u16::MAX as f32;
    // La roue (réelle ou simulée) passe devant le mélange quand une couleur y est choisie.
    for p in parameters.iter().filter(|p| p.attribute == Attribute::ColorMacro && values.contains_key(&p.name)) {
        let value = values[&p.name];
        if let Some(CapabilityKind::ColorPreset { colors }) = p.capability_at(value).map(|c| &c.kind)
            && let Some([r, g, b]) = colors.first()
        {
            return Some([*r as f32 / 255.0, *g as f32 / 255.0, *b as f32 / 255.0]);
        }
    }
    let (mut light, mut filter, mut any) = ([0.0f32; 3], [1.0f32; 3], false);
    for p in parameters {
        let Attribute::ColorMix(color) = &p.attribute else { continue };
        any = true;
        let v = level(p);
        let add = |light: &mut [f32; 3], rgb: [f32; 3]| (0..3).for_each(|i| light[i] += rgb[i] * v);
        match color.as_str() {
            "Red" => add(&mut light, [1.0, 0.0, 0.0]),
            "Green" => add(&mut light, [0.0, 1.0, 0.0]),
            "Blue" => add(&mut light, [0.0, 0.0, 1.0]),
            "White" => add(&mut light, [0.9, 0.9, 0.9]),
            "Warm White" => add(&mut light, [1.0, 0.82, 0.6]),
            "Cold White" => add(&mut light, [0.82, 0.9, 1.0]),
            "Amber" => add(&mut light, [1.0, 0.6, 0.0]),
            "Lime" => add(&mut light, [0.6, 1.0, 0.0]),
            "UV" => add(&mut light, [0.25, 0.0, 0.5]),
            // Soustractif : chaque filtre retire une primaire.
            "Cyan" => filter[0] *= 1.0 - v,
            "Magenta" => filter[1] *= 1.0 - v,
            "Yellow" => filter[2] *= 1.0 - v,
            _ => {}
        }
    }
    if !any {
        return None;
    }
    // Sans source additive (machine CMY), la lumière est blanche avant les filtres.
    if light == [0.0; 3] && filter != [1.0; 3] {
        light = [1.0; 3];
    }
    let mixed = [light[0] * filter[0], light[1] * filter[1], light[2] * filter[2]];
    let peak = mixed.iter().copied().fold(0.0f32, f32::max);
    Some(if peak > 1.0 { mixed.map(|c| c / peak) } else { mixed })
}

/// Couleur que donne un preset, moyenne de ses fixtures ; `None` s'il ne touche
/// aucune couleur.
pub fn preset_color(preset: &Preset, patch: &Patch) -> Option<[u8; 3]> {
    let colors: Vec<[f32; 3]> = preset
        .values
        .iter()
        .filter_map(|(id, values)| patch.get(*id).and_then(|f| fixture_color(f, values)))
        .collect();
    if colors.is_empty() {
        return None;
    }
    let n = colors.len() as f32;
    let channel = |i: usize| (colors.iter().map(|c| c[i]).sum::<f32>() / n * 255.0).round().clamp(0.0, 255.0) as u8;
    Some([channel(0), channel(1), channel(2)])
}

/// Image du gobo qu'un paramètre montre à cette valeur, si la fiche en a une.
pub fn gobo_image(fixture_type: &folie_fixture::FixtureType, parameter: &Parameter, value: u16) -> Option<folie_fixture::gobo::Image> {
    let resource = parameter.capability_at(value)?.resource.as_ref()?;
    fixture_type.gobos.get(resource).cloned()
}

/// Gobo que choisit un preset : celui de la première fixture (par numéro) dont une roue de
/// gobos est réglée sur un emplacement qui a une image.
pub fn preset_gobo(preset: &Preset, patch: &Patch) -> Option<folie_fixture::gobo::Image> {
    preset.values.iter().find_map(|(id, values)| {
        let fixture = patch.get(*id)?;
        fixture.mode().parameters.iter().filter(|p| p.attribute == Attribute::Gobo).find_map(|p| {
            gobo_image(&fixture.fixture_type, p, *values.get(&p.name)?)
        })
    })
}

/// Le paramètre visé par `Attribute "Pan"` (nom, nom de base ou attribut) ; sans nom, le dimmer.
fn is_named(p: &Parameter, name: Option<&str>) -> bool {
    match name {
        None => p.attribute == Attribute::Dimmer,
        Some(name) => [p.base_name.as_str(), p.name.as_str(), &p.attribute.label()].iter().any(|n| n.eq_ignore_ascii_case(name)),
    }
}

/// Contenu d'un programmer : valeurs, liens aux presets, relâchés et effets.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct ProgrammerState {
    values: HashMap<ParamKey, u16>,
    origins: HashMap<ParamKey, (FeatureGroup, u32)>,
    released: HashSet<ParamKey>,
    effects: Vec<Effect>,
    loaded_cue: Option<(u32, CueNumber)>,
    times: HashMap<ParamKey, ParamTiming>,
}

impl ProgrammerState {
    /// Retire ce qui n'est plus patché.
    fn retain_patched(&mut self, patch: &Patch) {
        let exists = |key: &ParamKey| patch.get(key.fixture).is_some_and(|f| key.parameter < f.mode().parameters.len());
        self.values.retain(|key, _| exists(key));
        self.origins.retain(|key, _| exists(key));
        self.released.retain(exists);
        self.times.retain(|key, _| exists(key));
        for effect in &mut self.effects {
            effect.targets.retain(|t| patch.contains(*t));
        }
        self.effects.retain(|e| !e.targets.is_empty());
    }
}

/// Prog Time : les changements du programmer partent en fondu, au temps propre de chaque
/// paramètre (`Fade`, `Delay`), sinon à celui-ci.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgTime {
    pub on: bool,
    pub fade: f32,
    pub delay: f32,
}

impl Default for ProgTime {
    fn default() -> Self {
        Self { on: false, fade: 2.0, delay: 0.0 }
    }
}

pub struct Console {
    pub show: Show,
    /// Sélection dans l'ordre où elle a été faite.
    selection: Vec<Target>,
    /// Après une valeur ou un preset, la sélection suivante remplace au lieu
    /// d'ajouter, comme sur grandMA.
    selection_used: bool,
    engine: EngineHandle,
    /// Executor visé par Go, Back, Store Cue… quand aucun n'est précisé.
    selected_executor: u32,
    /// Page d'executors affichée : les numéros sans page la visent.
    page: u32,
    /// Programmer : la console en tient la référence et le moteur en reçoit une
    /// copie. Ainsi `At 100` suivi aussitôt de `Store Cue` enregistre bien 100,
    /// même si le moteur n'a pas encore traité la première commande.
    programmer: HashMap<ParamKey, u16>,
    /// Valeurs du programmer venues d'un preset : enregistrées dans une cue,
    /// elles restent des références au preset.
    origins: HashMap<ParamKey, (FeatureGroup, u32)>,
    /// Paramètres marqués « relâchés » (Release) : enregistrés dans une cue, la
    /// séquence cesse de les tenir à partir de cette cue.
    released: HashSet<ParamKey>,
    /// Effets qui tournent dans le programmer.
    effects: Vec<Effect>,
    /// Dernière cue chargée (`At Cue 5`) : executor et numéro. `Update` la vise par défaut.
    loaded_cue: Option<(u32, CueNumber)>,
    /// Temps propres des paramètres (`Fade`, `Delay`) : joués en Prog Time, enregistrés
    /// dans la cue au Store.
    param_times: HashMap<ParamKey, ParamTiming>,
    prog_time: ProgTime,
    /// Fan et Wings : répartition des éventails de valeurs et de temps.
    spreading: spreading::Spreading,
    /// Blind : le programmer en cours est le programmer blind, qui ne sort pas ;
    /// le moteur garde le programmer live, et `stash` le tient pour la console.
    blind: bool,
    /// Le programmer qui n'est pas en cours : le blind hors du blind, le live pendant.
    stash: ProgrammerState,
    taps: effects::TapTempo,
    /// Taps de chaque master de vitesse.
    master_taps: [effects::TapTempo; folie_show::SPEED_MASTERS],
    /// Macros en cours de lecture.
    macro_runs: Vec<macros::MacroRun>,
    /// Pendant la lecture des macros : une macro lancée par une ligne attend l'image suivante.
    macro_ticking: bool,
    /// « Cue only » coché : Store Cue et Update protègent toujours les cues qui suivent.
    pub cue_only: bool,
    /// Ligne `Dmx` en attente d'une seconde validation (beaucoup de canaux d'un coup).
    dmx_pending: Option<String>,
    /// Lignes jouées par une cue ou un marqueur de son : pas de seconde validation.
    unattended: bool,
    /// Cue en cours de chaque executor à l'image précédente : une cue qui part joue sa commande.
    cues_seen: HashMap<u32, Option<usize>>,
    /// Dernier temps reçu de chaque source (timecode MIDI, lecture d'un son), en secondes.
    times: HashMap<timecode::TimeSource, f64>,
    /// Sons à lancer ou arrêter, que l'interface passe à la carte son.
    sound_requests: Vec<sounds::SoundRequest>,
    video_requests: Vec<videos::VideoRequest>,
    /// Socket d'envoi OSC, ouverte au premier message.
    osc_socket: Option<std::net::UdpSocket>,
    /// Pile d'Oops.
    history: oops::History,
    /// Highlight allumé, et ce que le moteur en a reçu.
    highlight: bool,
    highlight_sent: HashMap<ParamKey, u16>,
    /// Parcours de la sélection par Next et Previous.
    stepping: Option<highlight::Stepping>,
}

impl Console {
    pub fn new(engine: EngineHandle) -> Self {
        Self {
            show: Show::default(),
            selection: Vec::new(),
            selection_used: false,
            engine,
            selected_executor: 1,
            page: 1,
            programmer: HashMap::new(),
            origins: HashMap::new(),
            released: HashSet::new(),
            effects: Vec::new(),
            loaded_cue: None,
            param_times: HashMap::new(),
            prog_time: ProgTime::default(),
            spreading: spreading::Spreading::default(),
            blind: false,
            stash: ProgrammerState::default(),
            taps: effects::TapTempo::default(),
            master_taps: Default::default(),
            macro_runs: Vec::new(),
            macro_ticking: false,
            cue_only: false,
            dmx_pending: None,
            unattended: false,
            cues_seen: HashMap::new(),
            times: HashMap::new(),
            sound_requests: Vec::new(),
            video_requests: Vec::new(),
            osc_socket: None,
            history: oops::History::default(),
            highlight: false,
            highlight_sent: HashMap::new(),
            stepping: None,
        }
    }

    pub fn engine(&self) -> &EngineHandle {
        &self.engine
    }

    pub fn selection(&self) -> &[Target] {
        &self.selection
    }

    /// Valeurs saisies, en attente d'être enregistrées.
    pub fn programmer(&self) -> &HashMap<ParamKey, u16> {
        &self.programmer
    }

    /// Paramètres marqués « relâchés » dans le programmer.
    pub fn released(&self) -> &HashSet<ParamKey> {
        &self.released
    }

    /// Temps propres des paramètres du programmer.
    pub fn programmer_times(&self) -> &HashMap<ParamKey, ParamTiming> {
        &self.param_times
    }

    pub fn prog_time(&self) -> ProgTime {
        self.prog_time
    }

    /// Allume ou éteint Prog Time, et règle son temps.
    pub fn set_prog_time(&mut self, prog_time: ProgTime) -> Outcome {
        let clean = |s: f32| if s.is_finite() { s.clamp(0.0, 3600.0) } else { 0.0 };
        self.prog_time = ProgTime { on: prog_time.on, fade: clean(prog_time.fade), delay: clean(prog_time.delay) };
        let ProgTime { on, fade, delay } = self.prog_time;
        if on {
            let delay = if delay > 0.0 { format!(", délai {delay} s") } else { String::new() };
            Outcome::info(format!("Prog Time allumé : le programmer change en {fade} s{delay}, ou au temps propre de chaque paramètre"))
        } else {
            Outcome::info("Prog Time éteint : le programmer change tout de suite")
        }
    }

    /// Paramètres d'une cible dans une famille (toutes avec `None`). Pour le dimmer, l'intensité
    /// seule : un shutter en fondu passerait par ses plages de strobe.
    fn family_parameters(&self, target: Target, family: Option<FeatureGroup>) -> Vec<usize> {
        self.show
            .patch
            .parameters_of(target)
            .into_iter()
            .filter(|(_, p)| match family {
                None => true,
                Some(FeatureGroup::Dimmer) => p.attribute == Attribute::Dimmer,
                Some(f) => p.attribute.group() == f,
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Temps propres d'une cible dans une famille : ceux de son premier paramètre qui en a.
    pub fn times_of(&self, target: Target, family: Option<FeatureGroup>) -> ParamTiming {
        self.family_parameters(target, family)
            .into_iter()
            .filter_map(|parameter| self.param_times.get(&ParamKey { fixture: target.fixture, parameter }))
            .find(|t| !t.is_empty())
            .copied()
            .unwrap_or_default()
    }

    /// Donne leurs temps aux paramètres d'une cible dans une famille ; `None` laisse
    /// celui qui y est.
    pub fn set_times_of(&mut self, target: Target, family: Option<FeatureGroup>, fade: Option<f32>, delay: Option<f32>) {
        let clean = |s: f32| if s.is_finite() { s.clamp(0.0, 3600.0) } else { 0.0 };
        for parameter in self.family_parameters(target, family) {
            let timing = self.param_times.entry(ParamKey { fixture: target.fixture, parameter }).or_default();
            if let Some(fade) = fade {
                timing.fade = Some(clean(fade));
            }
            if let Some(delay) = delay {
                timing.delay = Some(clean(delay));
            }
        }
    }

    /// Retire les temps propres de la sélection dans une famille.
    pub fn clear_times(&mut self, family: Option<FeatureGroup>) -> Outcome {
        for target in self.selection.clone() {
            for parameter in self.family_parameters(target, family) {
                self.param_times.remove(&ParamKey { fixture: target.fixture, parameter });
            }
        }
        Outcome::changed("Temps retirés du programmer : la cue prendra son propre fondu")
    }

    /// Essai : les valeurs du programmer de la sélection (dans une famille) repartent de
    /// ce qui est dessous, à leurs temps propres, sinon à ceux de Prog Time.
    pub fn replay_times(&self, family: Option<FeatureGroup>) -> Result<Outcome, CommandError> {
        if self.blind {
            return invalid("en blind, le programmer ne sort pas : rien à essayer");
        }
        let mut replays = Vec::new();
        for target in &self.selection {
            for parameter in self.family_parameters(*target, family) {
                let key = ParamKey { fixture: target.fixture, parameter };
                let Some(&value) = self.programmer.get(&key) else { continue };
                let own = self.param_times.get(&key).copied().unwrap_or_default();
                let (fade, delay) = (own.fade.unwrap_or(self.prog_time.fade), own.delay.unwrap_or(self.prog_time.delay));
                replays.push((key, value, fade, delay));
            }
        }
        if replays.is_empty() {
            return invalid("aucune valeur du programmer à rejouer pour cette sélection");
        }
        let count = replays.len();
        self.engine.send(EngineCommand::ReplayAttributes(replays));
        Ok(Outcome::info(format!("Essai des temps : {} rejouée{}", plural(count, "valeur"), if count > 1 { "s" } else { "" })))
    }

    pub fn spreading(&self) -> spreading::Spreading {
        self.spreading
    }

    /// Règle la forme et les ailes des éventails ; le Hasard refait un tirage.
    pub fn set_spreading(&mut self, shape: spreading::Shape, wings: u8) -> Outcome {
        self.spreading.shape = shape;
        self.spreading.wings = wings.clamp(1, spreading::MAX_WINGS);
        if shape == spreading::Shape::Random {
            self.spreading.reroll();
        }
        Outcome::info(format!("Éventails : {}", self.spreading.describe()))
    }

    /// Place de la cible `index` sur `count` dans un éventail, selon Fan et Wings.
    pub fn spread_part(&self, index: usize, count: usize) -> f32 {
        self.spreading.part(index, count)
    }

    /// Temps joué en direct pour un paramètre : rien hors Prog Time.
    fn live_time(&self, key: ParamKey) -> Option<(f32, f32)> {
        if !self.prog_time.on {
            return None;
        }
        let own = self.param_times.get(&key).copied().unwrap_or_default();
        let (fade, delay) = (own.fade.unwrap_or(self.prog_time.fade), own.delay.unwrap_or(self.prog_time.delay));
        (fade + delay > 0.0).then_some((fade, delay))
    }

    /// Envoie une valeur du programmer au moteur, en fondu en Prog Time.
    fn send_attribute(&self, key: ParamKey, value: u16) {
        self.send_programmer(match self.live_time(key) {
            Some((fade, delay)) => EngineCommand::FadeAttribute { key, value: Some(value), fade, delay },
            None => EngineCommand::SetAttribute { key, value },
        });
    }

    /// Rend un paramètre à ce qui est sous le programmer, en fondu en Prog Time.
    fn send_release(&self, key: ParamKey) {
        self.send_programmer(match self.live_time(key) {
            Some((fade, delay)) => EngineCommand::FadeAttribute { key, value: None, fade, delay },
            None => EngineCommand::ReleaseAttribute(key),
        });
    }

    /// Presets appliqués dans le programmer (au moins une valeur en vient encore).
    pub fn programmer_presets(&self) -> std::collections::BTreeSet<(FeatureGroup, u32)> {
        self.origins.values().copied().collect()
    }

    pub fn select(&mut self, targets: impl IntoIterator<Item = Target>, mode: SelectMode) {
        if mode == SelectMode::Replace {
            self.selection.clear();
        }
        for target in targets.into_iter().filter(|t| self.show.patch.contains(*t)) {
            match self.selection.iter().position(|t| *t == target) {
                Some(i) if mode == SelectMode::Toggle => {
                    self.selection.remove(i);
                }
                Some(_) => {}
                None => self.selection.push(target),
            }
        }
        self.selection_used = false;
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
    }

    /// Remplace le show : sélection et programmer repartent de zéro.
    pub fn load_show(&mut self, show: Show) {
        self.show = show;
        self.selection.clear();
        self.blind = false;
        self.stash = ProgrammerState::default();
        self.clear_programmer_now();
        self.engine.send(EngineCommand::SetTempo(self.show.tempo));
        self.patch_changed();
        self.forget_oops();
    }

    /// À appeler après toute modification du patch : retire des groupes, des
    /// presets et de la sélection ce qui n'est plus patché, puis prévient le moteur.
    pub fn patch_changed(&mut self) {
        let patch = &self.show.patch;
        self.selection.retain(|t| patch.contains(*t));
        for group in self.show.groups.values_mut() {
            group.targets.retain(|t| patch.contains(*t));
        }
        for preset in self.show.presets.values_mut() {
            preset.values.retain(|id, _| patch.get(*id).is_some());
        }
        for sequence in self.show.sequences.values_mut() {
            for cue in sequence.cues.values_mut() {
                cue.values.retain(|id, _| patch.get(*id).is_some());
                for effect in cue.effects.iter_mut().flatten() {
                    effect.targets.retain(|t| patch.contains(*t));
                }
            }
        }
        let mut current = self.take_programmer();
        current.retain_patched(&self.show.patch);
        self.put_programmer(current);
        self.stash.retain_patched(&self.show.patch);
        self.effects_changed();
        self.engine.send(EngineCommand::SetPatch(Arc::new(self.show.patch.clone())));
        self.send_parked();
        self.send_speed_masters();
        self.sync_playback();
    }

    /// Réadresse des fixtures à la suite à partir de `first` (univers en base 0),
    /// dans l'ordre donné. Leurs numéros ne changent pas : programmer, cues,
    /// presets et groupes les suivent. Tout ou rien en cas de conflit.
    pub fn readdress(&mut self, ids: &[FixtureId], universe: usize, first: u16) -> Result<(), PatchError> {
        let mut moves = Vec::new();
        let mut address = first as u32;
        for &id in ids {
            let fixture = self.show.patch.get(id).ok_or(PatchError::NotPatched(id))?;
            moves.push((id, universe, address.min(u16::MAX as u32) as u16));
            address += fixture.mode().footprint as u32;
        }
        self.show.patch.readdress_many(&moves)?;
        self.patch_changed();
        Ok(())
    }

    /// Montage des asservis (pan et tilt inversés ou échangés), pour plusieurs fixtures.
    pub fn set_orientation(&mut self, ids: &[FixtureId], orientation: Orientation) -> Result<(), PatchError> {
        for &id in ids {
            self.show.patch.get(id).ok_or(PatchError::NotPatched(id))?;
        }
        for &id in ids {
            self.show.patch.set_orientation(id, orientation)?;
        }
        self.patch_changed();
        Ok(())
    }

    /// Vide le programmer ; en Prog Time, ce qu'il tenait revient en fondu.
    fn clear_programmer(&mut self) {
        let times: HashMap<ParamKey, (f32, f32)> =
            self.programmer.keys().filter_map(|key| Some((*key, self.live_time(*key)?))).collect();
        self.forget_programmer();
        self.send_programmer(if times.is_empty() {
            EngineCommand::ClearProgrammer
        } else {
            EngineCommand::ClearProgrammerTimed(times)
        });
    }

    /// Vide le programmer tout de suite, sans Prog Time.
    fn clear_programmer_now(&mut self) {
        self.forget_programmer();
        self.send_programmer(EngineCommand::ClearProgrammer);
    }

    fn forget_programmer(&mut self) {
        self.programmer.clear();
        self.origins.clear();
        self.released.clear();
        self.effects.clear();
        self.param_times.clear();
        self.loaded_cue = None;
        self.effects_changed();
    }

    /// Envoie au moteur une commande du programmer, sauf en blind : le programmer
    /// blind ne sort pas, le moteur garde le programmer live.
    fn send_programmer(&self, command: EngineCommand) {
        if !self.blind {
            self.engine.send(command);
        }
    }

    fn take_programmer(&mut self) -> ProgrammerState {
        ProgrammerState {
            values: std::mem::take(&mut self.programmer),
            origins: std::mem::take(&mut self.origins),
            released: std::mem::take(&mut self.released),
            effects: std::mem::take(&mut self.effects),
            loaded_cue: self.loaded_cue.take(),
            times: std::mem::take(&mut self.param_times),
        }
    }

    /// Copie du programmer en cours.
    fn programmer_state(&self) -> ProgrammerState {
        ProgrammerState {
            values: self.programmer.clone(),
            origins: self.origins.clone(),
            released: self.released.clone(),
            effects: self.effects.clone(),
            loaded_cue: self.loaded_cue,
            times: self.param_times.clone(),
        }
    }

    fn put_programmer(&mut self, state: ProgrammerState) {
        self.programmer = state.values;
        self.origins = state.origins;
        self.released = state.released;
        self.effects = state.effects;
        self.loaded_cue = state.loaded_cue;
        self.param_times = state.times;
    }

    /// En blind, le programmer en cours est le programmer blind.
    pub fn blind(&self) -> bool {
        self.blind
    }

    /// Entre en blind ou en sort. Le programmer blind est gardé pour la fois suivante,
    /// et le live retrouve sa place, tel qu'il est resté sur scène.
    pub fn set_blind(&mut self, on: bool) -> Outcome {
        if on != self.blind {
            let current = self.take_programmer();
            let other = std::mem::replace(&mut self.stash, current);
            self.put_programmer(other);
            self.blind = on;
            if !on {
                // Les effets live ont pu perdre des cibles (patch changé en blind) : on les redonne.
                self.effects_changed();
            }
        }
        let count = self.programmer.len() + self.effects.len();
        let kept = if count > 0 { format!(" ({} repris)", plural(count, "élément")) } else { String::new() };
        if on {
            Outcome::info(format!("Blind : le programmer ne sort plus, la scène ne bouge pas{kept}"))
        } else {
            Outcome::info(format!("Blind coupé : retour au programmer live{kept}"))
        }
    }

    fn send_value(&mut self, target: Target, parameter: usize, value: u16) {
        let key = ParamKey { fixture: target.fixture, parameter };
        self.origins.remove(&key);
        self.released.remove(&key);
        self.programmer.insert(key, value);
        self.send_attribute(key, value);
        self.turn_off_companions(target, parameter, value);
    }

    /// Un paramètre quitte sa position neutre : les canaux que l'appareil exige alors à 0
    /// (`Parameter::turns_off`) y sont mis, dans le programmer comme le reste.
    fn turn_off_companions(&mut self, target: Target, parameter: usize, value: u16) {
        let companions: Vec<usize> = {
            let parameters = self.show.patch.parameters_of(target);
            let Some((_, p)) = parameters.iter().find(|(i, _)| *i == parameter) else { return };
            let neutral = p.capability_at(value).is_none_or(|c| c.kind == CapabilityKind::NoFunction);
            if p.turns_off.is_empty() || neutral {
                return;
            }
            parameters.iter().filter(|(_, q)| p.turns_off.contains(&q.base_name)).map(|(i, _)| *i).collect()
        };
        for companion in companions {
            self.send_value(target, companion, 0);
        }
    }

    /// Donne à toute la sélection la valeur d'un paramètre de référence.
    pub fn set_like(&mut self, reference: &Parameter, value: u16) {
        for target in self.selection.clone() {
            for parameter in matching(&self.show.patch, target, reference) {
                self.send_value(target, parameter, value);
            }
        }
        self.selection_used = true;
    }

    /// Relâche un paramètre (et ses équivalents) sur toute la sélection : il revient
    /// à ce qui est dessous, executor ou valeur par défaut.
    pub fn release_like(&mut self, reference: &Parameter) {
        for target in self.selection.clone() {
            for parameter in matching(&self.show.patch, target, reference) {
                let key = ParamKey { fixture: target.fixture, parameter };
                self.origins.remove(&key);
                self.released.remove(&key);
                self.programmer.remove(&key);
                self.send_release(key);
            }
        }
    }

    /// Dimmer à 100 % et shutter ouvert sur la sélection.
    pub fn full(&mut self) {
        for target in self.selection.clone() {
            let parameters: Vec<(usize, Parameter)> =
                self.show.patch.parameters_of(target).into_iter().map(|(i, p)| (i, p.clone())).collect();
            for (index, p) in parameters {
                let value = match p.attribute {
                    Attribute::Dimmer => Some(u16::MAX),
                    Attribute::Shutter => p
                        .capabilities
                        .iter()
                        .find(|c| matches!(&c.kind, CapabilityKind::Shutter { effect, .. } if effect == "Open"))
                        .map(Capability::select_value),
                    _ => None,
                };
                if let Some(value) = value {
                    self.send_value(target, index, value);
                }
            }
        }
        self.selection_used = true;
    }

    /// Rend la sélection à ses valeurs par défaut.
    pub fn release_selection(&mut self) {
        for &target in &self.selection {
            for (parameter, _) in self.show.patch.parameters_of(target) {
                let key = ParamKey { fixture: target.fixture, parameter };
                self.origins.remove(&key);
                self.released.remove(&key);
                self.programmer.remove(&key);
                self.send_release(key);
            }
        }
    }

    /// `Release` : marque tous les paramètres de la sélection comme relâchés. Store
    /// les enregistre ainsi dans la cue : la séquence cesse de les tenir.
    pub fn release_in_programmer(&mut self) -> Result<Outcome, CommandError> {
        if self.selection.is_empty() {
            return invalid("aucune sélection à relâcher");
        }
        let mut count = 0;
        for &target in &self.selection {
            for (parameter, _) in self.show.patch.parameters_of(target) {
                let key = ParamKey { fixture: target.fixture, parameter };
                self.origins.remove(&key);
                self.programmer.remove(&key);
                self.send_release(key);
                count += usize::from(self.released.insert(key));
            }
        }
        self.selection_used = true;
        let s = if count > 1 { "s" } else { "" };
        Ok(Outcome::info(format!("{} relâché{s} : Store les enregistre dans la cue", plural(count, "paramètre"))))
    }

    /// Exécute une ligne de commande. Ce qu'elle change dans le show ou le programmer
    /// devient annulable par Oops ; une modification faite avant, à la souris, aussi.
    pub fn execute(&mut self, line: &str) -> Result<Outcome, CommandError> {
        let command = command::parse(line)?;
        if command == Command::Oops {
            return self.oops();
        }
        // Beaucoup de canaux DMX allumés d'un coup : la même ligne, une seconde fois.
        let line_text = line.trim().to_string();
        let pending = self.dmx_pending.take();
        if let Command::Dmx { channels: Some(channels), action } = &command
            && Self::dmx_needs_confirmation(channels, *action)
            && !self.macro_ticking
            && !self.unattended
            && pending.as_ref() != Some(&line_text)
        {
            self.dmx_pending = Some(line_text);
            return invalid(format!(
                "{} canaux d'un coup : validez la même commande une seconde fois pour les forcer",
                channels.len()
            ));
        }
        self.checkpoint(None);
        let result = self.run(command);
        self.checkpoint(Some(line.trim()));
        self.sync_highlight();
        result
    }

    /// Ligne jouée sans personne au clavier (commande d'une cue, marqueur de son) :
    /// pas de seconde validation.
    pub(crate) fn execute_unattended(&mut self, line: &str) -> Result<Outcome, CommandError> {
        self.unattended = true;
        let result = self.execute(line);
        self.unattended = false;
        result
    }

    fn run(&mut self, command: Command) -> Result<Outcome, CommandError> {
        match command {
            Command::Select { selection, attribute, value, fade, delay } => {
                let mut message = String::new();
                if let Some(selection) = selection {
                    self.execute_selection(&selection)?;
                    message = format!("{} sélectionnée(s)", plural(self.selection.len(), "cible"));
                }
                // Les temps d'abord : la valeur tapée sur la même ligne part avec eux.
                let times = if fade.is_some() || delay.is_some() {
                    let only = value.is_some().then_some(attribute.as_deref());
                    Some(self.set_times(only, fade, delay)?)
                } else {
                    None
                };
                match (attribute, value) {
                    (None, Some(Value::Percent(percent))) => message = self.set_dimmer(percent)?,
                    (attribute, Some(value)) => message = self.set_attribute(attribute.as_deref(), value)?,
                    (_, None) => {}
                }
                if let Some(times) = times {
                    message = if value.is_some() { format!("{message} ; {times}") } else { times };
                }
                Ok(Outcome::info(message))
            }
            Command::Fan(number) => {
                let shape = spreading::Shape::from_number(number).unwrap_or_default();
                Ok(self.set_spreading(shape, self.spreading.wings))
            }
            Command::Wings(wings) => Ok(self.set_spreading(self.spreading.shape, wings)),
            Command::Step(step) => self.step_command(step),
            Command::Dmx { channels, action } => self.dmx(channels, action),
            Command::StoreFan { family, number, name } => self.store_fan_preset(family, number, name),
            Command::ProgTime { on, fade, delay } => {
                let current = self.prog_time;
                Ok(self.set_prog_time(ProgTime {
                    on: on.unwrap_or(!current.on),
                    fade: fade.unwrap_or(current.fade),
                    delay: delay.unwrap_or(current.delay),
                }))
            }
            Command::ApplyPreset(family, number) => self.apply_preset(family, number),
            Command::Store { object: Object::Group(number), name, .. } => self.store_group(number, name),
            Command::Store { object: Object::Preset(family, number), name, .. } => {
                self.store_preset(family, number, name)
            }
            Command::Store { object: Object::Cue(number), name, fade, cue_only } => {
                self.store_cue_with(number, fade, name, cue_only || self.cue_only)
            }
            Command::Merge { object, only_existing } => self.merge(object, only_existing),
            Command::Filter { selection, filters } => self.filter_selection(selection, &filters),
            Command::AtPreset { selection, family, number, fade, delay } => self.at_preset(selection, family, number, fade, delay),
            Command::AtFixture { selection, attribute, source, fade, delay } => {
                self.at_fixture(selection, attribute.as_deref(), source, fade, delay)
            }
            Command::Store { object: Object::Macro(number), name, .. } => Ok(self.store_macro(number, name)),
            Command::Label { object: Object::Macro(number), name } => self.label_macro(number, name),
            Command::Delete(Object::Macro(number)) => self.delete_macro(number),
            Command::Macro(number) => self.run_macro(number),
            Command::Wait(_) => invalid("Wait ne s'utilise que dans une macro"),
            Command::Osc { destination, address, args } => self.send_osc(&destination, &address, &args),
            Command::Sound { number, stop } => self.sound_command(number, stop),
            Command::Video { number, stop } => self.video_command(number, stop),
            Command::Label { object: Object::Cue(Some(number)), name } => self.label_cue(number, name),
            Command::Delete(Object::Cue(Some(number))) => self.delete_cue(number),
            Command::Label { object, name } => self.label(object, name),
            Command::Delete(object) => self.delete(object),
            Command::Release(selection) => {
                if let Some(selection) = selection {
                    self.execute_selection(&selection)?;
                }
                self.release_in_programmer()
            }
            Command::Assert(executor) => self.assert(executor.map(|x| self.resolve_executor(x))),
            Command::Pause(executor) => self.pause(executor.map(|x| self.resolve_executor(x))),
            Command::Park(selection) => {
                if let Some(selection) = selection {
                    self.execute_selection(&selection)?;
                }
                self.park()
            }
            Command::Unpark(selection) => {
                if let Some(selection) = selection {
                    self.execute_selection(&selection)?;
                }
                self.unpark(false)
            }
            Command::UnparkAll => self.unpark(true),
            Command::SpeedMaster(master, bpm) => self.set_speed_master(master, bpm),
            Command::Go(executor) => self.go(executor.map(|x| self.resolve_executor(x))),
            Command::Back(executor) => self.back(executor.map(|x| self.resolve_executor(x))),
            Command::Off(executor) => self.off(executor.map(|x| self.resolve_executor(x))),
            Command::Goto(number) => self.goto(number),
            Command::Trigger(number, trigger) => self.set_cue_trigger(number, trigger),
            Command::Oops => self.oops(),
            Command::CopyCue { from, to, tracking } => self.copy_cue(from, to, !tracking),
            Command::MoveCue { from, to, tracking } => self.move_cue(from, to, !tracking),
            Command::Copy { from, to } => self.copy_slot(from, to),
            Command::Move { from, to } => self.move_slot(from, to),
            Command::Highlight(on) => Ok(self.set_highlight(on.unwrap_or(!self.highlight))),
            Command::Next => Ok(self.step_selection(true)),
            Command::Previous => Ok(self.step_selection(false)),
            Command::All => Ok(self.select_all_stepped()),
            Command::GrandMaster(value) => Ok(self.set_grand_master(match value {
                Value::Percent(p) => p / 100.0,
                Value::Relative(delta) => self.engine.snapshot().grand_master + delta / 100.0,
                Value::Fan { .. } => return invalid("le Grand Master prend une seule valeur"),
            })),
            Command::SelectExecutor(executor) => Ok(self.select_executor(self.resolve_executor(executor))),
            Command::SetFader(executor, percent) => self.set_fader(self.resolve_executor(executor), percent),
            Command::SetExecutorFader(executor, fader, percent) => {
                self.set_executor_fader(self.resolve_executor(executor), fader, percent)
            }
            Command::ApplyEffect(number) => self.apply_effect(number),
            Command::StoreExecutor(executor) => self.store_in_executor(self.resolve_executor(executor)),
            Command::Page(PageMove::To(page)) => Ok(self.set_page(page)),
            Command::Page(PageMove::Next) => Ok(self.set_page(self.page + 1)),
            Command::Page(PageMove::Previous) => Ok(self.set_page(self.page.saturating_sub(1))),
            Command::Fix(executor) => self.toggle_fixed(self.resolve_executor(executor)),
            Command::Block(number) => self.block_cue(number),
            Command::Unblock(number) => self.unblock_cue(number),
            Command::OffAll => Ok(self.off_all()),
            Command::LoadCue { selection, executor, cue, tracking } => {
                if let Some(selection) = &selection {
                    self.execute_selection(selection)?;
                }
                let executor = executor.map(|x| self.resolve_executor(x));
                let only = (!self.selection.is_empty()).then(|| self.selection.clone());
                self.load_cue(executor, cue, tracking, only.as_deref())
            }
            Command::Update { executor, cue, cue_only } => {
                self.update_cue_with(executor.map(|x| self.resolve_executor(x)), cue, cue_only || self.cue_only)
            }
            Command::SetTempo(bpm) => Ok(self.set_tempo(bpm)),
            Command::Clear => {
                if self.selection.is_empty() {
                    self.clear_programmer();
                    Ok(Outcome::info("Programmer vidé"))
                } else {
                    self.selection.clear();
                    Ok(Outcome::info("Sélection vidée (Clear à nouveau pour vider le programmer)"))
                }
            }
            Command::Blind(on) => Ok(self.set_blind(on.unwrap_or(!self.blind))),
            Command::ClearAll => {
                self.selection.clear();
                self.clear_programmer();
                Ok(Outcome::info("Sélection et programmer vidés"))
            }
        }
    }

    /// Grand Master, de 0 à 1 : toutes les intensités de la sortie, programmer compris.
    /// Il n'appartient pas au show : l'interface le garde dans les réglages de la machine.
    pub fn set_grand_master(&self, level: f32) -> Outcome {
        let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { 1.0 };
        self.engine.send(EngineCommand::SetGrandMaster(level));
        Outcome::info(format!("Grand Master à {:.0} %", level * 100.0))
    }

    /// Sélection tapée en ligne de commande : elle complète la précédente, sauf après une valeur.
    fn execute_selection(&mut self, selection: &Selection) -> Result<(), CommandError> {
        let targets = self.resolve(selection)?;
        if self.selection_used {
            self.selection.clear();
        }
        for (add, targets) in targets {
            if add {
                self.select(targets, SelectMode::Add);
            } else {
                self.selection.retain(|t| !targets.contains(t));
            }
        }
        self.selection_used = false;
        Ok(())
    }

    /// Cibles désignées par chaque élément d'une sélection, dans l'ordre.
    fn resolve(&self, selection: &Selection) -> Result<Vec<(bool, Vec<Target>)>, CommandError> {
        let patch = &self.show.patch;
        let check = |t: Target| {
            if patch.contains(t) { Ok(t) } else { invalid(format!("Fixture {t} n'est pas patchée")) }
        };
        let mut resolved = Vec::new();
        for (add, item) in &selection.items {
            let targets = match *item {
                Item::Target(t) => vec![check(t)?],
                Item::Range(a, b) => match (a.head, b.head) {
                    (None, None) => {
                        let (low, high) = (a.fixture.min(b.fixture), a.fixture.max(b.fixture));
                        let mut ids: Vec<Target> = patch
                            .fixtures()
                            .iter()
                            .filter(|f| (low..=high).contains(&f.id))
                            .map(|f| Target::whole(f.id))
                            .collect();
                        // « Thru » à l'envers garde l'ordre demandé, comme sur MA.
                        if a.fixture > b.fixture {
                            ids.reverse();
                        }
                        if ids.is_empty() {
                            return invalid(format!("aucune fixture patchée de {a} à {b}"));
                        }
                        ids
                    }
                    (Some(h1), Some(h2)) if a.fixture == b.fixture => {
                        check(a)?;
                        check(b)?;
                        let heads: Vec<usize> =
                            if h1 <= h2 { (h1..=h2).collect() } else { (h2..=h1).rev().collect() };
                        heads.into_iter().map(|head| Target { fixture: a.fixture, head: Some(head) }).collect()
                    }
                    _ => return invalid("Thru entre sous-fixtures : rester dans la même fixture (ex. 5.1 Thru 5.4)"),
                },
                Item::Group(number) => match self.show.groups.get(&number) {
                    Some(group) => group.targets.iter().copied().filter(|t| patch.contains(*t)).collect(),
                    None => return invalid(format!("le groupe {number} n'existe pas")),
                },
            };
            resolved.push((*add, targets));
        }
        Ok(resolved)
    }

    /// Valeur d'un paramètre telle qu'elle sort en ce moment.
    /// Valeur qui sort pour un paramètre, telle que la console la pense (avant le montage
    /// des lyres) : Grand Master, effets et park compris.
    fn live_value(&self, key: ParamKey) -> Option<u16> {
        let parameter = self.show.patch.get(key.fixture)?.mode().parameters.get(key.parameter)?;
        Some(self.engine.snapshot().values.get(&key).copied().unwrap_or(parameter.default))
    }

    /// `Fade` et `Delay` : temps propres, étalés dans l'ordre de sélection. `only` : les
    /// paramètres de la valeur tapée sur la ligne (`None` dedans : le dimmer) ; sans, tous
    /// ceux de la sélection.
    fn set_times(&mut self, only: Option<Option<&str>>, fade: Option<Time>, delay: Option<Time>) -> Result<String, CommandError> {
        self.set_times_where(|p| only.is_none_or(|name| is_named(p, name)), fade, delay)
    }

    /// `Fade` et `Delay` sur les paramètres de la sélection qui passent `keep`.
    fn set_times_where(&mut self, keep: impl Fn(&Parameter) -> bool, fade: Option<Time>, delay: Option<Time>) -> Result<String, CommandError> {
        if self.selection.is_empty() {
            return invalid("aucune sélection pour ces temps");
        }
        let count = self.selection.len();
        let mut touched = 0;
        for (index, target) in self.selection.clone().into_iter().enumerate() {
            let parameters: Vec<usize> = self
                .show
                .patch
                .parameters_of(target)
                .into_iter()
                .filter(|(_, p)| keep(p))
                .map(|(i, _)| i)
                .collect();
            touched += usize::from(!parameters.is_empty());
            for parameter in parameters {
                let t = self.spreading.part(index, count);
                let timing = self.param_times.entry(ParamKey { fixture: target.fixture, parameter }).or_default();
                if let Some(fade) = fade {
                    timing.fade = Some(fade.at(t));
                }
                if let Some(delay) = delay {
                    timing.delay = Some(delay.at(t));
                }
            }
        }
        if touched == 0 {
            return invalid("aucun paramètre de la sélection ne prend ces temps");
        }
        let mut parts = Vec::new();
        if let Some(fade) = fade {
            parts.push(format!("fondu {}", fade.describe()));
        }
        if let Some(delay) = delay {
            parts.push(format!("délai {}", delay.describe()));
        }
        let live = if self.prog_time.on { "" } else { " (enregistrés avec la cue ; Prog Time pour les jouer en direct)" };
        let spread = fade.or(delay).is_some_and(|t| t.to.is_some()) && !self.spreading.is_default();
        let live = if spread { format!(" — {}{live}", self.spreading.describe()) } else { live.to_string() };
        Ok(format!("Temps sur {} : {}{live}", plural(touched, "cible"), parts.join(", ")))
    }

    /// `Attribute "Pan" At 50`, `At + 10` : un paramètre nommé (le dimmer sans nom) sur toute
    /// la sélection, à une valeur ou relatif à sa valeur en cours (programmer, sinon sortie).
    fn set_attribute(&mut self, name: Option<&str>, value: Value) -> Result<String, CommandError> {
        if self.selection.is_empty() {
            return invalid("aucune sélection");
        }
        let wanted = |p: &Parameter| is_named(p, name);
        // Cibles concernées, dans l'ordre de sélection : un éventail s'étale sur elles seules.
        let targets: Vec<(Target, Vec<usize>)> = self
            .selection
            .clone()
            .into_iter()
            .map(|target| {
                let parameters =
                    self.show.patch.parameters_of(target).into_iter().filter(|(_, p)| wanted(p)).map(|(i, _)| i).collect();
                (target, parameters)
            })
            .filter(|(_, parameters): &(Target, Vec<usize>)| !parameters.is_empty())
            .collect();
        let touched = targets.len();
        let full = u16::MAX as f32;
        for (index, (target, parameters)) in targets.into_iter().enumerate() {
            for parameter in parameters {
                let key = ParamKey { fixture: target.fixture, parameter };
                let percent = match value {
                    Value::Relative(delta) => {
                        let current = self.programmer.get(&key).copied().or_else(|| self.live_value(key)).unwrap_or(0);
                        (current as f32 / full * 100.0 + delta).clamp(0.0, 100.0)
                    }
                    _ => value.at(self.spreading.part(index, touched)).unwrap_or(0.0),
                };
                self.send_value(target, parameter, (percent / 100.0 * full).round() as u16);
            }
        }
        let label = name.unwrap_or("Dimmer");
        if touched == 0 {
            return invalid(format!("aucun paramètre « {label} » dans la sélection"));
        }
        self.selection_used = true;
        let what = match value {
            Value::Percent(p) => format!("à {p} %"),
            Value::Relative(d) if d >= 0.0 => format!("+ {d} %"),
            Value::Relative(d) => format!("- {} %", -d),
            Value::Fan { from, to, back: None } => format!("en éventail de {from} à {to} %"),
            Value::Fan { from, to, back: Some(back) } => format!("en éventail de {from} à {to} puis {back} %"),
        };
        let what = if matches!(value, Value::Fan { .. }) && !self.spreading.is_default() {
            format!("{what} ({})", self.spreading.describe())
        } else {
            what
        };
        Ok(format!("{label} {what} sur {}", plural(touched, "cible")))
    }

    fn set_dimmer(&mut self, percent: f32) -> Result<String, CommandError> {
        if self.selection.is_empty() {
            return invalid("aucune sélection");
        }
        let value = (percent / 100.0 * u16::MAX as f32).round() as u16;
        let mut touched = 0;
        for target in self.selection.clone() {
            let dimmers: Vec<usize> = self
                .show
                .patch
                .parameters_of(target)
                .into_iter()
                .filter(|(_, p)| p.attribute == Attribute::Dimmer)
                .map(|(i, _)| i)
                .collect();
            touched += usize::from(!dimmers.is_empty());
            for parameter in dimmers {
                self.send_value(target, parameter, value);
            }
        }
        if touched == 0 {
            return invalid("aucun dimmer dans la sélection");
        }
        self.selection_used = true;
        Ok(format!("Dimmer à {percent} % sur {}", plural(touched, "cible")))
    }

    /// Place un projecteur sur scène (fenêtre Scène).
    pub fn set_stage_place(&mut self, fixture: FixtureId, place: folie_show::StagePlace) -> Result<Outcome, CommandError> {
        if self.show.patch.get(fixture).is_none() {
            return invalid(format!("Fixture {fixture} n'est pas patchée"));
        }
        self.show.stage.insert(fixture, place);
        Ok(Outcome::changed(format!("Fixture {fixture} placée")))
    }

    /// Rend des projecteurs à leur place automatique, sur la perche.
    pub fn reset_stage_places(&mut self, fixtures: &[FixtureId]) -> Result<Outcome, CommandError> {
        let removed = fixtures.iter().filter(|f| self.show.stage.remove(f).is_some()).count();
        Ok(Outcome::changed(format!("{} replacée(s) sur la perche", plural(removed, "fixture"))))
    }

    pub fn store_group(&mut self, number: u32, name: Option<String>) -> Result<Outcome, CommandError> {
        if self.selection.is_empty() {
            return invalid("aucune sélection à enregistrer");
        }
        let replaced = self.show.groups.get(&number);
        let name = name
            .or_else(|| replaced.map(|g| g.name.clone()))
            .unwrap_or_else(|| format!("Groupe {number}"));
        let verb = if replaced.is_some() { "remplacé" } else { "enregistré" };
        let count = self.selection.len();
        self.show.groups.insert(number, Group { name: name.clone(), targets: self.selection.clone() });
        Ok(Outcome::changed(format!("Groupe {number} « {name} » {verb} ({})", plural(count, "cible"))))
    }

    pub fn select_group(&mut self, number: u32, mode: SelectMode) -> Result<Outcome, CommandError> {
        let Some(group) = self.show.groups.get(&number) else {
            return invalid(format!("le groupe {number} n'existe pas"));
        };
        let (name, targets) = (group.name.clone(), group.targets.clone());
        self.select(targets, mode);
        Ok(Outcome::info(format!("Groupe {number} « {name} » sélectionné")))
    }

    /// Enregistre les valeurs du programmer de cette famille : pour la
    /// sélection, ou pour toutes les fixtures programmées s'il n'y a pas de sélection.
    pub fn store_preset(
        &mut self,
        family: FeatureGroup,
        number: u32,
        name: Option<String>,
    ) -> Result<Outcome, CommandError> {
        let targets: Vec<Target> = if self.selection.is_empty() {
            self.show.patch.fixtures().iter().map(|f| Target::whole(f.id)).collect()
        } else {
            self.selection.clone()
        };
        let mut preset = Preset::default();
        for target in targets {
            for (index, parameter) in self.show.patch.parameters_of(target) {
                if parameter.attribute.group() != family {
                    continue;
                }
                let key = ParamKey { fixture: target.fixture, parameter: index };
                if let Some(value) = self.programmer.get(&key) {
                    preset.values.entry(target.fixture).or_default().insert(parameter.name.clone(), *value);
                }
            }
        }
        if preset.values.is_empty() {
            return invalid(format!("aucune valeur « {} » dans le programmer", family.label()));
        }
        let key = (family, number);
        let replaced = self.show.presets.get(&key);
        preset.name = name
            .or_else(|| replaced.map(|p| p.name.clone()))
            .unwrap_or_else(|| format!("{} {number}", family.label()));
        let verb = if replaced.is_some() { "remplacé" } else { "enregistré" };
        let message = format!(
            "Preset {}.{number} « {} » {verb} ({})",
            family.preset_number(),
            preset.name,
            plural(preset.values.len(), "fixture")
        );
        self.show.presets.insert(key, preset);
        self.sync_playback(); // les cues qui l'utilisent changent avec lui
        Ok(Outcome::changed(message))
    }

    /// Preset en éventail : pour chaque attribut de la famille, les valeurs du programmer sur la
    /// sélection, dans son ordre, réduites à 5 points au plus. Appliqué, il étale ces points
    /// sur n'importe quelle sélection.
    pub fn store_fan_preset(
        &mut self,
        family: FeatureGroup,
        number: u32,
        name: Option<String>,
    ) -> Result<Outcome, CommandError> {
        if self.selection.len() < 2 {
            return invalid("un preset en éventail retient les valeurs de plusieurs fixtures : sélectionnez-en au moins deux, dans l'ordre");
        }
        let mut series: BTreeMap<String, Vec<f32>> = BTreeMap::new();
        for target in &self.selection {
            let mut seen = BTreeSet::new();
            for (index, parameter) in self.show.patch.parameters_of(*target) {
                let attribute = parameter.attribute.key();
                if parameter.attribute.group() != family || seen.contains(&attribute) {
                    continue;
                }
                let key = ParamKey { fixture: target.fixture, parameter: index };
                if let Some(value) = self.programmer.get(&key) {
                    series.entry(attribute.clone()).or_default().push(*value as f32 / u16::MAX as f32 * 100.0);
                    seen.insert(attribute);
                }
            }
        }
        series.retain(|_, values| values.len() >= 2);
        if series.is_empty() {
            return invalid(format!(
                "aucune valeur « {} » du programmer sur au moins deux fixtures de la sélection",
                family.label()
            ));
        }
        let fan: BTreeMap<String, Vec<f32>> =
            series.iter().map(|(a, values)| (a.clone(), folie_show::fan_points(values))).collect();
        let key = (family, number);
        let used = self.show.sequences.values().flat_map(|s| s.cues.values()).any(|cue| {
            cue.values.values().flat_map(|v| v.values()).any(|v| *v == folie_show::CueValue::Preset(family, number))
        });
        if used {
            return invalid(format!(
                "le preset {}.{number} est utilisé par des cues : enregistrez l'éventail ailleurs",
                family.preset_number()
            ));
        }
        let replaced = self.show.presets.get(&key);
        let name = name
            .or_else(|| replaced.map(|p| p.name.clone()))
            .unwrap_or_else(|| format!("{} {number}", family.label()));
        let verb = if replaced.is_some() { "remplacé" } else { "enregistré" };
        let points = fan.values().map(Vec::len).max().unwrap_or(0);
        let message =
            format!("Preset {}.{number} « {name} » {verb} en éventail ({points} points)", family.preset_number());
        self.show.presets.insert(key, Preset { name, values: BTreeMap::new(), fan });
        self.sync_playback();
        Ok(Outcome::changed(message))
    }

    /// Preset en éventail : étale ses points sur la sélection, selon Fan et Wings ; les valeurs
    /// entrent dans le programmer sans lien avec le preset.
    fn apply_fan_preset(&mut self, family: FeatureGroup, number: u32) -> Result<Outcome, CommandError> {
        let preset = self.show.presets[&(family, number)].clone();
        if self.selection.is_empty() {
            return invalid("un preset en éventail s'étale sur la sélection : sélectionnez d'abord des fixtures");
        }
        let count = self.selection.len();
        let mut applied = 0;
        for (position, target) in self.selection.clone().into_iter().enumerate() {
            let t = self.spreading.part(position, count);
            let mut any = false;
            for (index, parameter) in self.show.patch.parameters_of(target) {
                let Some(percent) = preset.fan.get(&parameter.attribute.key()).and_then(|p| folie_show::fan_at(p, t))
                else {
                    continue;
                };
                let key = ParamKey { fixture: target.fixture, parameter: index };
                let value = (percent / 100.0 * u16::MAX as f32).round() as u16;
                self.send_attribute(key, value);
                self.programmer.insert(key, value);
                self.origins.remove(&key);
                any = true;
            }
            applied += usize::from(any);
        }
        if applied == 0 {
            return invalid("aucune cible de la sélection n'a les attributs de cet éventail");
        }
        self.selection_used = true;
        let shape = if self.spreading.is_default() { String::new() } else { format!(" ({})", self.spreading.describe()) };
        Ok(Outcome::info(format!(
            "Preset {}.{number} « {} » étalé en éventail sur {}{shape}",
            family.preset_number(),
            preset.name,
            plural(applied, "cible")
        )))
    }

    /// Applique un preset à la sélection. Sans sélection, sélectionne d'abord
    /// les fixtures qu'il contient.
    pub fn apply_preset(&mut self, family: FeatureGroup, number: u32) -> Result<Outcome, CommandError> {
        let Some(preset) = self.show.presets.get(&(family, number)) else {
            return invalid(format!("le preset {}.{number} n'existe pas", family.preset_number()));
        };
        if preset.is_fan() {
            return self.apply_fan_preset(family, number);
        }
        if self.selection.is_empty() {
            self.selection = preset.values.keys().map(|id| Target::whole(*id)).collect();
        }
        // Les fixtures absentes du preset prennent les valeurs de leur type (global), à
        // défaut celles du même attribut (universel) : voir `Preset::value_for`.
        let (mut applied, mut borrowed) = (0, 0);
        for &target in &self.selection {
            let mut any = false;
            for (index, parameter) in self.show.patch.parameters_of(target) {
                if parameter.attribute.group() != family && !preset.values.contains_key(&target.fixture) {
                    continue; // un preset global ou universel ne déborde pas de sa famille
                }
                if let Some(value) = preset.value_for(&self.show.patch, target.fixture, &parameter.name) {
                    let key = ParamKey { fixture: target.fixture, parameter: index };
                    self.send_attribute(key, value);
                    self.programmer.insert(key, value);
                    self.origins.insert(key, (family, number));
                    any = true;
                }
            }
            applied += usize::from(any);
            borrowed += usize::from(any && !preset.values.contains_key(&target.fixture));
        }
        if applied == 0 {
            return invalid("aucune cible de la sélection n'est dans ce preset");
        }
        self.selection_used = true;
        let shared = if borrowed > 0 { format!(", dont {borrowed} par type ou attribut") } else { String::new() };
        Ok(Outcome::info(format!(
            "Preset {}.{number} « {} » appliqué à {}{shared}",
            family.preset_number(),
            preset.name,
            plural(applied, "cible")
        )))
    }

    /// Renomme un groupe ou un preset (`Label Group 3 "Cour"`).
    pub fn label(&mut self, object: Object, name: String) -> Result<Outcome, CommandError> {
        let slot = match object {
            Object::Group(n) => self.show.groups.get_mut(&n).map(|g| &mut g.name),
            Object::Preset(f, n) => self.show.presets.get_mut(&(f, n)).map(|p| &mut p.name),
            Object::Cue(_) | Object::Macro(_) => None,
        };
        match slot {
            Some(slot) => {
                *slot = name.clone();
                Ok(Outcome::changed(format!("Renommé « {name} »")))
            }
            None => invalid("rien à renommer à ce numéro"),
        }
    }

    /// Supprime un groupe ou un preset (`Delete Group 3`).
    pub fn delete(&mut self, object: Object) -> Result<Outcome, CommandError> {
        let removed = match object {
            Object::Group(n) => self.show.groups.remove(&n).map(|g| format!("Groupe {n} « {} » supprimé", g.name)),
            Object::Preset(f, n) => self
                .show
                .presets
                .remove(&(f, n))
                .map(|p| format!("Preset {}.{n} « {} » supprimé", f.preset_number(), p.name)),
            Object::Cue(_) | Object::Macro(_) => None,
        };
        if removed.is_some() {
            self.sync_playback();
        }
        match removed {
            Some(message) => Ok(Outcome::changed(message)),
            None => invalid("rien à supprimer à ce numéro"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use folie_dmx::NullOutput;
    use folie_engine::{EngineConfig, OutputBinding, Snapshot};
    use folie_fixture::{FixtureId, Library, PatchedFixture};
    use folie_show::{CueNumber, CueValue};

    use super::*;
    use crate::command::fixture;

    /// 4 MH 6 (1 à 4) et un Sunstrip 10 dimmers (10).
    pub(crate) fn console() -> Console {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let (library, _) = Library::load_dir(root);
        let engine = folie_engine::spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![OutputBinding { universe: 0, output: Box::new(NullOutput), guest: false }],
        );
        let mut console = Console::new(engine);
        let mut add = |id, key: &str, mode, address| {
            let fixture_type = library.get(key).unwrap().clone();
            let fixture = PatchedFixture {
                id: FixtureId(id),
                name: format!("F{id}"),
                fixture_type,
                mode,
                universe: 0,
                address,
            };
            console.show.patch.add(fixture).unwrap();
        };
        for i in 0..4 {
            add(i + 1, "martin/rush-mh-6-wash", 0, 1 + 14 * i as u16);
        }
        add(10, "showtec/sunstrip-active-mkii", 3, 101);
        console.patch_changed();
        console
    }

    pub(crate) fn settled(console: &Console) -> Snapshot {
        std::thread::sleep(Duration::from_millis(30));
        console.engine().snapshot()
    }

    pub(crate) fn dmx(console: &Console, channel: u16) -> u8 {
        settled(console).output[0].get(channel).unwrap()
    }

    pub(crate) fn run(console: &mut Console, line: &str) -> Outcome {
        console.execute(line).unwrap_or_else(|e| panic!("{line} : {e}"))
    }

    #[test]
    fn select_and_set_dimmer() {
        let mut c = console();
        run(&mut c, "Fixture 1 Thru 4 - 2");
        assert_eq!(c.selection(), [fixture(1), fixture(3), fixture(4)]);
        let outcome = run(&mut c, "At 50");
        assert_eq!(outcome.message, "Dimmer à 50 % sur 3 cibles");
        assert_eq!(dmx(&c, 2), 128); // dimmer de la fixture 1, canal 2
        assert_eq!(dmx(&c, 16), 0); // fixture 2 non sélectionnée

        // Après une valeur, la sélection suivante remplace.
        run(&mut c, "Fixture 2 At Full");
        assert_eq!(c.selection(), [fixture(2)]);
        assert_eq!(dmx(&c, 16), 255);
    }

    #[test]
    fn thru_backwards_keeps_order_and_sub_fixtures() {
        let mut c = console();
        run(&mut c, "Fixture 4 Thru 2");
        assert_eq!(c.selection(), [fixture(4), fixture(3), fixture(2)]);
        run(&mut c, "Clear");
        run(&mut c, "Fixture 10.2 Thru 10.4 At 100");
        assert_eq!((dmx(&c, 101), dmx(&c, 102), dmx(&c, 104), dmx(&c, 105)), (0, 255, 255, 0));
    }

    #[test]
    fn groups_store_recall_and_survive_repatch() {
        let mut c = console();
        run(&mut c, "Fixture 3 + 1 + 10.5");
        assert!(run(&mut c, r#"Store Group 7 "Cour""#).show_changed);
        assert_eq!(c.show.groups[&7].targets, [fixture(3), fixture(1), "10.5".parse().unwrap()]);
        run(&mut c, "ClearAll");
        run(&mut c, "Group 7 At 100");
        assert_eq!((dmx(&c, 30), dmx(&c, 2), dmx(&c, 105), dmx(&c, 106)), (255, 255, 255, 0));

        c.show.patch.remove(FixtureId(3));
        c.patch_changed();
        assert_eq!(c.show.groups[&7].targets.len(), 2, "la fixture dépatchée quitte le groupe");
        assert!(c.execute("Group 99").is_err());
    }

    /// Blind : un programmer à part, qui ne sort pas ; le live reste sur scène et revient.
    #[test]
    fn blind_has_its_own_programmer() {
        let mut c = console();
        run(&mut c, "Fixture 1 At 100");
        assert_eq!(dmx(&c, 2), 255);

        run(&mut c, "Blind");
        assert!(c.blind() && c.programmer().is_empty(), "programmer blind vide");
        run(&mut c, "Fixture 2 At 50");
        run(&mut c, "Effect 3");
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (255, 0), "la scène ne bouge pas");
        assert_eq!(settled(&c).running_effects, 0, "l'effet blind ne tourne pas");
        // Clear ne vide que le blind… après avoir enregistré : Store prend le programmer blind.
        run(&mut c, "Store Cue 1 Fade 0");
        let cue = &c.show.sequences[&1].cues[&CueNumber::whole(1)];
        assert!(cue.values.contains_key(&FixtureId(2)) && !cue.values.contains_key(&FixtureId(1)));
        run(&mut c, "Fixture 3 At 30");
        assert_eq!(dmx(&c, 2), 255, "le live reste allumé");

        // Sortie du blind : le live revient tel quel, le blind est gardé pour la fois suivante.
        assert!(run(&mut c, "Blind Off").message.contains("live"));
        assert!(!c.blind());
        assert_eq!(c.programmer().len(), 1, "le live : le dimmer de la fixture 1");
        assert_eq!((dmx(&c, 2), dmx(&c, 30)), (255, 0));
        run(&mut c, "Blind");
        assert!(c.programmer().len() >= 2 && c.programmer_effects().len() == 1, "le blind retrouvé");
        run(&mut c, "ClearAll");
        run(&mut c, "Blind");
        assert_eq!(dmx(&c, 2), 255, "ClearAll en blind n'a pas touché au live");
        assert!(!c.blind());

        // Charger un show sort du blind et oublie les deux programmers.
        run(&mut c, "Blind");
        run(&mut c, "Fixture 4 At 100");
        c.load_show(c.show.clone());
        assert!(!c.blind() && c.programmer().is_empty());
        run(&mut c, "Blind");
        assert!(c.programmer().is_empty());
    }

    /// Réadresser garde le numéro : groupe, preset, cue et programmer suivent la fixture.
    #[test]
    fn readdress_keeps_values_everywhere() {
        let mut c = console();
        run(&mut c, "Fixture 3 + 1");
        run(&mut c, r#"Store Group 7 "Cour""#);
        let red = c.show.patch.get(FixtureId(1)).unwrap().mode().parameters[2].clone();
        c.set_like(&red, 0);
        run(&mut c, "Store Preset 4.1");
        run(&mut c, "At 100");
        run(&mut c, "Store Cue 1 Fade 0");
        let (groups, presets, sequences) = (c.show.groups.clone(), c.show.presets.clone(), c.show.sequences.clone());
        let programmer = c.programmer().clone();

        // Fixture 1 (1–14) sur 201, puis 3 et 1 à la suite à partir de 301.
        c.readdress(&[FixtureId(1)], 0, 201).unwrap();
        assert_eq!(c.show.patch.get(FixtureId(1)).unwrap().address, 201);
        assert_eq!(dmx(&c, 202), 255, "le dimmer sort à la nouvelle adresse");
        assert_eq!(dmx(&c, 2), 0, "plus rien à l'ancienne");
        c.readdress(&[FixtureId(3), FixtureId(1)], 0, 301).unwrap();
        assert_eq!(c.show.patch.get(FixtureId(1)).unwrap().address, 315);
        assert_eq!(c.show.groups, groups);
        assert_eq!(c.show.presets, presets);
        assert_eq!(c.show.sequences, sequences);
        assert_eq!(c.programmer(), &programmer);
        assert_eq!(c.selection(), [fixture(3), fixture(1)]);

        // Conflit avec la fixture 2 (15–28) : rien ne bouge.
        assert_eq!(c.readdress(&[FixtureId(1)], 0, 20), Err(PatchError::Overlap(FixtureId(2))));
        assert_eq!(c.show.patch.get(FixtureId(1)).unwrap().address, 315);
    }

    #[test]
    fn presets_store_and_apply() {
        let mut c = console();
        // Sans rouge sur la fixture 1 : on règle le canal Red puis on enregistre la couleur.
        let red = c.show.patch.get(FixtureId(1)).unwrap().mode().parameters[2].clone();
        assert_eq!(red.name, "Red");
        run(&mut c, "Fixture 1");
        c.set_like(&red, 0);
        settled(&c);
        let stored = run(&mut c, r#"Store Preset 4.1 "Sans rouge""#);
        assert_eq!(stored.message, "Preset 4.1 « Sans rouge » enregistré (1 fixture)");
        assert!(c.execute("Store Preset 2.1").is_err(), "aucune valeur de position");

        // Appliqué à la fixture 1 seulement : elle est la seule dans le preset.
        run(&mut c, "ClearAll");
        settled(&c);
        assert_eq!(dmx(&c, 4), 255, "Red par défaut à fond sur la MH 6 (blanc)");
        let applied = run(&mut c, "Preset 4.1");
        assert_eq!(c.selection(), [fixture(1)], "sans sélection : les fixtures du preset");
        assert!(applied.message.contains("appliqué à 1 cible"));
        assert_eq!(dmx(&c, 4), 0);

        run(&mut c, r#"Label Preset 4.1 "Cyan""#);
        assert_eq!(c.show.presets[&(FeatureGroup::Color, 1)].name, "Cyan");
        run(&mut c, "Delete Preset 4.1");
        assert!(c.show.presets.is_empty());
    }

    /// La roue virtuelle de la ServoColor 4K n'agit qu'avec le Blanc à 0 (vérifié sur l'appareil).
    #[test]
    fn servocolor_wheel_turns_white_off() {
        let mut c = console();
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let (library, _) = Library::load_dir(root);
        let fixture_type = library.get("starway/servo-color-4k").unwrap().clone();
        let mode = fixture_type.modes.iter().position(|m| m.footprint == 20).unwrap();
        let servo = PatchedFixture { id: FixtureId(20), name: "Servo".into(), fixture_type, mode, universe: 0, address: 201 };
        c.show.patch.add(servo).unwrap();
        c.patch_changed();
        let parameters = c.show.patch.get(FixtureId(20)).unwrap().mode().parameters.clone();
        let find = |name: &str| parameters.iter().position(|p| p.name == name).unwrap();
        let (wheel, white) = (find("Virtual Color Wheel"), find("White"));
        let key = |parameter| ParamKey { fixture: FixtureId(20), parameter };

        run(&mut c, "Fixture 20");
        c.set_like(&parameters[white], u16::MAX);
        c.set_like(&parameters[wheel], 0);
        assert_eq!(c.programmer().get(&key(white)), Some(&u16::MAX), "roue au neutre : le Blanc reste");
        c.set_like(&parameters[wheel], 11 * 257);
        assert_eq!(c.programmer().get(&key(white)), Some(&0), "roue utilisée : Blanc à 0");
        assert_eq!(c.programmer().get(&key(wheel)), Some(&(11 * 257)));
    }

    #[test]
    fn release_a_single_parameter() {
        let mut c = console();
        run(&mut c, "Fixture 1 Thru 2 At 100");
        let fixture = c.show.patch.get(FixtureId(1)).unwrap().clone();
        let red = fixture.mode().parameters[2].clone();
        c.set_like(&red, 0);
        settled(&c);
        c.release_like(&red);
        assert_eq!((dmx(&c, 4), dmx(&c, 18)), (255, 255), "rouge relâché sur les deux fixtures : retour au blanc");
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (255, 255), "le dimmer reste programmé");
        assert_eq!(c.programmer().len(), 2);
    }

    #[test]
    fn clear_twice_like_ma() {
        let mut c = console();
        run(&mut c, "Fixture 1 At 100");
        assert_eq!(run(&mut c, "Clear").message, "Sélection vidée (Clear à nouveau pour vider le programmer)");
        assert_eq!(dmx(&c, 2), 255, "le programmer est encore là");
        assert_eq!(run(&mut c, "Clear").message, "Programmer vidé");
        assert_eq!(dmx(&c, 2), 0);
    }

    #[test]
    fn errors_are_explained() {
        let mut c = console();
        let err = |c: &mut Console, line| c.execute(line).unwrap_err().to_string();
        assert_eq!(err(&mut c, "Fixture 99"), "Fixture 99 n'est pas patchée");
        assert_eq!(err(&mut c, "At 50"), "aucune sélection");
        assert_eq!(err(&mut c, "Preset 4.9"), "le preset 4.9 n'existe pas");
        assert!(err(&mut c, "Fixture 1.2").contains("n'est pas patchée"), "la MH 6 n'a pas de sous-fixture");
        assert!(err(&mut c, "Fixture 1 Thru 10.2").contains("Thru"));
    }

    #[test]
    fn cues_track_go_and_back() {
        let mut c = console();
        run(&mut c, "Fixture 1 At 100");
        run(&mut c, r#"Store Cue 1 Fade 0 "Face""#);
        run(&mut c, "ClearAll");
        run(&mut c, "Fixture 2 At 50");
        let stored = run(&mut c, "Store Cue Fade 0");
        assert!(stored.message.starts_with("Cue 2 enregistrée"), "{}", stored.message);
        run(&mut c, "ClearAll");
        assert_eq!(dmx(&c, 2), 0, "programmer vidé : rien ne sort");

        run(&mut c, "Go");
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (255, 0));
        run(&mut c, "Go");
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (255, 128), "la fixture 1 est suivie (tracking)");
        run(&mut c, "Back");
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (255, 0));

        // Release : la fixture 1 ne tient plus à partir de la cue 3.
        run(&mut c, "Fixture 1 At 0");
        run(&mut c, "Store Cue 3 Fade 0");
        run(&mut c, "ClearAll");
        run(&mut c, "Goto Cue 3");
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (0, 128));
        run(&mut c, "Off");
        assert_eq!(dmx(&c, 16), 0);
    }

    #[test]
    fn cues_follow_their_presets() {
        let mut c = console();
        let red = c.show.patch.get(FixtureId(3)).unwrap().mode().parameters[2].clone();
        run(&mut c, "Fixture 3");
        c.set_like(&red, u16::MAX);
        settled(&c);
        run(&mut c, r#"Store Preset 4.1 "Rouge""#);
        run(&mut c, "ClearAll");

        run(&mut c, "Fixture 3");
        run(&mut c, "Preset 4.1");
        settled(&c);
        run(&mut c, "Store Cue 1 Fade 0");
        run(&mut c, "ClearAll");
        let cue = &c.show.sequences[&1].cues[&CueNumber::whole(1)];
        assert_eq!(cue.values[&FixtureId(3)]["Red"], CueValue::Preset(FeatureGroup::Color, 1));

        run(&mut c, "Go");
        assert_eq!(dmx(&c, 32), 255);
        // On retouche le preset : la cue suit sans être réenregistrée.
        run(&mut c, "Fixture 3");
        c.set_like(&red, 0x8000);
        settled(&c);
        run(&mut c, "Store Preset 4.1");
        run(&mut c, "ClearAll");
        assert_eq!(dmx(&c, 32), 128);
    }

    #[test]
    fn presets_reach_fixtures_of_the_same_type_and_attribute() {
        use folie_show::PresetReach;
        let mut c = console();
        run(&mut c, "Fixture 1 At 70");
        run(&mut c, r#"Store Preset 1.1 "Plein""#);
        run(&mut c, "ClearAll");
        let preset = &c.show.presets[&(FeatureGroup::Dimmer, 1)];
        assert_eq!(preset.values.keys().collect::<Vec<_>>(), [&FixtureId(1)], "enregistré sur la fixture 1 seule");
        assert_eq!(preset.reach(&c.show.patch, FixtureId(1)), Some(PresetReach::Selective));
        assert_eq!(preset.reach(&c.show.patch, FixtureId(2)), Some(PresetReach::Global), "même type : MH 6");
        assert_eq!(preset.reach(&c.show.patch, FixtureId(10)), Some(PresetReach::Universal), "Sunstrip : dimmers");

        // Fixture 2 (même type) et le Sunstrip (autre type) prennent le preset.
        run(&mut c, "Fixture 2 + 10");
        let outcome = run(&mut c, "Preset 1.1");
        assert_eq!(outcome.message, "Preset 1.1 « Plein » appliqué à 2 cibles, dont 2 par type ou attribut");
        assert_eq!(dmx(&c, 16), 179, "dimmer de la fixture 2 à 70 %");
        let sunstrip = c.show.patch.get(FixtureId(10)).unwrap().mode().parameters.clone();
        for (index, parameter) in sunstrip.iter().enumerate().filter(|(_, p)| p.attribute == Attribute::Dimmer) {
            let key = ParamKey { fixture: FixtureId(10), parameter: index };
            assert_eq!(c.programmer().get(&key), Some(&45_875), "{} à 70 %", parameter.name);
        }

        // La cue garde le lien : retoucher le preset sur la fixture 1 change la fixture 2.
        run(&mut c, "Store Cue 1 Fade 0");
        run(&mut c, "ClearAll");
        run(&mut c, "Go");
        assert_eq!(dmx(&c, 16), 179);
        run(&mut c, "Fixture 1 At 40");
        run(&mut c, "Store Preset 1.1");
        run(&mut c, "ClearAll");
        assert_eq!(dmx(&c, 16), 102, "la fixture 2 suit son type");
    }

    #[test]
    fn color_picker_translates_per_fixture() {
        use crate::color::key_of;
        let mut c = console();
        // MH 6 (RGBW + roue simulée) : orange pastel → blanc extrait, roue ouverte.
        run(&mut c, "Fixture 1");
        assert_eq!(c.apply_color([1.0, 0.75, 0.5]), 1);
        let t = fixture(1);
        let value = |c: &Console, name| c.programmer()[&key_of(c, t, name)];
        assert_eq!(value(&c, "White"), 32_768, "la part commune passe dans le blanc");
        assert_eq!((value(&c, "Red"), value(&c, "Green"), value(&c, "Blue")), (32_768, 16_384, 0));
        assert_eq!(value(&c, "Color Wheel") >> 8, 0, "roue en position ouverte");

        // Le Sunstrip n'a pas de couleur : rien n'est envoyé.
        run(&mut c, "Fixture 10");
        assert_eq!(c.apply_color([1.0, 0.0, 0.0]), 0);
    }

    #[test]
    fn wheel_only_picks_the_nearest_color() {
        let c = console();
        let parameters = c.show.patch.parameters_of(fixture(1));
        let wheel: Vec<(usize, &Parameter)> =
            parameters.into_iter().filter(|(_, p)| p.attribute == Attribute::ColorMacro).collect();
        // Vert pur : la couleur 12 (R0 G255 B0 W0), DMX 66 à 70.
        let values = crate::color::color_values(&wheel, [0.0, 1.0, 0.0]);
        assert_eq!(values.len(), 1);
        assert_eq!(values[0].1 >> 8, 66);
    }

    #[test]
    fn preset_colors() {
        let c = console();
        let preset = |values: &[(&str, u16)], fixture| folie_show::Preset {
            name: String::new(),
            values: std::collections::BTreeMap::from([(
                FixtureId(fixture),
                values.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
            )]),
            fan: Default::default(),
        };
        // MH 6 (blanc par défaut) : rouge seul, puis rouge + vert = jaune ; la roue (couleur 12, vert) prime.
        let red = [("Red", 65_535), ("Green", 0), ("Blue", 0), ("White", 0)];
        assert_eq!(preset_color(&preset(&red, 1), &c.show.patch), Some([255, 0, 0]));
        let yellow = [("Red", 65_535), ("Green", 65_535), ("Blue", 0), ("White", 0)];
        assert_eq!(preset_color(&preset(&yellow, 1), &c.show.patch), Some([255, 255, 0]));
        assert_eq!(preset_color(&preset(&[("Red", 65_535)], 1), &c.show.patch), Some([255, 255, 255]), "le reste au défaut");
        let wheel = preset(&[("Red", 65_535), ("Color Wheel", 66 * 257)], 1);
        assert_eq!(preset_color(&wheel, &c.show.patch), Some([0, 255, 0]));
        // Le Sunstrip n'a pas de couleur.
        assert_eq!(preset_color(&preset(&[("Dimmer 1", 65_535)], 10), &c.show.patch), None);
    }

    #[test]
    fn preset_gobos() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let (library, _) = Library::load_dir(root);
        let spot = library.get("varytec/hero-spot-230").unwrap().clone();
        let is_wheel = |p: &&Parameter| p.attribute == Attribute::Gobo && p.capabilities.iter().any(|c| c.resource.is_some());
        let mode = spot.modes.iter().position(|m| m.parameters.iter().any(|p| is_wheel(&p))).unwrap();
        let mut patch = Patch::default();
        patch
            .add(PatchedFixture { id: FixtureId(5), name: "Spot".into(), fixture_type: spot.clone(), mode, universe: 0, address: 1 })
            .unwrap();
        let wheel = spot.modes[mode].parameters.iter().find(is_wheel).unwrap();
        let with_image = wheel.capabilities.iter().find(|c| c.resource.is_some()).unwrap();
        let open = wheel.capabilities.iter().find(|c| c.resource.is_none()).unwrap();
        let preset = |value: u16| folie_show::Preset {
            name: String::new(),
            values: std::collections::BTreeMap::from([(FixtureId(5), [(wheel.name.clone(), value)].into())]),
            fan: Default::default(),
        };
        let image = preset_gobo(&preset(with_image.select_value()), &patch).expect("image du gobo");
        assert_eq!(image, spot.gobos[with_image.resource.as_ref().unwrap()]);
        assert!(preset_gobo(&preset(open.select_value()), &patch).is_none(), "emplacement sans image : rien");
    }

    #[test]
    fn presets_in_programmer_and_in_executors() {
        use std::collections::BTreeMap;
        let mut c = console();
        let red = c.show.patch.get(FixtureId(1)).unwrap().mode().parameters[2].clone();
        run(&mut c, "Fixture 1");
        c.set_like(&red, u16::MAX);
        run(&mut c, "Store Preset 4.1");
        run(&mut c, "ClearAll");
        run(&mut c, "Fixture 1");
        run(&mut c, "Preset 4.1");
        assert!(c.programmer_presets().contains(&(FeatureGroup::Color, 1)));
        run(&mut c, "Store Cue 1 Fade 0");
        run(&mut c, "ClearAll");
        assert!(c.programmer_presets().is_empty());
        run(&mut c, "Fixture 2 At 50");
        run(&mut c, "Store Cue 2 Fade 0");
        run(&mut c, "ClearAll");

        // La cue 2 ne touche pas la fixture 1 : le preset reste joué par tracking.
        let used = c.presets_in_use(&BTreeMap::from([(1, 1)]));
        assert_eq!(used.get(&(FeatureGroup::Color, 1)), Some(&vec![1]));
        assert!(c.presets_in_use(&BTreeMap::new()).is_empty());
    }

    /// Programmer vide : une cue vide, qui ne porte qu'une commande ; mais on ne complète
    /// pas une cue existante avec rien.
    #[test]
    fn empty_cue_carries_a_command() {
        let mut c = console();
        run(&mut c, "Executor 3");
        let stored = run(&mut c, "Store Cue 2");
        assert!(stored.message.contains("Cue 2 vide enregistrée"), "{}", stored.message);
        let sequence = &c.show.sequences[&c.show.executors[&3].sequence];
        assert!(sequence.cues[&CueNumber::whole(2)].values.is_empty());
        c.set_cue_command(CueNumber::whole(2), "Macro 4; Sound 1").unwrap();
        assert_eq!(c.execute("Store Cue 2").unwrap_err().to_string(), "programmer vide : rien à ajouter à la cue 2");
    }

    #[test]
    fn executors_and_cue_errors() {
        let mut c = console();
        assert!(run(&mut c, "Executor 2").message.contains("vide"));
        run(&mut c, "Fixture 4 At 100");
        run(&mut c, "Store Cue 1 Fade 0");
        run(&mut c, "ClearAll");
        assert_eq!(c.show.executors[&2].sequence, 1, "première séquence créée pour l'executor 2");

        run(&mut c, "Go Executor 2");
        assert_eq!(dmx(&c, 44), 255);
        run(&mut c, "Executor 2 At 50");
        assert_eq!(dmx(&c, 44), 128, "le fader dose l'intensité");

        let err = |c: &mut Console, line| c.execute(line).unwrap_err().to_string();
        assert_eq!(err(&mut c, "Go Executor 9"), "l'executor 9 n'a pas de séquence");
        assert_eq!(err(&mut c, "Goto Cue 7"), "la cue 7 n'existe pas");
        assert!(run(&mut c, "Delete Cue 1").show_changed);
        assert_eq!(err(&mut c, "Delete Cue 1"), "la cue 1 n'existe pas");
    }

    #[test]
    fn effects_run_in_programmer_and_track_in_cues() {
        let mut c = console();
        run(&mut c, "Fixture 1 Thru 4");
        let applied = run(&mut c, "Effect 3"); // Vague : sinus avec éventail de 360°
        assert_eq!(applied.message, "Effet « Vague » sur 4 cible(s)");
        assert_eq!(settled(&c).running_effects, 1);

        // Chaque MH 6 reçoit son dimmer avec un quart de période de décalage.
        let wave = crate::effects::instance(&c.programmer_effects()[0], 1, &c.show.patch, &c.show.presets);
        let phases: Vec<f32> = wave.lines[0].params.iter().map(|(_, p)| *p).collect();
        assert_eq!(phases, [0.0, 0.25, 0.5, 0.75]);

        run(&mut c, "Store Cue 1 Fade 0");
        run(&mut c, "ClearAll");
        assert_eq!(settled(&c).running_effects, 0, "Clear arrête les effets du programmer");
        run(&mut c, "Fixture 1 At 50");
        run(&mut c, "Store Cue 2 Fade 0");
        run(&mut c, "ClearAll");

        let cue = |n| &c.show.sequences[&1].cues[&CueNumber::whole(n)];
        assert!(cue(1).effects.as_ref().is_some_and(|e| e.len() == 1));
        assert_eq!(cue(2).effects, None, "la cue 2 n'enregistre pas d'effet : celui de la cue 1 continue");
        let states = cues::tracked_states(1, &c.show.sequences[&1], &c.show.patch, &c.show.presets);
        assert_eq!(states[1].effects.len(), 1);
        assert_eq!(states[0].effects[0].id, states[1].effects[0].id, "même effet, même phase");

        run(&mut c, "Go");
        assert_eq!(settled(&c).running_effects, 1, "l'executor joue l'effet de la cue");
        run(&mut c, "Off");
        assert_eq!(settled(&c).running_effects, 0);
    }

    #[test]
    fn tempo_is_saved_and_reaches_the_engine() {
        let mut c = console();
        assert!(run(&mut c, "Tempo 98").show_changed);
        assert_eq!(c.show.tempo, 98.0);
        assert_eq!(settled(&c).tempo, 98.0);
        assert!(c.execute("Effect 10").unwrap_err().to_string().contains("n'existe pas"));
        assert_eq!(c.execute("Effect 1").unwrap_err().to_string(), "aucune sélection");
    }

    #[test]
    fn executor_modes_and_management() {
        use folie_show::ExecutorMode;
        let mut c = console();
        assert!(c.press(3).unwrap_err().to_string().contains("Store, puis cliquez-le"));

        run(&mut c, "Fixture 1 At 100");
        assert!(run(&mut c, "Store Executor 3").message.starts_with("Cue 1 enregistrée sur l'executor 3"));
        run(&mut c, "ClearAll");
        // Store Executor sélectionne l'executor : on peut retoucher sa cue tout de suite.
        c.set_cue_times(CueNumber::whole(1), 0.0, 0.0).unwrap();
        c.set_executor_mode(3, ExecutorMode::Toggle).unwrap();
        c.press(3).unwrap();
        assert_eq!(dmx(&c, 2), 255, "bascule : allumé");
        c.press(3).unwrap();
        assert_eq!(dmx(&c, 2), 0, "bascule : éteint");

        c.set_executor_mode(3, ExecutorMode::Flash).unwrap();
        c.flash(3, true);
        assert_eq!(dmx(&c, 2), 255);
        c.flash(3, false);
        assert_eq!(dmx(&c, 2), 0);

        // Options : protégé, l'executor 3 résiste à Off All ; l'executor 1, non.
        c.set_executor_mode(3, ExecutorMode::Go).unwrap();
        let protected = folie_show::ExecutorOptions { protected: true, ..Default::default() };
        c.set_executor_options(3, protected).unwrap();
        run(&mut c, "Fixture 2 At 100");
        run(&mut c, "Store Cue Fade 0");
        run(&mut c, "Executor 1");
        run(&mut c, "Store Cue Fade 0");
        run(&mut c, "ClearAll");
        run(&mut c, "Go Executor 1");
        run(&mut c, "Go Executor 3");
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (255, 255));
        assert_eq!(run(&mut c, "Off All").message, "Executors éteints, sauf 1 protégé(s)");
        assert_eq!(dmx(&c, 2), 255, "executor 3 protégé : toujours allumé");
        run(&mut c, "Off Executor 3");
        c.clear_executor(1).unwrap();

        c.rename_executor(3, "Face".into()).unwrap();
        assert_eq!(c.executor(3).unwrap().1.name, "Face");
        c.assign_sequence(4, 1).unwrap();
        assert_eq!(c.clear_executor(3).unwrap().message, "Executor 3 vidé", "la séquence sert encore à l'executor 4");
        assert_eq!(c.clear_executor(4).unwrap().message, "Executor 4 vidé, séquence supprimée");
        assert!(c.show.sequences.is_empty());
    }

    #[test]
    fn executor_pages_and_fixed_executors() {
        let mut c = console();
        let err = |c: &mut Console, line| c.execute(line).unwrap_err().to_string();
        run(&mut c, "Fixture 4 At 100");
        run(&mut c, "Executor 1");
        run(&mut c, "Store Cue 1 Fade 0");
        run(&mut c, "ClearAll");

        // Page 2 : l'executor 1 y est un autre executor, encore vide.
        assert_eq!(run(&mut c, "Page 2").message, "Page 2");
        assert_eq!(c.executor_at(1), 101);
        assert_eq!(err(&mut c, "Go Executor 1"), "l'executor 2.1 n'a pas de séquence");
        run(&mut c, "Fixture 1 At 100");
        assert_eq!(run(&mut c, "Store Executor 1").message, "Cue 1 enregistrée sur l'executor 2.1 (fondu 2 s)");
        run(&mut c, "ClearAll");
        assert!(c.show.executors.contains_key(&101));

        // Un numéro page.place vise une autre page sans quitter la page courante.
        run(&mut c, "Go Executor 1.1");
        assert_eq!(dmx(&c, 44), 255, "l'executor 1 de la page 1 joue");
        run(&mut c, "Page -");
        assert_eq!(c.page(), 1);
        assert_eq!(dmx(&c, 44), 255, "changer de page n'éteint rien");
        run(&mut c, "Page -");
        assert_eq!(c.page(), 1, "pas de page 0");

        // Fix : l'executor 1 de la page 1 reste à sa place sur la page 2.
        assert_eq!(run(&mut c, "Fix Executor 1").message, "Executor 1 fixé sur toutes les pages");
        run(&mut c, "Page +");
        assert_eq!(c.executor_at(1), 1, "l'executor fixé l'emporte sur celui de la page");
        run(&mut c, "Off Executor 1");
        assert_eq!(dmx(&c, 44), 0);
        assert_eq!(
            err(&mut c, "Fix Executor 2.1"),
            "l'executor 1 est déjà fixé à la place 1",
            "une seule place fixée par numéro"
        );
        assert_eq!(run(&mut c, "Fix 1").message, "Executor 1 rendu à sa page");
        assert_eq!(c.executor_at(1), 101);

        assert!(c.rename_page(2, " Acte 2 ".into()).show_changed);
        assert_eq!(c.page_name(2), "Acte 2");
        assert_eq!(run(&mut c, "Page 2").message, "Page 2 « Acte 2 »");
    }

    #[test]
    fn release_is_stored_in_cues() {
        let mut c = console();
        run(&mut c, "Fixture 1 + 2 At 100");
        run(&mut c, "Store Cue 1 Fade 0");
        run(&mut c, "ClearAll");
        assert_eq!(c.execute("Release").unwrap_err().to_string(), "aucune sélection à relâcher");
        assert_eq!(run(&mut c, "Fixture 1 Release").message, "11 paramètres relâchés : Store les enregistre dans la cue");
        assert_eq!(c.released().len(), 11);
        // Une valeur saisie ensuite n'est plus relâchée.
        run(&mut c, "Fixture 1 At 50");
        assert_eq!(c.released().len(), 10);
        run(&mut c, "Fixture 1 Release");
        run(&mut c, "Store Cue 2 Fade 0");
        let cue = &c.selected_sequence().unwrap().1.cues[&CueNumber::whole(2)];
        assert_eq!(cue.values[&FixtureId(1)]["Dimmer"], CueValue::Release);
        run(&mut c, "ClearAll");
        assert!(c.released().is_empty(), "Clear vide aussi les relâchements");

        run(&mut c, "Go");
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (255, 255));
        run(&mut c, "Go");
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (0, 255), "cue 2 : la fixture 1 n'est plus tenue");
    }

    #[test]
    fn swop_kill_assert_and_chaser_options() {
        use folie_show::{ExecutorMode, ExecutorOptions};
        let mut c = console();
        run(&mut c, "Fixture 1 At 100");
        run(&mut c, "Store Executor 1");
        run(&mut c, "ClearAll");
        run(&mut c, "Fixture 1 At 50");
        run(&mut c, "Fixture 2 At 100");
        run(&mut c, "Store Executor 2");
        run(&mut c, "ClearAll");
        for executor in [1, 2] {
            c.select_executor(executor);
            c.set_cue_times(CueNumber::whole(1), 0.0, 0.0).unwrap();
        }

        // Kill : la touche de l'executor 2 éteint l'executor 1.
        c.set_executor_mode(2, ExecutorMode::Kill).unwrap();
        run(&mut c, "Go Executor 1");
        c.press(2).unwrap();
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (128, 255), "dimmer de la fixture 1 donné par l'executor 2 seul");
        assert_eq!(settled(&c).executors[&1].cue, None);

        // Swop : maintenu, seul l'executor 2 éclaire.
        c.set_executor_mode(2, ExecutorMode::Swop).unwrap();
        run(&mut c, "Go Executor 1");
        c.flash(2, true);
        assert_eq!(dmx(&c, 2), 128);
        c.flash(2, false);
        assert_eq!(dmx(&c, 2), 255);

        // Assert en ligne de commande.
        assert_eq!(run(&mut c, "Assert Executor 1").message, "Assert executor 1");
        assert!(c.execute("Assert Executor 9").is_err());

        // Les options du chenillard arrivent au moteur : il avance seul.
        run(&mut c, "Fixture 3 At 100");
        run(&mut c, "Store Executor 1");
        run(&mut c, "ClearAll");
        let mut options = ExecutorOptions { chaser: true, ..Default::default() };
        options.chaser_settings.bpm = 600.0;
        c.set_executor_options(1, options).unwrap();
        run(&mut c, "Off Executor 1");
        run(&mut c, "Go Executor 1");
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..20 {
            seen.extend(settled(&c).executors[&1].cue);
        }
        assert_eq!(seen.len(), 2, "les deux pas ont défilé");
    }

    /// Un executor à plusieurs faders prend les places suivantes : elles doivent être libres,
    /// et rien ne s'y enregistre tant qu'il les occupe.
    #[test]
    fn wide_executors_take_the_next_places() {
        use folie_show::{ExecutorOptions, FaderFunction};
        let mut c = console();
        run(&mut c, "Fixture 1 At 100");
        run(&mut c, "Store Executor 2");
        run(&mut c, "Store Executor 4");
        let wide = |extras: [Option<FaderFunction>; 2]| ExecutorOptions { extra_faders: extras, ..Default::default() };
        let speed = Some(FaderFunction::Speed);
        assert!(c.set_executor_options(2, wide([speed, Some(FaderFunction::Crossfade)])).is_err(), "la place 4 est prise");
        c.set_executor_options(2, wide([speed, None])).unwrap();
        assert_eq!(c.covered_by(3), Some(2));
        assert_eq!(c.covered_by(4), None);
        assert!(c.execute("Store Executor 3").is_err(), "place recouverte");
        // Doublons et trous retirés : la fonction du principal ne compte pas deux fois.
        c.set_executor_options(4, wide([Some(FaderFunction::Master), speed])).unwrap();
        assert_eq!(c.show.executors[&4].options.extras().collect::<Vec<_>>(), [FaderFunction::Speed]);
        assert!(c.set_executor_options(9, wide([speed, Some(FaderFunction::Temp)])).is_err(), "la rangée s'arrête à 10");
        // Le fader en plus arrive au moteur.
        c.set_extra_fader(2, 0, 20.0).unwrap();
        assert!(c.set_extra_fader(2, 1, 20.0).is_err(), "pas de second fader en plus");
        assert!((settled(&c).executors[&2].extra_levels[0] - 0.2).abs() < 1e-3);
    }

    #[test]
    fn attribute_values_absolute_and_relative() {
        let mut c = console();
        let index = |c: &Console, name: &str| {
            c.show.patch.get(FixtureId(1)).unwrap().mode().parameters.iter().position(|p| p.name == name).unwrap()
        };
        let programmed = |c: &Console, fixture: u32, name: &str| {
            let key = ParamKey { fixture: FixtureId(fixture), parameter: index(c, name) };
            c.programmer().get(&key).map(|v| (*v as f32 / u16::MAX as f32 * 100.0).round())
        };
        assert_eq!(run(&mut c, r#"Fixture 1 Thru 2 Attribute "Pan" At 25"#).message, "Pan à 25 % sur 2 cibles");
        assert_eq!((programmed(&c, 1, "Pan"), programmed(&c, 2, "Pan")), (Some(25.0), Some(25.0)));
        assert_eq!(programmed(&c, 1, "Dimmer"), None, "seul le Pan est touché");

        // Relatif : depuis ce qui sort (0), puis depuis le programmer.
        assert_eq!(run(&mut c, "At + 10").message, "Dimmer + 10 % sur 2 cibles");
        assert_eq!(programmed(&c, 1, "Dimmer"), Some(10.0));
        run(&mut c, "At + 10");
        assert_eq!(programmed(&c, 2, "Dimmer"), Some(20.0));
        assert_eq!(run(&mut c, "At - 50").message, "Dimmer - 50 % sur 2 cibles");
        assert_eq!(programmed(&c, 1, "Dimmer"), Some(0.0), "jamais sous 0");
        run(&mut c, r#"attribute "pan" at + 10"#);
        assert_eq!(programmed(&c, 1, "Pan"), Some(35.0), "nom sans tenir compte des majuscules");

        let err = c.execute(r#"Attribute "Couleur magique" At 5"#).unwrap_err().to_string();
        assert_eq!(err, "aucun paramètre « Couleur magique » dans la sélection");
        assert!(c.execute("Executor 1 At + 10").is_err(), "un fader prend une valeur absolue");
    }

    #[test]
    fn fan_spreads_values_in_selection_order() {
        let mut c = console();
        // Ordre de sélection 4, 1, 3, 2 : l'éventail le suit.
        run(&mut c, "Fixture 4 + 1 + 3 + 2");
        assert_eq!(run(&mut c, "At 0 Thru 90").message, "Dimmer en éventail de 0 à 90 % sur 4 cibles");
        // Dimmer de la MH 6 : canal 2 de chaque appareil (adresses 1, 15, 29, 43).
        let dimmers = |c: &Console| [4u16, 1, 3, 2].map(|f| dmx(c, 2 + 14 * (f - 1)));
        assert_eq!(dimmers(&c), [0, 76, 153, 230]);
        // Aller-retour sur le pan, du sélecteur Attribute.
        run(&mut c, "Fixture 1 Thru 3");
        run(&mut c, r#"Attribute "Pan" At 0 Thru 100 Thru 0"#);
        // Pan de la MH 6 : canal 10 (poids fort).
        let pans = [1u16, 2, 3].map(|f| dmx(&c, 10 + 14 * (f - 1)));
        assert_eq!(pans, [0, 255, 0]);
        assert!(c.execute("GrandMaster At 0 Thru 100").is_err());
    }

    /// `Delay 0 Thru 1` étale les délais dans l'ordre de sélection, sur le dimmer seul quand
    /// une valeur est tapée sur la ligne ; Store les écrit dans la cue, At Cue les reprend.
    #[test]
    fn programmer_times_spread_and_are_stored_in_the_cue() {
        let mut c = console();
        run(&mut c, "Fixture 3 + 1 + 2");
        let message = run(&mut c, "At 100 Delay 0 Thru 1").message;
        assert!(message.starts_with("Dimmer à 100 % sur 3 cibles ; Temps sur 3 cibles : délai de 0 à 1 s"), "{message}");
        assert!(message.contains("Prog Time pour les jouer en direct"), "{message}");
        assert_eq!(dmx(&c, 2), 255, "sans Prog Time, la valeur part tout de suite");
        let dimmer = |f| ParamKey { fixture: FixtureId(f), parameter: 1 };
        let delay = |c: &Console, f| c.programmer_times().get(&dimmer(f)).and_then(|t| t.delay);
        assert_eq!([3, 1, 2].map(|f| delay(&c, f)), [Some(0.0), Some(0.5), Some(1.0)]);
        assert_eq!(c.programmer_times().len(), 3, "le dimmer seulement");
        // Sans valeur sur la ligne : tous les paramètres de la sélection.
        run(&mut c, "Fixture 4 Fade 3");
        let mh6 = c.show.patch.get(FixtureId(4)).unwrap().mode().parameters.len();
        assert_eq!(c.programmer_times().keys().filter(|k| k.fixture == FixtureId(4)).count(), mh6);

        run(&mut c, "Store Cue 1");
        let cue = &c.show.sequences[&1].cues[&CueNumber::whole(1)];
        let stored = |f: u32| cue.param_times.get(&FixtureId(f)).and_then(|p| p.get("Dimmer")).and_then(|t| t.delay);
        assert_eq!([3, 1, 2].map(stored), [Some(0.0), Some(0.5), Some(1.0)]);
        assert!(!cue.param_times.contains_key(&FixtureId(4)), "la fixture 4 n'a aucune valeur : ses temps ne sont pas écrits");

        run(&mut c, "ClearAll");
        assert!(c.programmer_times().is_empty(), "Clear vide aussi les temps");
        run(&mut c, "At Cue 1");
        assert_eq!(delay(&c, 1), Some(0.5), "At Cue reprend les temps de la cue");
    }

    /// Prog Time : les valeurs partent à leur temps propre, sinon à celui de Prog Time, et
    /// Clear ramène le programmer en fondu.
    #[test]
    fn prog_time_fades_the_programmer_live() {
        let mut c = console();
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        assert!(run(&mut c, "ProgTime 0.6").message.starts_with("Prog Time allumé : le programmer change en 0.6 s"));
        run(&mut c, "Fixture 1 + 2 At 100 Delay 0 Thru 0.4");
        wait(250);
        let (one, two) = (dmx(&c, 2), dmx(&c, 16));
        assert!((40..230).contains(&one), "fixture 1 en plein fondu : {one}");
        assert_eq!(two, 0, "fixture 2 encore dans son délai");
        wait(900);
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (255, 255));
        run(&mut c, "Clear");
        run(&mut c, "Clear");
        wait(100);
        let one = dmx(&c, 2);
        assert!((40..250).contains(&one), "Clear en fondu : {one}");
        wait(1000);
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (0, 0));
        assert_eq!(run(&mut c, "ProgTime").message, "Prog Time éteint : le programmer change tout de suite");
        run(&mut c, "Fixture 1 At 50");
        assert_eq!(dmx(&c, 2), 128, "hors Prog Time, tout de suite");
    }

    /// Pas d'un effet : un preset (référence vivante) et des valeurs, pour chaque fixture.
    #[test]
    fn effect_steps_resolve_presets_per_fixture() {
        let mut c = console();
        run(&mut c, "Fixture 1 Thru 2 At 30");
        run(&mut c, "Store Preset 1.1");
        run(&mut c, "Effect 1");
        let effect = &mut c.programmer_effects_mut()[0];
        effect.lines.clear();
        effect.steps = vec![folie_show::Step::Preset(FeatureGroup::Dimmer, 1), folie_show::Step::Values(vec![(Attribute::Dimmer, 100.0)])];
        c.effects_changed();
        let played = crate::effects::instance(&c.programmer_effects()[0], 1, &c.show.patch, &c.show.presets);
        let line = played.lines.last().expect("ligne des pas");
        let dimmers: Vec<_> = line.params.iter().zip(&line.steps).filter(|((k, _), _)| k.parameter == 1).collect();
        assert_eq!(dimmers.len(), 2, "le dimmer de chaque fixture");
        let thirty = (0.3 * u16::MAX as f32).round() as u16;
        assert!(dimmers.iter().all(|(_, steps)| steps[0].is_some_and(|v| v.abs_diff(thirty) <= 1) && steps[1] == Some(u16::MAX)));
        // Le preset change : l'effet suit.
        run(&mut c, "Fixture 1 Thru 2 At 60");
        run(&mut c, "Store Preset 1.1");
        let played = crate::effects::instance(&c.programmer_effects()[0], 1, &c.show.patch, &c.show.presets);
        let first = played.lines.last().unwrap().steps[0][0].unwrap_or(0);
        assert!(first > thirty + 1000, "le pas suit le preset modifié ({first})");
    }

    /// Preset en éventail : celui de la sélection, réétalé sur une autre sélection.
    #[test]
    fn fan_presets_spread_over_any_selection() {
        let mut c = console();
        let dimmers = |c: &Console| [1u16, 2, 3, 4].map(|f| dmx(c, 2 + 14 * (f - 1)));
        assert!(c.execute("Fixture 1 At 50").is_ok());
        assert!(c.execute("Store Preset 1.5 Fan").is_err(), "une seule fixture");
        run(&mut c, "Fixture 1 Thru 3 At 0 Thru 100 Thru 0");
        let message = run(&mut c, r#"Store Preset 1.5 Fan "Pic""#).message;
        assert_eq!(message, "Preset 1.5 « Pic » enregistré en éventail (3 points)");
        let preset = &c.show.presets[&(FeatureGroup::Dimmer, 5)];
        assert_eq!(preset.fan[&Attribute::Dimmer.key()], [0.0, 100.0, 0.0]);
        // Sur quatre fixtures : les points sont réétalés.
        run(&mut c, "ClearAll");
        run(&mut c, "Fixture 1 Thru 4");
        let message = run(&mut c, "Preset 1.5").message;
        assert_eq!(message, "Preset 1.5 « Pic » étalé en éventail sur 4 cibles");
        assert_eq!(dimmers(&c), [0, 170, 170, 0]);
        assert!(c.origins.is_empty(), "des valeurs fixes, sans lien avec le preset");
        // Wings 2 : le pic dans chaque aile.
        run(&mut c, "Wings 2");
        run(&mut c, "Preset 1.5");
        assert_eq!(dimmers(&c), [0, 0, 0, 0], "deux ailes de deux : les bords de chaque aile");
        run(&mut c, "Wings Off");
        // Enregistré dans le show.
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../library"));
        let library = Library::load_dir(root).0;
        let loaded = folie_show::from_json(&folie_show::to_json(&c.show), &library).unwrap();
        assert_eq!(loaded.show.presets[&(FeatureGroup::Dimmer, 5)].fan, c.show.presets[&(FeatureGroup::Dimmer, 5)].fan);
    }

    /// `Step` remplit le dernier effet du programmer, pas après pas.
    #[test]
    fn step_commands_build_a_path() {
        let mut c = console();
        assert!(c.execute("Step").is_err(), "aucun effet");
        run(&mut c, "Fixture 1 Thru 2");
        assert_eq!(run(&mut c, "Effect 9").message, "Effet « Parcours » sur 2 cible(s)");
        run(&mut c, "At 10");
        assert_eq!(run(&mut c, "Step").message, "Pas 1 de « Parcours » : les valeurs du programmer");
        run(&mut c, "At 90");
        run(&mut c, "Step");
        let steps = &c.programmer_effects()[0].steps;
        let dimmer = |i: usize| match &steps[i] {
            folie_show::Step::Values(v) => v.iter().find(|(a, _)| *a == Attribute::Dimmer).map(|(_, v)| v.round()),
            _ => None,
        };
        assert_eq!((dimmer(0), dimmer(1)), (Some(10.0), Some(90.0)));
        assert!(c.programmer_effects()[0].curve, "Parcours glisse en courbe");
        assert!(c.execute("Step Preset 4.9").is_err(), "preset absent");
        assert!(c.execute("Step Delete 3").is_err());
        assert_eq!(run(&mut c, "Step Transition 40").message, "« Parcours » : transition 40 %");
        assert_eq!(run(&mut c, "Step Delete 1").message, "Pas 1 retiré de « Parcours »");
        assert_eq!(run(&mut c, "Step Off").message, "« Parcours » : plus aucun pas");
        assert!(c.programmer_effects()[0].steps.is_empty());
    }

    /// Fan et Wings changent la répartition des éventails de valeurs et de temps.
    #[test]
    fn fan_and_wings_shape_value_and_time_spreads() {
        let mut c = console();
        let dimmers = |c: &Console| [1u16, 2, 3, 4].map(|f| dmx(c, 2 + 14 * (f - 1)));
        assert_eq!(run(&mut c, "Wings 2").message, "Éventails : linéaire, 2 ailes");
        let message = run(&mut c, "Fixture 1 Thru 4 At 0 Thru 100").message;
        assert_eq!(message, "Dimmer en éventail de 0 à 100 % (linéaire, 2 ailes) sur 4 cibles");
        assert_eq!(dimmers(&c), [0, 255, 255, 0], "deux ailes en miroir");
        run(&mut c, "Wings Off");
        run(&mut c, "Fan 4");
        run(&mut c, "At 0 Thru 90");
        assert_eq!(dimmers(&c), [0, 153, 153, 0], "vers le centre : le milieu au bout de la plage");
        run(&mut c, "Fan 3");
        run(&mut c, "At 100 Delay 0 Thru 1");
        let delay = |f| c.programmer_times()[&ParamKey { fixture: FixtureId(f), parameter: 1 }].delay.unwrap();
        let delays = [1, 2, 3, 4].map(|f| (delay(f) * 100.0).round() / 100.0);
        assert_eq!(delays, [1.0, 0.33, 0.33, 1.0], "depuis le centre : le milieu part le premier");
        assert_eq!(run(&mut c, "Fan Off").message, "Éventails : linéaire");
        // Un effet lancé prend Fan et Wings ; au réglage de départ, il garde les siens.
        run(&mut c, "Wings 2");
        let message = run(&mut c, "Effect 2").message;
        assert!(message.ends_with("(linéaire, 2 ailes)"), "{message}");
        assert_eq!((c.effects[0].fan, c.effects[0].wings), (spreading::Shape::Linear, 2));
        run(&mut c, "Wings Off");
        run(&mut c, "Effect 3");
        assert_eq!(c.effects[1].wings, 1);
    }

    #[test]
    fn mounting_is_applied_at_the_output_only() {
        let mut c = console();
        run(&mut c, r#"Fixture 1 Attribute "Pan" At 25"#);
        let pan = || ParamKey { fixture: FixtureId(1), parameter: 8 };
        let before = c.programmer().get(&pan()).copied();
        assert_eq!(before, Some(0x4000));
        c.set_orientation(&[FixtureId(1)], Orientation { invert_pan: true, ..Default::default() }).unwrap();
        assert_eq!(dmx(&c, 10), 191, "pan inversé à la sortie : 75 %");
        assert_eq!(c.programmer().get(&pan()).copied(), before, "le programmer garde 25 %");
        assert!(c.set_orientation(&[FixtureId(99)], Orientation::default()).is_err());
        let seen = settled(&c).values.clone();
        assert_eq!(seen.get(&pan()), Some(&0x4000), "la console voit toujours 25 % : {seen:?}");
        run(&mut c, "Clear");
        run(&mut c, r#"Fixture 1 Attribute "Pan" At + 10"#);
        assert_eq!(dmx(&c, 10), 166, "+ 10 depuis 25 % (et non depuis 75 %), inversé : 65 %");
    }

    #[test]
    fn park_holds_the_output_until_unparked() {
        let mut c = console();
        run(&mut c, "Fixture 1 At 80");
        assert!(c.execute("Unpark All").is_err(), "rien n'est parqué");
        let outcome = run(&mut c, "Fixture 1 Park");
        assert!(outcome.show_changed);
        assert_eq!(c.parked(FixtureId(1)).map(|p| p["Dimmer"]), Some(52_428));
        run(&mut c, "Fixture 1 At 10");
        assert_eq!(dmx(&c, 2), 204, "parquée à 80 %");
        assert!(c.execute("Fixture 2 Unpark").is_err(), "la 2 n'est pas parquée");
        run(&mut c, "Fixture 1 Unpark");
        assert_eq!(dmx(&c, 2), 25, "libérée : le programmer (10 %) revient");
        run(&mut c, "Park Fixture 1 + 2");
        run(&mut c, "Unpark All");
        assert!(c.show.parked.is_empty());
    }

    #[test]
    fn pause_and_speed_masters_from_the_command_line() {
        let mut c = console();
        assert!(c.execute("Pause").is_err(), "pas de séquence");
        run(&mut c, "Fixture 1 At 0");
        run(&mut c, "Store Cue 1");
        run(&mut c, "Fixture 1 At 100");
        run(&mut c, "Store Cue 2 Fade 1");
        run(&mut c, "ClearAll");
        assert!(c.execute("Pause").is_err(), "executor éteint");
        run(&mut c, "Go");
        run(&mut c, "Go");
        std::thread::sleep(Duration::from_millis(300));
        assert!(run(&mut c, "Pause").message.contains("en pause"));
        let frozen = dmx(&c, 2);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(dmx(&c, 2), frozen, "figé : {frozen}");
        assert!(frozen > 20 && frozen < 240, "en plein fondu : {frozen}");
        assert!(run(&mut c, "Pause").message.contains("relancé"));
        std::thread::sleep(Duration::from_millis(1100));
        assert_eq!(dmx(&c, 2), 255);

        let outcome = run(&mut c, "Speed 2 At 96");
        assert!(outcome.show_changed);
        assert_eq!((c.speed_master(2), c.speed_master(1), c.speed_master(5)), (Some(96.0), Some(120.0), None));
    }

    #[test]
    fn relative_circle_turns_around_the_current_position() {
        let mut c = console();
        run(&mut c, r#"Fixture 1 Attribute "Pan" At 50"#);
        run(&mut c, r#"Attribute "Tilt" At 20"#);
        run(&mut c, "Tempo 600"); // un cycle de 4 temps en 0,4 s
        run(&mut c, "Effect 4"); // Cercle, relatif : ±10 % autour de la position
        // MH 6 : Pan sur les canaux 10-11, Tilt sur 12-13.
        let samples: Vec<(u8, u8)> = (0..8).map(|_| (dmx(&c, 10), dmx(&c, 12))).collect();
        let (pans, tilts): (Vec<u8>, Vec<u8>) = samples.into_iter().unzip();
        assert!(pans.iter().all(|p| (100..=155).contains(p)), "pan autour de 50 % (128) : {pans:?}");
        assert!(tilts.iter().all(|t| (25..=78).contains(t)), "tilt autour de 20 % (51) : {tilts:?}");
        assert!(pans.iter().max() != pans.iter().min(), "le pan bouge : {pans:?}");
    }

    #[test]
    fn sparkle_differs_from_one_fixture_to_the_next() {
        let mut c = console();
        run(&mut c, "Fixture 1 Thru 4");
        run(&mut c, "Effect 7"); // Scintillement : dimmer aléatoire entre 40 et 100 %
        // Dimmer des MH 6 : canal 2 de chaque fixture (adresses 1, 15, 29, 43).
        let levels: Vec<u8> = [2, 16, 30, 44].iter().map(|ch| dmx(&c, *ch)).collect();
        assert!(levels.iter().all(|v| (100..=255).contains(v)), "entre 40 et 100 % : {levels:?}");
        let mut distinct = levels.clone();
        distinct.sort_unstable();
        distinct.dedup();
        assert!(distinct.len() > 1, "chaque projecteur tire sa valeur : {levels:?}");
    }

    #[test]
    fn one_effect_stops_in_a_cue_the_others_go_on() {
        let mut c = console();
        let cue = |n: u32| folie_show::CueNumber::whole(n);
        run(&mut c, "Fixture 1 Thru 4 At 50");
        run(&mut c, "Effect 3"); // Vague
        run(&mut c, "Effect 4"); // Cercle
        run(&mut c, "Store Cue 1 Fade 0");
        run(&mut c, "ClearAll");
        for n in [2, 3] {
            run(&mut c, "Fixture 1 At 80");
            run(&mut c, &format!("Store Cue {n} Fade 0"));
            run(&mut c, "ClearAll");
        }
        let names = |c: &Console, n: u32| c.cue_effects(cue(n)).unwrap().into_iter().map(|e| (e.name, e.here, e.stopped)).collect::<Vec<_>>();
        assert_eq!(names(&c, 1), [("Vague".to_string(), true, false), ("Cercle".to_string(), true, false)]);
        assert_eq!(names(&c, 2), [("Vague".to_string(), false, false), ("Cercle".to_string(), false, false)]);

        // Le Cercle s'arrête dans la cue 2 ; la Vague continue, avec le même identifiant.
        assert_eq!(c.set_effect_stopped(cue(2), cue(1), 1, true).unwrap().message, "Cue 2 : effet « Cercle » arrêté");
        let played = crate::cues::playback_data(&c.show);
        let ids = |cue: usize| played[&1][cue].effects.iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(1).len(), 1);
        assert_eq!(ids(1)[0], ids(0)[0], "la Vague garde sa phase");
        assert_eq!(ids(2), ids(1), "l'arrêt se suit dans la cue 3");
        assert_eq!(names(&c, 2)[1], ("Cercle".to_string(), false, true));
        assert!(c.set_effect_stopped(cue(1), cue(1), 0, true).is_err(), "un effet lancé ici ne se suit pas");

        c.set_effect_stopped(cue(2), cue(1), 1, false).unwrap();
        assert_eq!(crate::cues::playback_data(&c.show)[&1][1].effects.len(), 2, "repris");
    }

    #[test]
    fn a_stopped_effect_fades_out() {
        let mut c = console();
        run(&mut c, "Fixture 1 At 0");
        run(&mut c, "Effect 1"); // Sinus dimmer, figé à 100 % pour le test
        {
            let effect = &mut c.programmer_effects_mut()[0];
            effect.rate = folie_show::EffectRate::Hz(0.0);
            effect.lines[0].low = 100.0;
            effect.fade_out = 1.0;
        }
        c.effects_changed();
        assert_eq!(dmx(&c, 2), 255);
        c.remove_effect(0);
        let fading = dmx(&c, 2);
        assert!((100..255).contains(&fading), "l'effet s'efface au lieu de couper : {fading}");
        std::thread::sleep(Duration::from_millis(1100));
        assert_eq!(dmx(&c, 2), 0, "effacé : le dimmer revient au programmer (0)");
    }

    #[test]
    fn my_effects_pool() {
        let mut c = console();
        run(&mut c, "Fixture 1 Thru 2");
        run(&mut c, "Effect 4");
        c.programmer_effects_mut()[0].spread = 180.0;
        let stored = c.store_effect_in_pool(0).unwrap();
        assert_eq!(stored.message, "Effet « Cercle » enregistré dans Mes effets (1)");
        assert!(stored.show_changed);
        assert!(c.show.effect_pool[&1].targets.is_empty(), "sans cibles");
        c.rename_pool_effect(1, "Ballet".into()).unwrap();
        run(&mut c, "ClearAll");

        run(&mut c, "Fixture 3 Thru 4");
        assert_eq!(c.apply_pool_effect(1).unwrap().message, "Effet « Ballet » sur 2 cible(s)");
        let effect = &c.programmer_effects()[0];
        assert_eq!((effect.spread, effect.targets.len()), (180.0, 2), "réglages gardés, nouvelles cibles");
        c.store_effect_in_pool(0).unwrap();
        assert!(c.show.effect_pool.contains_key(&2), "case suivante");
        c.delete_pool_effect(1).unwrap();
        assert!(c.apply_pool_effect(1).is_err());
    }

    /// `Cue 2 Follow`, `Cue 3 Wait 0.2` : les cues s'enchaînent seules après le Go, la
    /// commande « Au départ » de la cue en Follow est jouée, et le show garde le réglage.
    #[test]
    fn follow_and_wait_from_the_command_line() {
        use folie_show::CueTrigger;
        let mut c = console();
        for (cue, level) in [(1, 20), (2, 40), (3, 60)] {
            run(&mut c, &format!("Fixture 1 At {level}"));
            run(&mut c, &format!("Store Cue {cue} Fade 0"));
        }
        run(&mut c, "ClearAll");
        assert!(run(&mut c, "Cue 2 Follow").message.contains("Follow"));
        run(&mut c, "Cue 3 Wait 0.2");
        assert!(c.execute("Cue 9 Follow").is_err(), "cue absente");
        assert!(c.execute("Cue 2").is_err());
        let cues = &c.show.sequences[&1].cues;
        assert_eq!(cues[&CueNumber::whole(2)].trigger, CueTrigger::Follow);
        assert_eq!(cues[&CueNumber::whole(3)].trigger, CueTrigger::Wait(0.2));
        c.set_cue_command(CueNumber::whole(2), "Tempo 90").unwrap();

        run(&mut c, "Go");
        let snapshot = settled(&c);
        assert_eq!(snapshot.executors[&1].cue, Some(1), "la cue 2 suit la 1 sans attendre");
        let results = c.tick_cue_commands(&snapshot);
        assert!(results.iter().any(|r| r.as_ref().is_ok_and(|o| o.message.contains("90"))), "{results:?}");
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(settled(&c).executors[&1].cue, Some(2), "la cue 3, 0,2 s plus tard");
        run(&mut c, "Cue 3 Go");
        assert_eq!(c.show.sequences[&1].cues[&CueNumber::whole(3)].trigger, CueTrigger::Go);
    }

    /// `GrandMaster At 50` baisse la sortie des dimmers, pas le programmer lui-même ;
    /// `At + 20` part de la valeur en cours ; Full le remet.
    #[test]
    fn grand_master_from_the_command_line() {
        let mut c = console();
        run(&mut c, "Fixture 1 At 100");
        assert_eq!(dmx(&c, 2), 255);
        assert_eq!(run(&mut c, "GrandMaster At 50").message, "Grand Master à 50 %");
        assert_eq!(dmx(&c, 2), 128);
        assert_eq!(dmx(&c, 1), 12, "le shutter n'est pas une intensité");
        assert_eq!(c.programmer().values().next(), Some(&0xFFFF), "le programmer garde 100 %");
        run(&mut c, "GrandMaster At + 20");
        assert!((settled(&c).grand_master - 0.7).abs() < 1e-4);
        run(&mut c, "GrandMaster At Full");
        assert_eq!(dmx(&c, 2), 255);
    }
}
