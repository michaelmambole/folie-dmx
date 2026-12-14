//! Moteur temps réel de Folie-DMX.
//!
//! Le moteur tourne dans son propre thread à fréquence fixe. Il ne partage
//! rien de mutable avec l'interface : il reçoit des [`Command`] par un canal
//! et publie un [`Snapshot`] en lecture seule à chaque trame. Une interface
//! lente ou bloquée ne peut donc jamais retarder la sortie DMX.

mod effects;

/// Couche des effets du programmer (les executors utilisent leur numéro).
const PROGRAMMER_LAYER: u64 = u64::MAX;
mod playback;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use folie_dmx::{CHANNELS_PER_UNIVERSE, DmxOutput, Universe};
use folie_fixture::{Attribute, ParamKey, Patch};

pub use effects::{EffectInstance, EffectLine, Rate, Waveform};
pub use playback::{
    ChaserDirection, ChaserOptions, CueState, CueTrigger, EXTRA_FADERS, ExecutorStatus, FaderMode, PlaybackOptions, Restart, Sequences,
};
use effects::Phases;
use playback::{Playback, Timing, Transition};

/// Fréquence par défaut : une trame DMX complète de 512 canaux dure environ
/// 22,7 ms, soit ~44 trames par seconde au maximum.
pub const DEFAULT_RATE_HZ: f64 = 44.0;

/// Nombre maximal d'univers du moteur. Il en ajoute à la demande (patch, sorties),
/// jusqu'à cette limite.
pub const MAX_UNIVERSES: usize = 64;

/// Canaux DMX forcés à la main (mode trad), par univers. `None` = non forcé.
pub type ChannelOverrides = Box<[Option<u8>; CHANNELS_PER_UNIVERSE]>;

fn no_overrides() -> ChannelOverrides {
    Box::new([None; CHANNELS_PER_UNIVERSE])
}

#[derive(Debug)]
pub enum Command {
    /// Force un canal DMX, par-dessus les fixtures.
    /// `universe` est en base 0, `channel` en base 1.
    SetChannel { universe: usize, channel: u16, value: u8 },
    /// Rend un canal forcé à son fonctionnement normal.
    ReleaseChannel { universe: usize, channel: u16 },
    /// Rend tous les canaux forcés, de tous les univers.
    ReleaseAllChannels,
    /// Valeur 16 bits d'un paramètre de fixture.
    SetAttribute { key: ParamKey, value: u16 },
    /// Rend un paramètre à sa valeur par défaut.
    ReleaseAttribute(ParamKey),
    /// Prog Time : le paramètre glisse de ce qui sort vers `value` (ou, sans valeur, vers ce
    /// qui est sous le programmer) en `fade` secondes, après `delay` secondes.
    FadeAttribute { key: ParamKey, value: Option<u16>, fade: f32, delay: f32 },
    /// Park : ces paramètres sortent à cette valeur quoi qu'il arrive (programmer,
    /// executors, Grand Master) ; seul le Blackout les coupe. Remplace la liste précédente.
    SetParked(HashMap<ParamKey, u16>),
    /// Remplace le patch. Les valeurs des fixtures disparues sont oubliées.
    SetPatch(Arc<Patch>),
    /// Rejoue des valeurs du programmer depuis ce qui est dessous (executors, sinon valeur
    /// par défaut) : (paramètre, valeur, fondu, délai). Pour essayer des temps.
    ReplayAttributes(Vec<(ParamKey, u16, f32, f32)>),
    /// Oublie toutes les valeurs saisies : les fixtures reviennent à leurs valeurs par défaut.
    ClearProgrammer,
    /// Clear en Prog Time : chaque paramètre listé revient en fondu (fondu, délai) à ce qui
    /// est sous le programmer ; les autres tout de suite.
    ClearProgrammerTimed(HashMap<ParamKey, (f32, f32)>),
    Blackout(bool),
    /// Highlight : valeurs posées par-dessus tout (programmer compris), jamais enregistrées.
    /// Vide : plus de highlight.
    SetHighlight(HashMap<ParamKey, u16>),
    /// Grand Master, de 0 à 1 : multiplie toutes les intensités (programmer compris).
    /// Le Blackout coupe par-dessus.
    SetGrandMaster(f32),
    /// Remplace les séquences jouées par les executors (après toute modification du show).
    SetSequences(Arc<Sequences>),
    /// Cue suivante de l'executor.
    Go(u32),
    /// Cue précédente de l'executor.
    Back(u32),
    /// Va directement à une cue, par son index dans la séquence.
    Goto { executor: u32, cue: usize },
    /// Éteint l'executor.
    Off(u32),
    /// Niveau du fader de l'executor, de 0 à 1 (intensité seulement).
    SetFader { executor: u32, level: f32 },
    /// Niveau d'un fader en plus du principal (`index` dans l'ordre des options), de 0 à 1.
    SetExtraFader { executor: u32, index: usize, level: f32 },
    /// Touche Flash enfoncée (allume tout de suite, à fond) ou relâchée (éteint).
    Flash { executor: u32, pressed: bool },
    /// Allume l'executor s'il est éteint, l'éteint sinon.
    Toggle(u32),
    /// Comme Flash, et les autres executors (sauf protégés du Swop) s'éteignent tant que la touche est maintenue.
    Swop { executor: u32, pressed: bool },
    /// Go sur l'executor, et Off sur tous les autres, sauf ceux protégés du Kill.
    Kill(u32),
    /// L'executor reprend la main sur ce qu'il tient, au temps de sa cue en cours.
    Assert(u32),
    /// Options de fonctionnement de chaque executor (remplace les précédentes).
    SetExecutorOptions(HashMap<u32, PlaybackOptions>),
    /// Éteint tous les executors, sauf ceux qui sont protégés.
    OffAll,
    /// Effets qui tournent dans le programmer (remplace les précédents).
    SetProgrammerEffects(Vec<EffectInstance>),
    /// Tempo pour les effets calés sur le temps, en battements par minute.
    SetTempo(f32),
    /// Tempos des masters de vitesse, en BPM, que les executors peuvent suivre.
    SetSpeedMasters(Vec<f32>),
    /// Met en pause l'executor (fondus, attentes, chenillard, effets figés), ou le relance.
    Pause(u32),
    /// Remplace toutes les sorties, sans interrompre le moteur.
    SetOutputs(Vec<OutputBinding>),
    /// Envoie une dernière trame puis arrête le moteur.
    Shutdown,
}

/// Une sortie rattachée à un univers du moteur.
pub struct OutputBinding {
    pub universe: usize,
    pub output: Box<dyn DmxOutput>,
    /// Mode invité, pour une fusion HTP avec une autre console : seuls les canaux que
    /// Folie pilote partent avec leur valeur, tous les autres à 0 (voir [`Snapshot::guest_output`]).
    pub guest: bool,
}

impl std::fmt::Debug for OutputBinding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutputBinding")
            .field("universe", &self.universe)
            .field("output", &self.output.name())
            .field("guest", &self.guest)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub universes: usize,
    pub rate_hz: f64,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self { universes: 1, rate_hz: DEFAULT_RATE_HZ }
    }
}

/// État publié par le moteur après chaque trame.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub frame: u64,
    pub blackout: bool,
    /// Grand Master, de 0 à 1 (1 : les intensités sortent telles quelles).
    pub grand_master: f32,
    /// Paramètres tenus par le highlight.
    pub highlight: HashMap<ParamKey, u16>,
    pub patch: Arc<Patch>,
    /// Valeurs saisies sur les fixtures. Ce qui n'y figure pas reste à sa valeur par défaut.
    pub attributes: HashMap<ParamKey, u16>,
    pub channel_overrides: Vec<ChannelOverrides>,
    /// Valeurs réellement envoyées (blackout compris).
    pub output: Vec<Universe>,
    /// Ce que reçoivent les sorties en mode invité : seulement les canaux que Folie pilote
    /// (programmer et ses effets, executors allumés, canaux forcés), 0 ailleurs.
    /// Vide tant qu'aucune sortie n'est invitée.
    pub guest_output: Vec<Universe>,
    pub output_errors: u64,
    /// Trames émises en retard sur leur échéance.
    pub late_frames: u64,
    /// Nom de chaque sortie active.
    pub output_names: Vec<String>,
    /// Sorties débranchées, en attente de reconnexion.
    pub output_offline: Vec<String>,
    /// Executors qui ont une séquence, et ce qu'ils jouent.
    pub executors: BTreeMap<u32, ExecutorStatus>,
    pub tempo: f32,
    /// Paramètres parqués et leur valeur.
    pub parked: HashMap<ParamKey, u16>,
    /// Valeurs logiques qui sortent (avant le montage des lyres), Grand Master et Park
    /// compris ; un paramètre absent est à sa valeur par défaut.
    pub values: HashMap<ParamKey, u16>,
    /// Effets en cours, programmer et executors confondus.
    pub running_effects: usize,
    /// Valeurs tenues par les executors (avant le programmer) : permet de dire
    /// d'où vient ce qui sort.
    pub stage: HashMap<ParamKey, u16>,
    /// Pour chaque valeur de `stage`, l'executor qui la tient.
    pub stage_sources: HashMap<ParamKey, u32>,
}

/// Point d'accès au moteur depuis l'interface.
pub struct EngineHandle {
    tx: Sender<Command>,
    snapshot: Arc<Mutex<Snapshot>>,
    thread: Option<JoinHandle<()>>,
}

impl EngineHandle {
    /// Envoi de commandes depuis un autre fil (réaction au son, au plus près du beat).
    pub fn sender(&self) -> Sender<Command> {
        self.tx.clone()
    }

    pub fn send(&self, command: Command) {
        // Le canal ne se ferme que si le moteur s'est arrêté : rien à faire de plus.
        let _ = self.tx.send(command);
    }

    pub fn set_channel(&self, universe: usize, channel: u16, value: u8) {
        self.send(Command::SetChannel { universe, channel, value });
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().unwrap().clone()
    }

    /// Arrête le moteur et attend la fin de son thread.
    pub fn shutdown(mut self) {
        self.stop();
    }

    /// Arrête le moteur. Si une sortie ne se ferme pas (pilote d'interface bloqué),
    /// on n'attend pas plus de `STOP_TIMEOUT` : l'application doit pouvoir quitter.
    fn stop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.send(Command::Shutdown);
            let deadline = Instant::now() + STOP_TIMEOUT;
            while !thread.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if thread.is_finished() {
                let _ = thread.join();
            } else {
                log::warn!("le moteur ne s'arrête pas (sortie bloquée) : abandonné");
            }
        }
    }
}

/// Attente maximale de l'arrêt du moteur.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

impl Drop for EngineHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn spawn(config: EngineConfig, outputs: Vec<OutputBinding>) -> EngineHandle {
    let (tx, rx) = crossbeam_channel::unbounded();
    let snapshot = Arc::new(Mutex::new(Snapshot::default()));
    let engine = Engine::new(config, outputs, rx, snapshot.clone());
    let thread = std::thread::Builder::new()
        .name("folie-engine".into())
        .spawn(move || engine.run())
        .expect("impossible de démarrer le thread du moteur");
    EngineHandle { tx, snapshot, thread: Some(thread) }
}

struct Engine {
    period: Duration,
    rx: Receiver<Command>,
    published: Arc<Mutex<Snapshot>>,
    outputs: Vec<OutputBinding>,
    /// Contient aussi le programmer (`attributes`, `channel_overrides`), qui deviendra
    /// une pile de couches (executors, effets…) fusionnées en HTP/LTP.
    state: Snapshot,
    sequences: Arc<Sequences>,
    playbacks: BTreeMap<u32, Playback>,
    options: HashMap<u32, PlaybackOptions>,
    /// Valeurs des executors à la trame précédente : ce qui est sur scène quand
    /// une transition démarre.
    stage: HashMap<ParamKey, u16>,
    /// Compteur de déclenchements, pour la priorité LTP.
    activations: u64,
    programmer_effects: Vec<EffectInstance>,
    /// Fondus du programmer en cours (Prog Time).
    programmer_fades: HashMap<ParamKey, ProgrammerFade>,
    /// Ce que le programmer donnait à la trame précédente : d'où part un fondu.
    programmer_out: HashMap<ParamKey, u16>,
    speed_masters: Vec<f32>,
    phases: Phases,
    last_frame: Instant,
    shutting_down: bool,
}

impl Engine {
    fn new(
        config: EngineConfig,
        outputs: Vec<OutputBinding>,
        rx: Receiver<Command>,
        published: Arc<Mutex<Snapshot>>,
    ) -> Self {
        let needed = outputs.iter().map(|b| b.universe + 1).filter(|n| *n <= MAX_UNIVERSES).max().unwrap_or(0);
        let universes = config.universes.max(needed).clamp(1, MAX_UNIVERSES);
        let outputs = valid_bindings(outputs, universes);
        let state = Snapshot {
            channel_overrides: vec![no_overrides(); universes],
            output: vec![Universe::new(); universes],
            output_names: outputs.iter().map(|b| b.output.name().to_string()).collect(),
            tempo: 120.0,
            grand_master: 1.0,
            ..Default::default()
        };
        // L'interface peut lire l'état avant la première trame : il doit déjà être complet.
        published.lock().unwrap().clone_from(&state);
        Self {
            period: Duration::from_secs_f64(1.0 / config.rate_hz),
            rx,
            published,
            outputs,
            state,
            sequences: Arc::default(),
            playbacks: BTreeMap::new(),
            options: HashMap::new(),
            stage: HashMap::new(),
            activations: 0,
            programmer_effects: Vec::new(),
            programmer_fades: HashMap::new(),
            programmer_out: HashMap::new(),
            speed_masters: Vec::new(),
            phases: Phases::default(),
            last_frame: Instant::now(),
            shutting_down: false,
        }
    }

    fn run(mut self) {
        let mut deadline = Instant::now();
        loop {
            self.drain_commands();
            self.render();
            self.emit();
            self.publish();
            if self.shutting_down {
                break;
            }

            deadline += self.period;
            let now = Instant::now();
            if now < deadline {
                std::thread::sleep(deadline - now);
            } else {
                // En retard : on repart de maintenant plutôt que d'enchaîner des trames en rafale.
                self.state.late_frames += 1;
                deadline = now;
            }
        }
    }

    fn drain_commands(&mut self) {
        while let Ok(command) = self.rx.try_recv() {
            match command {
                Command::SetChannel { universe, channel, value } => {
                    // Un univers que rien n'a encore ouvert (pas de fixture patchée) : on l'ouvre.
                    self.ensure_universes(universe + 1);
                    self.set_override(universe, channel, Some(value))
                }
                Command::ReleaseAllChannels => {
                    self.state.channel_overrides.iter_mut().for_each(|o| o.fill(None));
                }
                Command::ReleaseChannel { universe, channel } => {
                    self.set_override(universe, channel, None)
                }
                Command::SetAttribute { key, value } => {
                    let exists = self
                        .state
                        .patch
                        .get(key.fixture)
                        .is_some_and(|f| key.parameter < f.mode().parameters.len());
                    if exists {
                        self.state.attributes.insert(key, value);
                        self.programmer_fades.remove(&key);
                    } else {
                        log::warn!("paramètre ignoré : {key:?}");
                    }
                }
                Command::ReleaseAttribute(key) => {
                    self.state.attributes.remove(&key);
                    self.programmer_fades.remove(&key);
                }
                Command::FadeAttribute { key, value, fade, delay } => {
                    let exists = self
                        .state
                        .patch
                        .get(key.fixture)
                        .is_some_and(|f| key.parameter < f.mode().parameters.len());
                    if !exists {
                        log::warn!("paramètre ignoré : {key:?}");
                        continue;
                    }
                    self.start_programmer_fade(key, fade, delay);
                    match value {
                        Some(value) => self.state.attributes.insert(key, value),
                        None => self.state.attributes.remove(&key),
                    };
                }
                Command::SetParked(parked) => self.state.parked = parked,
                Command::SetPatch(patch) => {
                    let exists = |key: &ParamKey| patch.get(key.fixture).is_some_and(|f| key.parameter < f.mode().parameters.len());
                    self.state.attributes.retain(|key, _| exists(key));
                    self.programmer_fades.retain(|key, _| exists(key));
                    let needed = patch.fixtures().iter().map(|f| f.universe + 1).max().unwrap_or(0);
                    self.ensure_universes(needed);
                    self.state.patch = patch;
                }
                Command::ClearProgrammer => {
                    self.state.attributes.clear();
                    self.programmer_fades.clear();
                    self.state.channel_overrides.iter_mut().for_each(|o| o.fill(None));
                }
                Command::ReplayAttributes(replays) => {
                    for (key, value, fade, delay) in replays {
                        let exists = self.state.patch.get(key.fixture).is_some_and(|f| key.parameter < f.mode().parameters.len());
                        if !exists {
                            continue;
                        }
                        // Le fondu repart de ce qui est sous le programmer.
                        self.programmer_out.remove(&key);
                        self.start_programmer_fade(key, fade, delay);
                        self.state.attributes.insert(key, value);
                    }
                }
                Command::ClearProgrammerTimed(times) => {
                    let keys: Vec<ParamKey> = self.state.attributes.keys().copied().collect();
                    for key in keys {
                        match times.get(&key) {
                            Some(&(fade, delay)) => self.start_programmer_fade(key, fade, delay),
                            None => {
                                self.programmer_fades.remove(&key);
                            }
                        }
                    }
                    self.state.attributes.clear();
                    self.state.channel_overrides.iter_mut().for_each(|o| o.fill(None));
                }
                Command::Blackout(on) => self.state.blackout = on,
                Command::SetHighlight(values) => self.state.highlight = values,
                Command::SetGrandMaster(level) => {
                    self.state.grand_master = if level.is_finite() { level.clamp(0.0, 1.0) } else { 1.0 };
                }
                Command::SetSequences(sequences) => {
                    self.playbacks.retain(|executor, _| sequences.contains_key(executor));
                    for (executor, cues) in sequences.iter() {
                        let playback = self.playbacks.entry(*executor).or_insert_with(Playback::new);
                        playback.set_options(self.options.get(executor).copied().unwrap_or_default());
                        playback.clamp(cues.len());
                    }
                    self.sequences = sequences;
                }
                Command::Flash { executor, pressed } => self.flash(executor, pressed, false),
                Command::Swop { executor, pressed } => self.flash(executor, pressed, true),
                Command::Toggle(executor) => {
                    let on = self.playbacks.get(&executor).is_some_and(|p| p.current().is_some());
                    if on {
                        self.off(executor);
                    } else {
                        self.start(executor, false);
                    }
                }
                Command::Go(executor) => self.go(executor),
                Command::Kill(executor) => {
                    self.go(executor);
                    let others: Vec<u32> = self
                        .playbacks
                        .iter()
                        .filter(|(e, p)| **e != executor && p.current().is_some() && !p.options.kill_protect)
                        .map(|(e, _)| *e)
                        .collect();
                    for other in others {
                        self.off(other);
                    }
                }
                Command::Assert(executor) => self.assert(executor),
                Command::Back(executor) => {
                    if self.playbacks.get(&executor).is_some_and(|p| p.options.chaser.is_some() && p.current().is_some()) {
                        self.chaser_step(executor, false);
                    } else {
                        self.transition_with(
                            executor,
                            |o| o.back_time.map_or(Timing::Cue, Timing::Fixed),
                            |current, _| match current {
                                Some(c) if c > 0 => Some(Some(c - 1)),
                                _ => None,
                            },
                        );
                    }
                }
                Command::Goto { executor, cue } => {
                    if self.transition(executor, |_, len| (cue < len).then_some(Some(cue))) {
                        self.arm(executor);
                    }
                }
                Command::Off(executor) => self.off(executor),
                Command::OffAll => {
                    let executors: Vec<u32> =
                        self.playbacks.iter().filter(|(_, p)| !p.options.protected).map(|(e, _)| *e).collect();
                    for executor in executors {
                        self.off(executor);
                    }
                }
                Command::SetExecutorOptions(options) => {
                    for (executor, playback) in &mut self.playbacks {
                        playback.set_options(options.get(executor).copied().unwrap_or_default());
                    }
                    self.options = options;
                }
                Command::SetFader { executor, level } => self.set_fader(executor, None, level.clamp(0.0, 1.0)),
                Command::SetExtraFader { executor, index, level } => {
                    if index < EXTRA_FADERS {
                        self.set_fader(executor, Some(index), level.clamp(0.0, 1.0));
                    }
                }
                Command::SetProgrammerEffects(effects) => self.programmer_effects = effects,
                Command::SetTempo(bpm) => self.state.tempo = bpm.clamp(1.0, 999.0),
                Command::SetSpeedMasters(masters) => {
                    self.speed_masters = masters.into_iter().map(|b| if b.is_finite() { b.clamp(1.0, 999.0) } else { 120.0 }).collect();
                }
                Command::Pause(executor) => {
                    if let Some(playback) = self.playbacks.get_mut(&executor) {
                        playback.toggle_pause(Instant::now());
                    }
                }
                Command::SetOutputs(outputs) => {
                    let needed = outputs.iter().map(|b| b.universe + 1).filter(|n| *n <= MAX_UNIVERSES).max();
                    self.ensure_universes(needed.unwrap_or(0));
                    self.outputs = valid_bindings(outputs, self.state.output.len());
                    self.state.output_names =
                        self.outputs.iter().map(|b| b.output.name().to_string()).collect();
                    self.state.output_offline.clear();
                }
                Command::Shutdown => self.shutting_down = true,
            }
        }
    }

    /// Un fondu du programmer part de ce qui sort en ce moment pour ce paramètre.
    fn start_programmer_fade(&mut self, key: ParamKey, fade: f32, delay: f32) {
        let clean = |s: f32| if s.is_finite() { s.clamp(0.0, 3600.0) } else { 0.0 };
        let (fade, delay) = (clean(fade), clean(delay));
        if fade + delay <= 0.0 {
            self.programmer_fades.remove(&key);
            return;
        }
        let from = self
            .programmer_out
            .get(&key)
            .or_else(|| self.stage.get(&key))
            .copied()
            .unwrap_or_else(|| Self::default_value(&self.state.patch, &key));
        self.programmer_fades.insert(key, ProgrammerFade { from, start: Instant::now(), fade, delay });
    }

    /// Valeurs du programmer à cet instant, fondus compris. `under` : ce qui est dessous
    /// (executors), vers quoi revient un paramètre rendu en fondu.
    fn programmer_values(&mut self, now: Instant, under: &HashMap<ParamKey, u16>) -> HashMap<ParamKey, u16> {
        let patch = &self.state.patch;
        let mut values = HashMap::with_capacity(self.state.attributes.len() + self.programmer_fades.len());
        for (key, &target) in &self.state.attributes {
            let value = match self.programmer_fades.get(key) {
                Some(fade) => fade.value(target, now),
                None => target,
            };
            values.insert(*key, value);
        }
        for (key, fade) in &self.programmer_fades {
            if !self.state.attributes.contains_key(key) {
                let target = under.get(key).copied().unwrap_or_else(|| Self::default_value(patch, key));
                values.insert(*key, fade.value(target, now));
            }
        }
        self.programmer_fades.retain(|_, fade| fade.progress(now) < 1.0);
        self.programmer_out.clone_from(&values);
        values
    }

    fn default_value(patch: &Patch, key: &ParamKey) -> u16 {
        patch.get(key.fixture).and_then(|f| f.mode().parameters.get(key.parameter)).map_or(0, |p| p.default)
    }

    fn is_intensity(patch: &Patch, key: &ParamKey) -> bool {
        patch
            .get(key.fixture)
            .and_then(|f| f.mode().parameters.get(key.parameter))
            .is_some_and(|p| p.attribute == Attribute::Dimmer)
    }

    fn off(&mut self, executor: u32) {
        self.transition_with(executor, |o| Timing::Fixed(o.off_time), |current, _| current.map(|_| None));
    }

    /// Flash (ou Swop) : allume tout de suite, à fond, et éteint au relâchement.
    fn flash(&mut self, executor: u32, pressed: bool, swop: bool) {
        let Some(playback) = self.playbacks.get_mut(&executor) else { return };
        playback.flashing = pressed;
        playback.swopping = swop && pressed;
        match (pressed, playback.current()) {
            (true, None) => self.start(executor, true),
            (false, Some(_)) => {
                self.transition_with(executor, |_| Timing::Snap, |_, _| Some(None));
            }
            _ => {}
        }
    }

    /// Durée d'un pas de chenillard, en secondes ; `None` à l'arrêt (vitesse nulle).
    fn step_seconds(&self, playback: &Playback) -> Option<f64> {
        let chaser = playback.options.chaser?;
        let tempo = tempo_of(playback, self.state.tempo, &self.speed_masters);
        let rate = chaser.bpm.unwrap_or(tempo) as f64 / 60.0 * playback.effect_speed();
        (rate > 0.0).then(|| 1.0 / rate)
    }

    /// Temps d'un départ ou d'un Go : celui de la cue, ou le fondu entre pas d'un chenillard.
    fn go_timing(&self, executor: u32) -> Timing {
        let Some(playback) = self.playbacks.get(&executor) else { return Timing::Cue };
        match playback.options.chaser {
            Some(chaser) => Timing::Fixed(self.step_seconds(playback).map_or(0.0, |s| s as f32 * chaser.step_fade)),
            None => Timing::Cue,
        }
    }

    /// Allume un executor éteint, sur la cue que donne son mode de reprise.
    fn start(&mut self, executor: u32, snap: bool) {
        let timing = if snap { Timing::Snap } else { self.go_timing(executor) };
        let len = self.sequences.get(&executor).map_or(0, |c| c.len());
        let Some(playback) = self.playbacks.get_mut(&executor) else { return };
        let Some(cue) = playback.start_cue(len) else { return };
        playback.reset_chaser();
        if self.transition_with(executor, move |_| timing, move |_, _| Some(Some(cue))) && !snap {
            self.arm(executor);
        }
    }

    /// La cue qui vient de partir laisse partir seules les suivantes en Follow ou en Wait.
    fn arm(&mut self, executor: u32) {
        if let Some(playback) = self.playbacks.get_mut(&executor) {
            playback.armed = true;
        }
    }

    /// Lance les cues en Follow ou en Wait dont l'heure est venue. Chacune part à son
    /// heure exacte, même si la trame arrive un peu après : l'enchaînement ne dérive pas.
    fn advance_follows(&mut self, now: Instant) {
        let executors: Vec<u32> = self.playbacks.keys().copied().collect();
        for executor in executors {
            let len = self.sequences.get(&executor).map_or(0, |c| c.len());
            // Des cues à 0 s s'enchaînent dans la même trame, sans jamais boucler sans fin.
            for _ in 0..len {
                let (Some(cues), Some(playback)) = (self.sequences.get(&executor), self.playbacks.get(&executor)) else { break };
                if playback.is_paused() {
                    break;
                }
                let Some((next, at)) = playback.auto_next(cues).filter(|(_, at)| *at <= now) else { break };
                if !self.transition_at(executor, at, |_| Timing::Cue, move |_, _| Some(Some(next))) {
                    break;
                }
                self.arm(executor);
            }
        }
    }

    /// Go : allume, sinon cue suivante (pas suivant pour un chenillard).
    fn go(&mut self, executor: u32) {
        let Some(playback) = self.playbacks.get(&executor) else {
            log::warn!("executor {executor} sans séquence");
            return;
        };
        if playback.is_paused() {
            // Go relance un executor en pause, là où il s'était figé.
            if let Some(playback) = self.playbacks.get_mut(&executor) {
                playback.resume(Instant::now());
            }
        } else if playback.current().is_none() {
            self.start(executor, false);
        } else if playback.options.chaser.is_some() {
            self.chaser_step(executor, true);
        } else {
            let wrap = playback.options.wrap;
            let moved = self.transition(executor, move |current, len| match current {
                Some(c) if c + 1 < len => Some(Some(c + 1)),
                // Fin de séquence : on boucle si l'option est active, sinon on reste.
                Some(_) if wrap && len > 0 => Some(Some(0)),
                _ => None,
            });
            if moved {
                self.arm(executor);
            }
        }
    }

    /// Pas suivant (ou précédent) d'un chenillard en marche ; le pas repart de zéro.
    fn chaser_step(&mut self, executor: u32, forward: bool) {
        let timing = self.go_timing(executor);
        let len = self.sequences.get(&executor).map_or(0, |c| c.len());
        let Some(playback) = self.playbacks.get_mut(&executor) else { return };
        let Some(next) = playback.chaser_next(len, forward) else { return };
        playback.step_phase = 0.0;
        self.transition_with(executor, move |_| timing, move |_, _| Some(Some(next)));
    }

    /// Fait avancer les chenillards en marche.
    fn advance_chasers(&mut self, dt: f64) {
        let running: Vec<(u32, f64)> = self
            .playbacks
            .iter()
            .filter(|(_, p)| p.current().is_some() && !p.is_paused())
            .filter_map(|(e, p)| Some((*e, self.step_seconds(p)?)))
            .collect();
        for (executor, seconds) in running {
            let Some(playback) = self.playbacks.get_mut(&executor) else { continue };
            let phase = playback.step_phase + dt / seconds;
            playback.step_phase = phase;
            if phase >= 1.0 {
                self.chaser_step(executor, true);
                if let Some(playback) = self.playbacks.get_mut(&executor) {
                    playback.step_phase = phase.fract();
                }
            }
        }
    }

    fn assert(&mut self, executor: u32) {
        let (Some(cues), Some(playback)) = (self.sequences.get(&executor), self.playbacks.get_mut(&executor)) else { return };
        self.activations += 1;
        let (patch, stage) = (&self.state.patch, &self.stage);
        let under = |k: &ParamKey| stage.get(k).copied().unwrap_or_else(|| Self::default_value(patch, k));
        let transition = Transition { now: Instant::now(), activated: self.activations, timing: Timing::Cue };
        playback.assert(cues, transition, |k| Self::is_intensity(patch, k), under);
    }

    /// Fader principal (`extra` : `None`) ou en plus : Temp allume en sortant de 0 et éteint
    /// à 0 ; Auto start et Auto stop font de même avec le principal. En crossfade, il mène
    /// la transition vers la cue suivante.
    fn set_fader(&mut self, executor: u32, extra: Option<usize>, level: f32) {
        let Some(playback) = self.playbacks.get_mut(&executor) else { return };
        let options = playback.options;
        let (previous, mode) = match extra {
            None => (std::mem::replace(&mut playback.level, level), options.fader),
            Some(i) => {
                let Some(mode) = options.extra_faders[i] else { return };
                (std::mem::replace(&mut playback.extra_levels[i], level), mode)
            }
        };
        let on = playback.current().is_some();
        if mode == FaderMode::Crossfade {
            self.crossfade(executor, previous, level);
            return;
        }
        let temp = mode == FaderMode::Temp;
        let auto = extra.is_none();
        if (temp || auto && options.auto_start) && previous == 0.0 && level > 0.0 && !on {
            self.start(executor, false);
        } else if (temp || auto && options.auto_stop) && level == 0.0 && on {
            self.off(executor);
        }
    }

    /// Crossfade A/B : quitter une extrémité lance la transition vers la cue suivante
    /// (la première si l'executor est éteint), atteindre l'autre la termine.
    fn crossfade(&mut self, executor: u32, previous: f32, level: f32) {
        let len = self.sequences.get(&executor).map_or(0, |c| c.len());
        let Some(playback) = self.playbacks.get_mut(&executor) else { return };
        if !playback.in_manual() && level != previous {
            let target = match playback.current() {
                None => playback.start_cue(len),
                Some(c) if c + 1 < len => Some(c + 1),
                Some(_) if playback.options.wrap && len > 0 => Some(0),
                Some(_) => None,
            };
            let Some(target) = target else { return };
            let origin = if previous >= 0.5 { 1.0 } else { 0.0 };
            self.transition_with(executor, move |_| Timing::Manual(origin), move |_, _| Some(Some(target)));
        }
        if let Some(playback) = self.playbacks.get_mut(&executor) {
            playback.set_manual(level);
        }
    }

    /// `next(cue en cours, nombre de cues)` donne la cue visée, ou `None` pour ne rien faire.
    /// Vrai si une transition a démarré.
    fn transition(&mut self, executor: u32, next: impl Fn(Option<usize>, usize) -> Option<Option<usize>>) -> bool {
        self.transition_with(executor, |_| Timing::Cue, next)
    }

    fn transition_with(
        &mut self,
        executor: u32,
        timing: impl Fn(&PlaybackOptions) -> Timing,
        next: impl Fn(Option<usize>, usize) -> Option<Option<usize>>,
    ) -> bool {
        self.transition_at(executor, Instant::now(), timing, next)
    }

    /// Transition qui démarre à l'instant `at` (maintenant, ou l'heure d'un Follow).
    fn transition_at(
        &mut self,
        executor: u32,
        at: Instant,
        timing: impl Fn(&PlaybackOptions) -> Timing,
        next: impl Fn(Option<usize>, usize) -> Option<Option<usize>>,
    ) -> bool {
        let (Some(cues), Some(playback)) = (self.sequences.get(&executor), self.playbacks.get_mut(&executor)) else {
            log::warn!("executor {executor} sans séquence");
            return false;
        };
        let Some(target) = next(playback.current(), cues.len()) else { return false };
        self.activations += 1;
        let (patch, stage) = (&self.state.patch, &self.stage);
        let timing = timing(&playback.options);
        let under = |k: &ParamKey| stage.get(k).copied().unwrap_or_else(|| Self::default_value(patch, k));
        let transition = Transition { now: at, activated: self.activations, timing };
        playback.go_to(target, cues, transition, |k| Self::is_intensity(patch, k), under);
        true
    }

    /// Valeurs des executors, mélangées par priorité puis : HTP pour l'intensité
    /// (multipliée par le fader), LTP pour le reste (le dernier executor lancé gagne).
    /// Une priorité plus haute l'emporte sur un paramètre, intensité comprise.
    fn playback_values(&mut self, now: Instant, dt: f64) -> HashMap<ParamKey, u16> {
        let patch = &self.state.patch;
        let (tempo, masters, phases) = (self.state.tempo, &self.speed_masters, &mut self.phases);
        // Un Swop maintenu éteint l'intensité des autres executors, sauf les protégés.
        let swop = self.playbacks.values().any(|p| p.swopping && p.current().is_some());
        let mut order: Vec<(&u32, &mut Playback)> = self.playbacks.iter_mut().collect();
        order.sort_by_key(|(_, p)| (p.options.priority, p.activated));
        // Paramètre -> (priorité, valeur, executor qui la donne).
        let mut merged: HashMap<ParamKey, (i8, u16, u32)> = HashMap::new();
        // Executors en Ooo qui tiennent quelque chose : ceux qui ne donnent plus rien s'éteignent.
        let mut ooo = Vec::new();
        for (executor, playback) in order {
            let Some(cues) = self.sequences.get(executor) else { continue };
            // Sous cet executor : ce que les précédents (priorité plus basse) ont déjà mis.
            let under = |k: &ParamKey| merged.get(k).map_or_else(|| Self::default_value(patch, k), |(_, v, _)| *v);
            // En pause, le temps de l'executor est figé.
            let clock = playback.clock(now);
            let mut values = playback.values(cues, clock, |k| Self::is_intensity(patch, k), under);
            // Les effets de la cue en cours passent devant ses valeurs fixes. Même sans cue,
            // la couche avance : les effets qui viennent de s'arrêter s'y effacent.
            let effects = playback.current().and_then(|c| cues.get(c)).map_or(&[][..], |cue| &cue.effects[..]);
            let mut animated = HashMap::new();
            let (dt, bpm) = (if playback.is_paused() { 0.0 } else { dt }, tempo_of(playback, tempo, masters));
            for (effect, phase, size) in phases.layer(*executor as u64, effects, dt * playback.effect_speed(), dt, bpm) {
                // Un effet relatif tourne autour de la valeur de la cue, sinon de ce qui est dessous.
                animated.extend(effect.values(phase, size, |k| values.get(k).copied().unwrap_or_else(|| under(k))));
            }
            values.extend(animated);
            let priority = playback.options.priority;
            let swopped = swop && !playback.swopping && !playback.options.swop_protect;
            let level = if swopped { 0.0 } else { playback.intensity_level() };
            // « Le fader mène tout » : couleur, position… glissent depuis ce qui est dessous.
            // Le Swop des autres n'y touche pas : il ne coupe que l'intensité.
            let carry = if playback.options.fade_all { playback.intensity_level() } else { 1.0 };
            if playback.options.ooo && playback.current().is_some() && !values.is_empty() {
                ooo.push(*executor);
            }
            for (key, value) in values {
                if Self::is_intensity(patch, &key) {
                    // HTP : la plus haute gagne ; à égalité, le dernier lancé la reprend.
                    let scaled = (value as f32 * level).round() as u16;
                    let slot = merged.entry(key).or_insert((priority, 0, *executor));
                    if priority > slot.0 || scaled >= slot.1 {
                        *slot = (priority, scaled, *executor);
                    }
                } else if carry >= 1.0 {
                    // Ordre croissant de priorité puis de déclenchement : le dernier écrit gagne.
                    merged.insert(key, (priority, value, *executor));
                } else {
                    // Même à 0, l'executor garde la main sur le paramètre (Ooo ne l'éteint pas).
                    let below = merged.get(&key).map_or_else(|| Self::default_value(patch, &key), |(_, v, _)| *v);
                    let value = (below as f32 + (value as f32 - below as f32) * carry).round() as u16;
                    merged.insert(key, (priority, value, *executor));
                }
            }
            playback.settle(clock);
        }
        let owners: HashSet<u32> = merged.values().map(|(_, _, e)| *e).collect();
        self.state.stage_sources.clear();
        self.state.stage_sources.extend(merged.iter().map(|(k, (_, _, e))| (*k, *e)));
        let values: HashMap<ParamKey, u16> = merged.into_iter().map(|(k, (_, v, _))| (k, v)).collect();
        self.stage.clone_from(&values);
        self.state.stage.clone_from(&values);
        if !swop {
            for executor in ooo.into_iter().filter(|e| !owners.contains(e)) {
                self.off(executor);
            }
        }
        values
    }

    /// Ajoute des univers vides jusqu'à en avoir `count` (au plus [`MAX_UNIVERSES`]).
    /// On n'en retire jamais : les canaux forcés d'un univers restent forcés.
    fn ensure_universes(&mut self, count: usize) {
        let count = count.min(MAX_UNIVERSES);
        if self.state.output.len() < count {
            self.state.output.resize(count, Universe::new());
            self.state.channel_overrides.resize_with(count, no_overrides);
        }
    }

    fn set_override(&mut self, universe: usize, channel: u16, value: Option<u8>) {
        let slot = self
            .state
            .channel_overrides
            .get_mut(universe)
            .and_then(|o| o.get_mut((channel as usize).wrapping_sub(1)));
        match slot {
            Some(slot) => *slot = value,
            None => log::warn!("adresse ignorée : univers {universe}, canal {channel}"),
        }
    }

    fn render(&mut self) {
        let now = Instant::now();
        let dt = now.saturating_duration_since(self.last_frame).as_secs_f64();
        self.last_frame = now;
        self.advance_chasers(dt);
        self.advance_follows(now);
        let mut values = self.playback_values(now, dt);
        // Le programmer passe devant les executors, et ses effets devant ses valeurs fixes ;
        // un effet relatif tourne autour de ce qui est dessous.
        let programmer = self.programmer_values(now, &values);
        values.extend(programmer);
        let mut programmer_effects = HashMap::new();
        let played = self.phases.layer(PROGRAMMER_LAYER, &self.programmer_effects, dt, dt, self.state.tempo);
        for (effect, phase, size) in played {
            let patch = &self.state.patch;
            let base = |k: &ParamKey| values.get(k).copied().unwrap_or_else(|| Self::default_value(patch, k));
            programmer_effects.extend(effect.values(phase, size, base));
        }
        values.extend(programmer_effects);
        // Highlight : par-dessus tout, le Grand Master et le Blackout restant maîtres.
        values.extend(self.state.highlight.iter().map(|(k, v)| (*k, *v)));
        self.state.running_effects = self.phases.running();
        self.phases.end_frame();
        self.state.executors = self
            .playbacks
            .iter()
            .map(|(e, p)| (*e, p.status(now, self.sequences.get(e).map_or(&[][..], |c| &c[..]))))
            .collect();

        let state = &mut self.state;
        // Grand Master : les intensités seulement, à la toute fin. Une intensité que rien ne
        // tient mais dont la valeur par défaut n'est pas nulle baisse aussi (sortie normale).
        let master = state.grand_master;
        let mut guest_values = if master < 1.0 {
            let scale = |v: u16| (v as f32 * master).round() as u16;
            for (key, value) in values.iter_mut() {
                if Self::is_intensity(&state.patch, key) {
                    *value = scale(*value);
                }
            }
            let guest = values.clone();
            for fixture in state.patch.fixtures() {
                for (parameter, p) in fixture.mode().parameters.iter().enumerate() {
                    let key = ParamKey { fixture: fixture.id, parameter };
                    if p.attribute == Attribute::Dimmer && p.default > 0 {
                        values.entry(key).or_insert_with(|| scale(p.default));
                    }
                }
            }
            Some(guest)
        } else {
            None
        };
        // Park : par-dessus tout, Grand Master compris.
        for (key, value) in &state.parked {
            values.insert(*key, *value);
            if let Some(guest) = guest_values.as_mut() {
                guest.insert(*key, *value);
            }
        }
        state.values.clone_from(&values);
        let guests = self.outputs.iter().any(|b| b.guest);
        state.guest_output.resize(if guests { state.output.len() } else { 0 }, Universe::new());
        state.output.iter_mut().chain(&mut state.guest_output).for_each(Universe::clear);
        if state.blackout {
            return;
        }
        state.patch.render(&values, &mut state.output);
        // Invité : seulement ce que Folie tient. Une valeur absente de `values` est un
        // paramètre que ni le programmer, ni ses effets, ni un executor allumé ne touche.
        state.patch.render_only(guest_values.as_ref().unwrap_or(&values), &mut state.guest_output);
        for (out, overrides) in state.output.iter_mut().zip(&state.channel_overrides) {
            force(out, overrides);
        }
        for (out, overrides) in state.guest_output.iter_mut().zip(&state.channel_overrides) {
            force(out, overrides);
        }
    }

    fn emit(&mut self) {
        let mut offline = 0;
        for binding in &mut self.outputs {
            let frames = if binding.guest { &self.state.guest_output } else { &self.state.output };
            if let Err(err) = binding.output.send(&frames[binding.universe]) {
                self.state.output_errors += 1;
                // Une erreur par seconde environ suffit dans les journaux.
                if self.state.output_errors % 44 == 1 {
                    log::error!("{} : {err}", binding.output.name());
                }
            }
            offline += usize::from(!binding.output.connected());
        }
        // Liste refaite seulement quand elle change : rien à allouer à chaque trame.
        if offline != self.state.output_offline.len() {
            self.state.output_offline =
                self.outputs.iter().filter(|b| !b.output.connected()).map(|b| b.output.name().to_string()).collect();
        }
    }

    fn publish(&mut self) {
        self.state.frame += 1;
        self.published.lock().unwrap().clone_from(&self.state);
    }
}

/// Fondu d'un paramètre du programmer (Prog Time).
#[derive(Debug, Clone, Copy)]
struct ProgrammerFade {
    from: u16,
    start: Instant,
    fade: f32,
    delay: f32,
}

impl ProgrammerFade {
    fn progress(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32() - self.delay;
        if elapsed < 0.0 {
            0.0
        } else if self.fade <= 0.0 {
            1.0
        } else {
            (elapsed / self.fade).min(1.0)
        }
    }

    fn value(&self, target: u16, now: Instant) -> u16 {
        let t = self.progress(now);
        (self.from as f32 + (target as f32 - self.from as f32) * t).round() as u16
    }
}

/// Tempo suivi par un executor : son master de vitesse, sinon celui du show.
fn tempo_of(playback: &Playback, tempo: f32, masters: &[f32]) -> f32 {
    playback.options.speed_master.and_then(|m| masters.get(m)).copied().unwrap_or(tempo)
}

/// Les canaux forcés à la main passent devant tout.
fn force(out: &mut Universe, overrides: &ChannelOverrides) {
    for (slot, forced) in out.as_mut_slice().iter_mut().zip(overrides.iter()) {
        if let Some(value) = forced {
            *slot = *value;
        }
    }
}

/// Écarte les sorties rattachées à un univers inexistant.
fn valid_bindings(outputs: Vec<OutputBinding>, universes: usize) -> Vec<OutputBinding> {
    outputs
        .into_iter()
        .filter(|b| {
            let ok = b.universe < universes;
            if !ok {
                log::error!("sortie {} ignorée : univers {} inexistant", b.output.name(), b.universe);
            }
            ok
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use folie_dmx::{NullOutput, OutputError};
    use std::sync::Mutex as StdMutex;

    /// Sortie de test qui garde la dernière trame reçue.
    struct Capture(Arc<StdMutex<Option<Universe>>>);

    impl DmxOutput for Capture {
        fn name(&self) -> &str {
            "capture"
        }
        fn send(&mut self, universe: &Universe) -> Result<(), OutputError> {
            *self.0.lock().unwrap() = Some(universe.clone());
            Ok(())
        }
    }

    /// Sortie qu'on débranche et rebranche à la main.
    struct Pluggable(Arc<std::sync::atomic::AtomicBool>);

    impl DmxOutput for Pluggable {
        fn name(&self) -> &str {
            "USB Pro"
        }
        fn send(&mut self, _universe: &Universe) -> Result<(), OutputError> {
            if self.connected() { Ok(()) } else { Err(OutputError::Disconnected) }
        }
        fn connected(&self) -> bool {
            self.0.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    /// Sortie dont la fermeture ne rend jamais la main, comme un pilote série bloqué.
    struct StuckOnClose;

    impl DmxOutput for StuckOnClose {
        fn name(&self) -> &str {
            "bloquée"
        }
        fn send(&mut self, _universe: &Universe) -> Result<(), OutputError> {
            Ok(())
        }
    }

    impl Drop for StuckOnClose {
        fn drop(&mut self) {
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    #[test]
    fn shutdown_does_not_wait_for_a_stuck_output() {
        let engine = spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![OutputBinding { universe: 0, output: Box::new(StuckOnClose), guest: false }],
        );
        let start = Instant::now();
        engine.shutdown();
        assert!(start.elapsed() < STOP_TIMEOUT + Duration::from_secs(1), "l'application doit pouvoir quitter");
    }

    #[test]
    fn unplugged_outputs_are_published() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let plugged = Arc::new(AtomicBool::new(true));
        let engine = spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![OutputBinding { universe: 0, output: Box::new(Pluggable(plugged.clone())), guest: false }],
        );
        std::thread::sleep(Duration::from_millis(30));
        assert!(engine.snapshot().output_offline.is_empty());
        plugged.store(false, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(engine.snapshot().output_offline, ["USB Pro"]);
        plugged.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(30));
        assert!(engine.snapshot().output_offline.is_empty(), "revenue");
        engine.shutdown();
    }

    #[test]
    fn commands_reach_output_and_blackout_wins() {
        let last = Arc::new(StdMutex::new(None));
        let engine = spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![OutputBinding { universe: 0, output: Box::new(Capture(last.clone())), guest: false }],
        );

        engine.set_channel(0, 5, 200);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(last.lock().unwrap().as_ref().unwrap().get(5), Ok(200));

        engine.send(Command::Blackout(true));
        engine.shutdown();
        assert_eq!(last.lock().unwrap().as_ref().unwrap().get(5), Ok(0));
    }

    #[test]
    fn universes_follow_the_patch_and_the_outputs() {
        use folie_fixture::{FixtureId, PatchedFixture, ofl};

        let json = include_str!("../../../library/martin/rush-mh-6-wash.json");
        let mh6 = Arc::new(ofl::parse(json, "martin/rush-mh-6-wash", "Martin").unwrap());
        let mut patch = Patch::default();
        let fixture = |id, universe| PatchedFixture {
            id: FixtureId(id),
            name: format!("MH6 {id}"),
            fixture_type: mh6.clone(),
            mode: 0,
            universe,
            address: 1,
        };
        patch.add(fixture(1, 0)).unwrap();
        patch.add(fixture(2, 2)).unwrap();

        let last = Arc::new(StdMutex::new(None));
        let engine = spawn(EngineConfig { universes: 1, rate_hz: 200.0 }, Vec::new());
        engine.send(Command::SetPatch(Arc::new(patch)));
        // Sortie sur l'univers 3 (index 2) : acceptée, puisque le patch l'a créé.
        engine.send(Command::SetOutputs(vec![OutputBinding { universe: 2, output: Box::new(Capture(last.clone())), guest: false }]));
        engine.send(Command::SetAttribute { key: ParamKey { fixture: FixtureId(2), parameter: 1 }, value: 0xFF00 });
        std::thread::sleep(Duration::from_millis(30));
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.output.len(), 3, "univers 1 à 3");
        assert_eq!(snapshot.channel_overrides.len(), 3);
        assert_eq!(snapshot.output_names, ["capture"]);
        assert_eq!(last.lock().unwrap().as_ref().unwrap().get(2), Ok(0xFF), "dimmer de la fixture 2");
        assert_eq!(snapshot.output[0].get(2), Ok(0), "pas sur l'univers 1");

        // Une sortie sur un univers que le patch n'utilise pas en ajoute un ; au-delà de la limite, refusée.
        engine.send(Command::SetOutputs(vec![
            OutputBinding { universe: 4, output: Box::new(NullOutput), guest: false },
            OutputBinding { universe: MAX_UNIVERSES, output: Box::new(Capture(last.clone())), guest: false },
        ]));
        std::thread::sleep(Duration::from_millis(30));
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.output.len(), 5);
        assert_eq!(snapshot.output_names, ["virtuelle"]);
        engine.shutdown();
    }

    #[test]
    fn guest_outputs_send_only_what_folie_drives() {
        use folie_fixture::{FixtureId, PatchedFixture, ofl};

        let json = include_str!("../../../library/martin/rush-mh-6-wash.json");
        let mh6 = Arc::new(ofl::parse(json, "martin/rush-mh-6-wash", "Martin").unwrap());
        let mut patch = Patch::default();
        patch
            .add(PatchedFixture { id: FixtureId(1), name: "MH6".into(), fixture_type: mh6, mode: 0, universe: 0, address: 1 })
            .unwrap();
        // Paramètres de la MH 6 : 0 = Shutter (canal 1), 1 = Dimmer (canaux 2-3), 8 = Pan (canaux 10-11).
        let (dimmer, pan) = (ParamKey { fixture: FixtureId(1), parameter: 1 }, ParamKey { fixture: FixtureId(1), parameter: 8 });
        let cue = CueState {
            label: String::new(),
            values: HashMap::from([(pan, 0x3000)]),
            fade: 0.0,
            delay: 0.0,
            times: HashMap::new(),
            effects: Vec::new(),
            trigger: CueTrigger::Go,
        };
        let sequences: Sequences = HashMap::from([(1, Arc::new(vec![cue]))]);

        let (normal, guest) = (Arc::new(StdMutex::new(None)), Arc::new(StdMutex::new(None)));
        let engine = spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![
                OutputBinding { universe: 0, output: Box::new(Capture(normal.clone())), guest: false },
                OutputBinding { universe: 0, output: Box::new(Capture(guest.clone())), guest: true },
            ],
        );
        let frames = || {
            std::thread::sleep(Duration::from_millis(30));
            (normal.lock().unwrap().clone().unwrap(), guest.lock().unwrap().clone().unwrap())
        };
        engine.send(Command::SetPatch(Arc::new(patch)));
        engine.send(Command::SetSequences(Arc::new(sequences)));

        // Rien de piloté : la sortie normale envoie les valeurs par défaut, l'invitée rien du tout.
        let (n, g) = frames();
        assert_eq!((n.get(1), n.get(10)), (Ok(12), Ok(128)), "shutter et pan par défaut");
        assert_eq!(g, Universe::new(), "invitée : tout à 0");

        // Programmer : seul le dimmer part, ni le shutter ni le pan.
        engine.send(Command::SetAttribute { key: dimmer, value: 0x8000 });
        let (_, g) = frames();
        assert_eq!((g.get(1), g.get(2), g.get(10)), (Ok(0), Ok(0x80), Ok(0)));

        // Executor allumé : le pan de sa cue part aussi.
        engine.send(Command::Go(1));
        let (_, g) = frames();
        assert_eq!((g.get(2), g.get(10)), (Ok(0x80), Ok(0x30)));

        // Executor éteint, programmer vidé : retour à 0 partout ; un canal forcé passe quand même.
        engine.send(Command::Off(1));
        engine.send(Command::ClearProgrammer);
        engine.set_channel(0, 100, 77);
        let (n, g) = frames();
        assert_eq!((g.get(2), g.get(10), g.get(100)), (Ok(0), Ok(0), Ok(77)));
        assert_eq!(n.get(10), Ok(128), "la sortie normale revient au défaut");
        assert_eq!(engine.snapshot().guest_output.len(), 1);

        // Blackout : rien non plus.
        engine.send(Command::Blackout(true));
        let (_, g) = frames();
        assert_eq!(g, Universe::new());
        engine.shutdown();
    }

    #[test]
    fn fixture_defaults_values_and_overrides() {
        use folie_fixture::{FixtureId, PatchedFixture, ofl};

        let json = include_str!("../../../library/martin/rush-mh-6-wash.json");
        let mh6 = Arc::new(ofl::parse(json, "martin/rush-mh-6-wash", "Martin").unwrap());
        let mut patch = Patch::default();
        patch
            .add(PatchedFixture {
                id: FixtureId(1),
                name: "MH6 1".into(),
                fixture_type: mh6,
                mode: 0,
                universe: 0,
                address: 101,
            })
            .unwrap();

        let last = Arc::new(StdMutex::new(None));
        let engine = spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![OutputBinding { universe: 0, output: Box::new(Capture(last.clone())), guest: false }],
        );
        engine.send(Command::SetPatch(Arc::new(patch)));
        // Dimmer (paramètre 1, canaux 102-103) à 0x8040.
        engine.send(Command::SetAttribute {
            key: ParamKey { fixture: FixtureId(1), parameter: 1 },
            value: 0x8040,
        });
        engine.set_channel(0, 101, 255); // shutter forcé à la main
        std::thread::sleep(Duration::from_millis(30));

        let out = last.lock().unwrap().clone().unwrap();
        assert_eq!(out.get(101), Ok(255)); // forcé, au lieu du défaut 12
        assert_eq!((out.get(102), out.get(103)), (Ok(0x80), Ok(0x40)));
        assert_eq!(out.get(110), Ok(128)); // pan par défaut 50 %

        engine.send(Command::ReleaseChannel { universe: 0, channel: 101 });
        engine.send(Command::ClearProgrammer);
        engine.shutdown();
        let out = last.lock().unwrap().clone().unwrap();
        assert_eq!(out.get(101), Ok(12));
        assert_eq!(out.get(102), Ok(0));
    }

    #[test]
    fn executors_mix_htp_ltp_and_programmer_wins() {
        use folie_fixture::{FixtureId, PatchedFixture, ofl};

        let json = include_str!("../../../library/martin/rush-mh-6-wash.json");
        let mh6 = Arc::new(ofl::parse(json, "martin/rush-mh-6-wash", "Martin").unwrap());
        let mut patch = Patch::default();
        let fixture = PatchedFixture {
            id: FixtureId(1),
            name: "MH6".into(),
            fixture_type: mh6,
            mode: 0,
            universe: 0,
            address: 1,
        };
        patch.add(fixture).unwrap();
        // Paramètres de la MH 6 : 1 = Dimmer (canaux 2-3), 8 = Pan (canaux 10-11).
        let (dimmer, pan) = (ParamKey { fixture: FixtureId(1), parameter: 1 }, ParamKey { fixture: FixtureId(1), parameter: 8 });
        let state = |d: u16, p: u16| CueState {
            label: String::new(),
            values: HashMap::from([(dimmer, d), (pan, p)]),
            fade: 0.0,
            delay: 0.0,
            times: HashMap::new(),
            effects: Vec::new(),
            trigger: CueTrigger::Go,
        };
        let sequences: Sequences = HashMap::from([
            (1, Arc::new(vec![state(0x8000, 0x1000), state(0xFF00, 0x2000)])),
            (2, Arc::new(vec![state(0x4000, 0xA000)])),
        ]);

        let last = Arc::new(StdMutex::new(None));
        let engine = spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![OutputBinding { universe: 0, output: Box::new(Capture(last.clone())), guest: false }],
        );
        let out = |channel| {
            std::thread::sleep(Duration::from_millis(30));
            last.lock().unwrap().as_ref().unwrap().get(channel).unwrap()
        };
        engine.send(Command::SetPatch(Arc::new(patch)));
        engine.send(Command::SetSequences(Arc::new(sequences)));

        engine.send(Command::Go(1));
        assert_eq!((out(2), out(10)), (0x80, 0x10));
        engine.send(Command::Go(2));
        assert_eq!(out(2), 0x80, "HTP : le dimmer le plus haut gagne");
        assert_eq!(out(10), 0xA0, "LTP : le dernier executor lancé gagne");

        engine.send(Command::SetFader { executor: 1, level: 0.25 });
        assert_eq!(out(2), 0x40, "fader à 25 % : 0x80 → 0x20, l'executor 2 (0x40) passe devant");

        engine.send(Command::Go(1)); // cue 2 de l'executor 1, relancé : il reprend le pan
        assert_eq!(out(10), 0x20);
        engine.send(Command::Back(1));
        assert_eq!(out(10), 0x10);

        engine.send(Command::SetAttribute { key: pan, value: 0xEE00 });
        assert_eq!(out(10), 0xEE, "le programmer passe devant les executors");

        // Effet du programmer : carré figé (vitesse nulle), il passe devant la valeur fixe.
        let effect = EffectInstance {
            id: 1,
            rate: Rate::Hz(0.0),
            lines: vec![EffectLine {
                waveform: Waveform::Square,
                low: 0x1000,
                high: 0xC000,
                relative: false,
                duty: 0.5,
                params: vec![(pan, 0.0)],
                steps: Vec::new(),
                transition: 0.0,
                curve: false,
            }],
            fade_in: 0.0,
            fade_out: 0.0,
        };
        engine.send(Command::SetProgrammerEffects(vec![effect.clone()]));
        assert_eq!(out(10), 0xC0);
        let shifted = EffectLine { params: vec![(pan, 0.5)], ..effect.lines[0].clone() };
        engine.send(Command::SetProgrammerEffects(vec![EffectInstance { lines: vec![shifted], ..effect }]));
        assert_eq!(out(10), 0x10, "demi-période de décalage : valeur basse");
        assert_eq!(engine.snapshot().running_effects, 1);
        engine.send(Command::SetProgrammerEffects(Vec::new()));

        // Flash : à fond tout de suite malgré le fader à 25 %, éteint au relâchement.
        engine.send(Command::ClearProgrammer);
        engine.send(Command::Off(1));
        engine.send(Command::Off(2));
        assert_eq!(out(2), 0);
        engine.send(Command::Flash { executor: 1, pressed: true });
        assert_eq!(out(2), 0x80, "cue 1 à pleine intensité");
        assert!(engine.snapshot().executors[&1].flashing);
        engine.send(Command::Flash { executor: 1, pressed: false });
        assert_eq!(out(2), 0);
        // Bascule : un appui allume, le suivant éteint.
        engine.send(Command::Toggle(2));
        assert_eq!(out(2), 0x40);
        engine.send(Command::Toggle(2));
        assert_eq!(out(2), 0);
        assert_eq!((out(2), out(10)), (0, 0x80), "tout éteint : valeurs par défaut");
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.executors[&1].cue, None);
        assert_eq!(snapshot.executors[&1].cue_count, 2);
        engine.shutdown();
    }

    /// Faders en plus du principal, et « le fader mène tout ».
    #[test]
    fn extra_faders_and_fade_all() {
        use folie_fixture::{FixtureId, PatchedFixture, ofl};

        let json = include_str!("../../../library/martin/rush-mh-6-wash.json");
        let mh6 = Arc::new(ofl::parse(json, "martin/rush-mh-6-wash", "Martin").unwrap());
        let mut patch = Patch::default();
        let fixture =
            PatchedFixture { id: FixtureId(1), name: "MH6".into(), fixture_type: mh6, mode: 0, universe: 0, address: 1 };
        patch.add(fixture).unwrap();
        let (dimmer, pan) = (ParamKey { fixture: FixtureId(1), parameter: 1 }, ParamKey { fixture: FixtureId(1), parameter: 8 });
        let state = |d: u16, p: u16| CueState { values: HashMap::from([(dimmer, d), (pan, p)]), ..Default::default() };
        let sequences: Sequences = HashMap::from([(1, Arc::new(vec![state(0x8000, 0x1000), state(0xFF00, 0x2000)]))]);
        let engine = spawn(EngineConfig { universes: 1, rate_hz: 200.0 }, Vec::new());
        let stage = |key: ParamKey| {
            std::thread::sleep(Duration::from_millis(30));
            engine.snapshot().stage.get(&key).copied().unwrap_or(0)
        };
        let options = |o: PlaybackOptions| Command::SetExecutorOptions(HashMap::from([(1, o)]));
        engine.send(Command::SetPatch(Arc::new(patch)));
        engine.send(Command::SetSequences(Arc::new(sequences)));
        // Pan par défaut de la fiche : au centre.
        let default_pan = 0x8000u16;

        // Fader en plus « Vitesse » au milieu : vitesse normale ; le principal dose l'intensité.
        let two = PlaybackOptions { extra_faders: [Some(FaderMode::Speed), None], ..Default::default() };
        engine.send(options(two));
        stage(dimmer);
        assert_eq!(engine.snapshot().executors[&1].extra_levels, [0.5, 0.0], "Vitesse au repos au milieu");
        engine.send(Command::Go(1));
        engine.send(Command::SetFader { executor: 1, level: 0.5 });
        assert_eq!(stage(dimmer), 0x4000, "le principal dose l'intensité");
        engine.send(Command::SetExtraFader { executor: 1, index: 0, level: 0.1 });
        assert_eq!(stage(dimmer), 0x4000, "la vitesse ne touche pas l'intensité");
        assert_eq!(engine.snapshot().executors[&1].extra_levels[0], 0.1);
        assert_eq!(stage(pan), 0x1000, "sans l'option, le pan est entier même fader à mi-course");

        // Fader en plus Crossfade : il mène la transition vers la cue 2.
        let xfade = PlaybackOptions { extra_faders: [Some(FaderMode::Crossfade), None], ..Default::default() };
        engine.send(options(xfade));
        engine.send(Command::SetFader { executor: 1, level: 1.0 });
        engine.send(Command::SetExtraFader { executor: 1, index: 0, level: 0.5 });
        assert_eq!(stage(pan), 0x1800, "mi-course du crossfade");
        assert_eq!(engine.snapshot().executors[&1].cue, Some(1));
        engine.send(Command::SetExtraFader { executor: 1, index: 0, level: 1.0 });
        assert_eq!(stage(pan), 0x2000);
        engine.send(Command::Off(1));

        // Le fader mène tout : le pan glisse depuis sa valeur par défaut.
        engine.send(options(PlaybackOptions { fade_all: true, ..Default::default() }));
        engine.send(Command::SetFader { executor: 1, level: 0.0 });
        engine.send(Command::Go(1));
        assert_eq!(stage(pan), default_pan, "fader en bas : le pan reste à ce qui est dessous");
        engine.send(Command::SetFader { executor: 1, level: 0.5 });
        let half = (default_pan as f32 + (0x1000 as f32 - default_pan as f32) * 0.5).round() as u16;
        assert_eq!((stage(dimmer), stage(pan)), (0x4000, half), "à mi-course : moitié du chemin");
        engine.send(Command::SetFader { executor: 1, level: 1.0 });
        assert_eq!(stage(pan), 0x1000);
        engine.shutdown();
    }

    #[test]
    fn executor_options() {
        use folie_fixture::{FixtureId, PatchedFixture, ofl};

        let json = include_str!("../../../library/martin/rush-mh-6-wash.json");
        let mh6 = Arc::new(ofl::parse(json, "martin/rush-mh-6-wash", "Martin").unwrap());
        let mut patch = Patch::default();
        let fixture =
            PatchedFixture { id: FixtureId(1), name: "MH6".into(), fixture_type: mh6, mode: 0, universe: 0, address: 1 };
        patch.add(fixture).unwrap();
        let (dimmer, pan) = (ParamKey { fixture: FixtureId(1), parameter: 1 }, ParamKey { fixture: FixtureId(1), parameter: 8 });
        let state = |d: u16, p: u16| CueState {
            label: String::new(),
            values: HashMap::from([(dimmer, d), (pan, p)]),
            fade: 0.0,
            delay: 0.0,
            times: HashMap::new(),
            effects: Vec::new(),
            trigger: CueTrigger::Go,
        };
        let sequences: Sequences = HashMap::from([
            (1, Arc::new(vec![state(0x8000, 0x1000), state(0xFF00, 0x2000)])),
            (2, Arc::new(vec![state(0x2000, 0xA000)])),
        ]);
        let last = Arc::new(StdMutex::new(None));
        let engine = spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![OutputBinding { universe: 0, output: Box::new(Capture(last.clone())), guest: false }],
        );
        let out = |channel| {
            std::thread::sleep(Duration::from_millis(30));
            last.lock().unwrap().as_ref().unwrap().get(channel).unwrap()
        };
        let options = |o1: PlaybackOptions, o2: PlaybackOptions| Command::SetExecutorOptions(HashMap::from([(1, o1), (2, o2)]));
        engine.send(Command::SetPatch(Arc::new(patch)));
        engine.send(Command::SetSequences(Arc::new(sequences)));

        // Bouclage : après la cue 2, Go revient à la cue 1.
        engine.send(options(PlaybackOptions { wrap: true, ..Default::default() }, PlaybackOptions::default()));
        engine.send(Command::Go(1));
        engine.send(Command::Go(1));
        engine.send(Command::Go(1));
        assert_eq!(out(2), 0x80, "revenu à la cue 1");

        // Temps d'Off : l'extinction prend 1 s, on est encore presque à fond.
        engine.send(options(PlaybackOptions { off_time: 1.0, ..Default::default() }, PlaybackOptions::default()));
        engine.send(Command::Off(1));
        assert!(out(2) > 0x60, "extinction en cours");
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!(out(2), 0);

        // Temp : lever le fader allume, le baisser à 0 éteint.
        let temp = PlaybackOptions { fader: FaderMode::Temp, ..Default::default() };
        engine.send(options(temp, PlaybackOptions::default()));
        engine.send(Command::SetFader { executor: 1, level: 0.0 });
        assert_eq!(out(2), 0);
        engine.send(Command::SetFader { executor: 1, level: 0.5 });
        assert_eq!(out(2), 0x40, "allumé et dosé par le fader");
        engine.send(Command::SetFader { executor: 1, level: 0.0 });
        assert_eq!(out(2), 0, "fader à 0 : éteint");
        assert_eq!(engine.snapshot().executors[&1].cue, None);

        // Vitesse : le fader ne dose plus l'intensité.
        let speed = PlaybackOptions { fader: FaderMode::Speed, ..Default::default() };
        engine.send(options(speed, PlaybackOptions::default()));
        engine.send(Command::Go(1));
        assert_eq!(out(2), 0x80, "intensité pleine malgré le fader à 0");

        // Priorité haute : l'executor 2 impose son dimmer plus bas et son pan, même lancé avant.
        let high = PlaybackOptions { priority: 1, protected: true, ..Default::default() };
        engine.send(Command::Off(1));
        engine.send(options(PlaybackOptions::default(), high));
        engine.send(Command::Go(2));
        engine.send(Command::Go(1));
        assert_eq!((out(2), out(10)), (0x20, 0xA0), "priorité haute : son dimmer et son pan l'emportent");

        // Tout éteindre : l'executor 2, protégé, reste allumé.
        engine.send(Command::OffAll);
        assert_eq!((out(2), out(10)), (0x20, 0xA0));
        assert_eq!(engine.snapshot().executors[&1].cue, None);
        assert_eq!(engine.snapshot().executors[&2].cue, Some(0));
        engine.shutdown();
    }

    #[test]
    fn chasers_crossfade_swop_kill_ooo_and_assert() {
        use folie_fixture::{FixtureId, PatchedFixture, ofl};

        let json = include_str!("../../../library/martin/rush-mh-6-wash.json");
        let mh6 = Arc::new(ofl::parse(json, "martin/rush-mh-6-wash", "Martin").unwrap());
        let mut patch = Patch::default();
        let fixture =
            PatchedFixture { id: FixtureId(1), name: "MH6".into(), fixture_type: mh6, mode: 0, universe: 0, address: 1 };
        patch.add(fixture).unwrap();
        let (dimmer, pan) = (ParamKey { fixture: FixtureId(1), parameter: 1 }, ParamKey { fixture: FixtureId(1), parameter: 8 });
        let state = |d: u16, p: u16| CueState {
            label: String::new(),
            values: HashMap::from([(dimmer, d), (pan, p)]),
            fade: 0.0,
            delay: 0.0,
            times: HashMap::new(),
            effects: Vec::new(),
            trigger: CueTrigger::Go,
        };
        let sequences: Sequences = HashMap::from([
            (1, Arc::new(vec![state(0x4000, 0x1000), state(0x8000, 0x2000), state(0xC000, 0x3000)])),
            (2, Arc::new(vec![state(0x2000, 0xA000)])),
        ]);
        let last = Arc::new(StdMutex::new(None));
        let engine = spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![OutputBinding { universe: 0, output: Box::new(Capture(last.clone())), guest: false }],
        );
        let out = |channel| {
            std::thread::sleep(Duration::from_millis(30));
            last.lock().unwrap().as_ref().unwrap().get(channel).unwrap()
        };
        let cue = |executor| {
            std::thread::sleep(Duration::from_millis(30));
            engine.snapshot().executors[&executor].cue
        };
        let options = |o1: PlaybackOptions, o2: PlaybackOptions| Command::SetExecutorOptions(HashMap::from([(1, o1), (2, o2)]));
        engine.send(Command::SetPatch(Arc::new(patch)));
        engine.send(Command::SetSequences(Arc::new(sequences)));

        // Chenillard à 60 pas par minute : un pas par seconde, Go et Back font un pas à la main.
        let chaser = |direction| ChaserOptions { bpm: Some(60.0), step_fade: 0.0, direction };
        let chasing = PlaybackOptions { chaser: Some(chaser(ChaserDirection::Forward)), ..Default::default() };
        engine.send(options(chasing, PlaybackOptions::default()));
        engine.send(Command::Go(1));
        assert_eq!(out(2), 0x40, "premier pas");
        assert!(engine.snapshot().executors[&1].step.is_some());
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!(cue(1), Some(1), "pas suivant au bout d'une seconde");
        engine.send(Command::Go(1));
        assert_eq!(out(2), 0xC0, "Go : pas suivant tout de suite");
        engine.send(Command::Go(1));
        assert_eq!(cue(1), Some(0), "un chenillard boucle toujours");
        engine.send(Command::Back(1));
        assert_eq!(cue(1), Some(2), "Back : pas précédent");
        // Fader Vitesse à 0 : le chenillard s'arrête sur son pas.
        let frozen = PlaybackOptions { fader: FaderMode::Speed, ..chasing };
        engine.send(options(frozen, PlaybackOptions::default()));
        engine.send(Command::SetFader { executor: 1, level: 0.0 });
        std::thread::sleep(Duration::from_millis(1100));
        assert_eq!(cue(1), Some(2), "vitesse nulle : figé");
        engine.send(Command::Off(1));

        // Reprise sur la cue en cours : Off, puis Go repart de la cue 3.
        let restart = PlaybackOptions { restart: Restart::Current, ..Default::default() };
        engine.send(options(restart, PlaybackOptions::default()));
        engine.send(Command::Go(1));
        assert_eq!(cue(1), Some(2));
        engine.send(Command::Off(1));
        assert_eq!(cue(1), None);
        engine.send(Command::Go(1));
        assert_eq!(cue(1), Some(2), "reprise là où il s'était arrêté");
        engine.send(Command::Off(1));

        // Crossfade : le fader (parti d'en haut) mène l'entrée de la cue 1, puis la transition vers la cue 2.
        let xfade = PlaybackOptions { fader: FaderMode::Crossfade, ..Default::default() };
        engine.send(Command::SetFader { executor: 1, level: 1.0 });
        engine.send(options(xfade, PlaybackOptions::default()));
        engine.send(Command::SetFader { executor: 1, level: 0.5 });
        assert_eq!(out(2), 0x20, "mi-course : cue 1 à moitié");
        assert_eq!(engine.snapshot().executors[&1].manual, Some(0.5));
        engine.send(Command::SetFader { executor: 1, level: 0.0 });
        assert_eq!(out(2), 0x40, "en bas : cue 1 entière, à pleine intensité");
        engine.send(Command::SetFader { executor: 1, level: 0.25 });
        assert_eq!((cue(1), out(2)), (Some(1), 0x50), "en remontant : vers la cue 2");
        engine.send(Command::SetFader { executor: 1, level: 1.0 });
        assert_eq!(out(2), 0x80);
        assert_eq!(engine.snapshot().executors[&1].manual, None);
        engine.send(Command::Off(1));

        // Swop : tant qu'il est maintenu, seul l'executor 2 éclaire.
        engine.send(options(PlaybackOptions::default(), PlaybackOptions::default()));
        engine.send(Command::Go(1));
        engine.send(Command::Swop { executor: 2, pressed: true });
        assert_eq!(out(2), 0x20, "l'executor 1 est éteint par le Swop");
        engine.send(Command::Swop { executor: 2, pressed: false });
        assert_eq!(out(2), 0x40, "relâché : l'executor 1 revient, le 2 s'éteint");
        engine.send(options(PlaybackOptions { swop_protect: true, ..Default::default() }, PlaybackOptions::default()));
        engine.send(Command::Swop { executor: 2, pressed: true });
        assert_eq!(out(2), 0x40, "protégé du Swop : il reste");
        engine.send(Command::Swop { executor: 2, pressed: false });

        // Kill : l'executor 2 éteint les autres, sauf les protégés du Kill.
        engine.send(Command::Kill(2));
        assert_eq!((cue(1), cue(2)), (None, Some(0)));
        engine.send(options(PlaybackOptions { kill_protect: true, ..Default::default() }, PlaybackOptions::default()));
        engine.send(Command::Off(2));
        engine.send(Command::Go(1));
        engine.send(Command::Kill(2));
        assert_eq!((cue(1), cue(2)), (Some(0), Some(0)), "protégé du Kill : il reste");

        // Assert : l'executor 1 reprend le pan que le 2, lancé après, lui avait pris.
        assert_eq!(out(10), 0xA0);
        engine.send(Command::Assert(1));
        assert_eq!(out(10), 0x10);

        // Ooo : l'executor 1 s'éteint quand le 2 a repris tout ce qu'il tient (pan et dimmer, plus haut).
        engine.send(Command::Off(2));
        let ooo = PlaybackOptions { ooo: true, ..Default::default() };
        let high = Sequences::from([
            (1, Arc::new(vec![state(0x4000, 0x1000)])),
            (2, Arc::new(vec![state(0x8000, 0xA000)])),
        ]);
        engine.send(Command::SetSequences(Arc::new(high)));
        engine.send(options(ooo, PlaybackOptions::default()));
        engine.send(Command::Go(1));
        assert_eq!(cue(1), Some(0), "rien de repris : il joue");
        engine.send(Command::Go(2));
        assert_eq!(out(2), 0x80);
        assert_eq!(cue(1), None, "tout repris : éteint");
        engine.shutdown();
    }

    /// Cue 2 en Follow (après le fondu de la 1), cue 3 en Wait 0,3 s après le départ de la 2.
    /// Back n'arme pas l'enchaînement ; Goto, si.
    #[test]
    fn follow_and_wait_start_cues_on_their_own() {
        let key = ParamKey { fixture: folie_fixture::FixtureId(1), parameter: 0 };
        let cue = |value: u16, fade: f32, trigger: CueTrigger| CueState {
            values: HashMap::from([(key, value)]),
            fade,
            trigger,
            ..Default::default()
        };
        let sequences: Sequences = HashMap::from([(
            1,
            Arc::new(vec![
                cue(100, 0.2, CueTrigger::Go),
                cue(200, 0.0, CueTrigger::Follow),
                cue(300, 0.0, CueTrigger::Wait(0.3)),
                cue(400, 0.0, CueTrigger::Go),
            ]),
        )]);
        let engine = spawn(EngineConfig { universes: 1, rate_hz: 200.0 }, Vec::new());
        engine.send(Command::SetSequences(Arc::new(sequences)));
        let status = || engine.snapshot().executors[&1].clone();
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));

        engine.send(Command::Go(1));
        wait(60);
        let s = status();
        assert_eq!(s.cue, Some(0));
        let (next, left) = s.auto_next.expect("la cue 2 partira seule");
        assert_eq!(next, 1);
        assert!(left > 0.05 && left < 0.2, "à la fin du fondu : {left}");
        wait(200);
        let s = status();
        assert_eq!(s.cue, Some(1), "Follow : partie à la fin du fondu");
        assert!(s.auto_next.is_some_and(|(n, _)| n == 2), "Wait de la cue 3 en cours");
        wait(350);
        let s = status();
        assert_eq!(s.cue, Some(2), "Wait : partie 0,3 s après la 2");
        assert_eq!(s.auto_next, None, "la cue 4 attend un Go");

        // Back sur la cue 2 : la 3 ne repart pas seule.
        engine.send(Command::Back(1));
        wait(450);
        let s = status();
        assert_eq!(s.cue, Some(1));
        assert_eq!(s.auto_next, None);
        // Goto la cue 1 : tout s'enchaîne de nouveau.
        engine.send(Command::Goto { executor: 1, cue: 0 });
        wait(650);
        assert_eq!(status().cue, Some(2));
        // Un Go pendant l'attente passe tout de suite à la suivante.
        engine.send(Command::Goto { executor: 1, cue: 1 });
        wait(30);
        engine.send(Command::Go(1));
        wait(30);
        assert_eq!(status().cue, Some(2));
        engine.shutdown();
    }

    /// Grand Master à 50 % : le dimmer (programmer et executor) sort à moitié, le pan ne
    /// bouge pas ; le Blackout coupe par-dessus, et à 100 % tout revient.
    #[test]
    fn grand_master_scales_intensity_only() {
        use folie_fixture::{FixtureId, PatchedFixture, ofl};

        let json = include_str!("../../../library/martin/rush-mh-6-wash.json");
        let mh6 = Arc::new(ofl::parse(json, "martin/rush-mh-6-wash", "Martin").unwrap());
        let mut patch = Patch::default();
        for (id, address) in [(1, 1), (2, 15)] {
            let fixture = PatchedFixture { id: FixtureId(id), name: "MH6".into(), fixture_type: mh6.clone(), mode: 0, universe: 0, address };
            patch.add(fixture).unwrap();
        }
        let key = |fixture, parameter| ParamKey { fixture: FixtureId(fixture), parameter };
        let cue = CueState { values: HashMap::from([(key(2, 1), 0xFFFF)]), ..Default::default() };
        let last = Arc::new(StdMutex::new(None));
        let engine = spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![OutputBinding { universe: 0, output: Box::new(Capture(last.clone())), guest: false }],
        );
        let out = |channel| {
            std::thread::sleep(Duration::from_millis(30));
            last.lock().unwrap().as_ref().unwrap().get(channel).unwrap()
        };
        engine.send(Command::SetPatch(Arc::new(patch)));
        engine.send(Command::SetSequences(Arc::new(HashMap::from([(1, Arc::new(vec![cue]))]))));
        engine.send(Command::SetAttribute { key: key(1, 1), value: 0xC800 });
        engine.send(Command::SetAttribute { key: key(1, 8), value: 0xC800 });
        engine.send(Command::Go(1));
        assert_eq!((out(2), out(10), out(16)), (0xC8, 0xC8, 0xFF));
        assert_eq!(engine.snapshot().grand_master, 1.0, "à fond au départ");

        engine.send(Command::SetGrandMaster(0.5));
        assert_eq!((out(2), out(10), out(16)), (0x64, 0xC8, 0x80), "dimmers à moitié, pan intact");
        assert_eq!(engine.snapshot().grand_master, 0.5);
        assert_eq!(engine.snapshot().stage[&key(2, 1)], 0xFFFF, "la scène vue par la console ne change pas");
        engine.send(Command::Blackout(true));
        assert_eq!(out(16), 0, "le Blackout coupe par-dessus");
        engine.send(Command::Blackout(false));
        engine.send(Command::SetGrandMaster(0.0));
        assert_eq!((out(2), out(10), out(16)), (0, 0xC8, 0));
        engine.send(Command::SetGrandMaster(2.0));
        assert_eq!(out(16), 0xFF, "borné à 100 %");

        // Highlight : par-dessus le programmer, puis retiré sans rien laisser.
        engine.send(Command::SetHighlight(HashMap::from([(key(1, 1), 0xFFFF)])));
        assert_eq!(out(2), 0xFF, "highlight au-dessus du programmer (0xC8)");
        engine.send(Command::SetGrandMaster(0.5));
        assert_eq!(out(2), 0x80, "le Grand Master reste maître");
        engine.send(Command::SetGrandMaster(1.0));
        engine.send(Command::SetHighlight(HashMap::new()));
        assert_eq!(out(2), 0xC8, "le programmer revient");
        engine.shutdown();
    }

    /// Pause : le fondu se fige, Go le relance là où il en était sans passer à la cue suivante.
    #[test]
    fn pause_freezes_the_fade_and_go_resumes_it() {
        let key = ParamKey { fixture: folie_fixture::FixtureId(1), parameter: 0 };
        let cue = |value: u16, fade: f32| CueState { values: HashMap::from([(key, value)]), fade, ..Default::default() };
        let sequences: Sequences = HashMap::from([(1, Arc::new(vec![cue(0, 0.0), cue(60_000, 0.5)]))]);
        let engine = spawn(EngineConfig { universes: 1, rate_hz: 200.0 }, Vec::new());
        engine.send(Command::SetSequences(Arc::new(sequences)));
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        let value = || engine.snapshot().stage.get(&key).copied().unwrap_or(0);
        engine.send(Command::Pause(1));
        wait(20);
        assert!(!engine.snapshot().executors[&1].paused, "éteint : rien à mettre en pause");

        engine.send(Command::Go(1));
        engine.send(Command::Go(1));
        wait(120);
        engine.send(Command::Pause(1));
        wait(30);
        let frozen = value();
        assert!(frozen > 5_000 && frozen < 50_000, "en plein fondu : {frozen}");
        wait(300);
        let status = engine.snapshot().executors[&1].clone();
        assert!(status.paused);
        assert_eq!(value(), frozen, "figé pendant la pause");
        assert!(status.in_transition(), "la transition reste en cours");

        engine.send(Command::Go(1));
        wait(60);
        let status = engine.snapshot().executors[&1].clone();
        assert!(!status.paused);
        assert_eq!(status.cue, Some(1), "Go relance sans passer à la suite");
        assert!(value() > frozen, "le fondu reprend");
        wait(500);
        assert_eq!(value(), 60_000);

        // Une nouvelle transition (Back) efface la pause.
        engine.send(Command::Pause(1));
        engine.send(Command::Back(1));
        wait(30);
        assert!(!engine.snapshot().executors[&1].paused);
        engine.shutdown();
    }

    /// Un executor qui suit un master de vitesse prend son tempo au lieu de celui du show.
    #[test]
    fn speed_masters_drive_the_chasers_that_follow_them() {
        let key = ParamKey { fixture: folie_fixture::FixtureId(1), parameter: 0 };
        let cue = |value: u16| CueState { values: HashMap::from([(key, value)]), ..Default::default() };
        let sequences: Sequences = HashMap::from([(1, Arc::new(vec![cue(1), cue(2), cue(3)]))]);
        let engine = spawn(EngineConfig { universes: 1, rate_hz: 200.0 }, Vec::new());
        let chaser = ChaserOptions { bpm: None, step_fade: 0.0, direction: ChaserDirection::Forward };
        let options = |speed_master| PlaybackOptions { chaser: Some(chaser), speed_master, ..Default::default() };
        engine.send(Command::SetTempo(6.0));
        engine.send(Command::SetSpeedMasters(vec![120.0, 60.0]));
        engine.send(Command::SetExecutorOptions(HashMap::from([(1, options(None))])));
        engine.send(Command::SetSequences(Arc::new(sequences)));
        let step = || engine.snapshot().executors[&1].step.unwrap();
        engine.send(Command::Go(1));
        std::thread::sleep(Duration::from_millis(300));
        assert!(step() < 0.1, "tempo du show, 10 s par pas : {}", step());

        engine.send(Command::SetExecutorOptions(HashMap::from([(1, options(Some(1)))])));
        let before = step();
        std::thread::sleep(Duration::from_millis(300));
        let advanced = step() - before;
        assert!(advanced > 0.15 && advanced < 0.6, "master 2 à 60 BPM, 1 s par pas : {advanced}");
        engine.shutdown();
    }

    /// Park : la valeur sort par-dessus le programmer et le Grand Master ; le Blackout la coupe.
    #[test]
    fn parked_values_win_over_everything_but_blackout() {
        use folie_fixture::{FixtureId, PatchedFixture, ofl};

        let json = include_str!("../../../library/martin/rush-mh-6-wash.json");
        let mh6 = Arc::new(ofl::parse(json, "martin/rush-mh-6-wash", "Martin").unwrap());
        let mut patch = Patch::default();
        let fixture = PatchedFixture { id: FixtureId(1), name: "MH6".into(), fixture_type: mh6, mode: 0, universe: 0, address: 1 };
        patch.add(fixture).unwrap();
        let dimmer = ParamKey { fixture: FixtureId(1), parameter: 1 };
        let last = Arc::new(StdMutex::new(None));
        let engine = spawn(
            EngineConfig { universes: 1, rate_hz: 200.0 },
            vec![OutputBinding { universe: 0, output: Box::new(Capture(last.clone())), guest: false }],
        );
        let out = |channel| {
            std::thread::sleep(Duration::from_millis(30));
            last.lock().unwrap().as_ref().unwrap().get(channel).unwrap()
        };
        engine.send(Command::SetPatch(Arc::new(patch)));
        engine.send(Command::SetAttribute { key: dimmer, value: 0xC800 });
        engine.send(Command::SetParked(HashMap::from([(dimmer, 0x4000)])));
        assert_eq!(out(2), 0x40, "le park passe devant le programmer");
        engine.send(Command::SetGrandMaster(0.0));
        assert_eq!(out(2), 0x40, "et devant le Grand Master");
        let snapshot = engine.snapshot();
        assert_eq!((snapshot.values[&dimmer], snapshot.parked[&dimmer]), (0x4000, 0x4000));
        engine.send(Command::Blackout(true));
        assert_eq!(out(2), 0, "le Blackout coupe tout");
        engine.send(Command::Blackout(false));
        engine.send(Command::SetGrandMaster(1.0));
        engine.send(Command::SetParked(HashMap::new()));
        assert_eq!(out(2), 0xC8, "libéré : le programmer revient");
        engine.shutdown();
    }

    /// Prog Time : une valeur du programmer attend son délai, glisse pendant son fondu, et
    /// un Clear en fondu la ramène à ce qui est dessous ; une valeur sans temps reste instantanée.
    #[test]
    fn programmer_values_fade_and_wait_their_delay() {
        use folie_fixture::{FixtureId, PatchedFixture, ofl};

        let json = include_str!("../../../library/martin/rush-mh-6-wash.json");
        let mh6 = Arc::new(ofl::parse(json, "martin/rush-mh-6-wash", "Martin").unwrap());
        let mut patch = Patch::default();
        let fixture = PatchedFixture { id: FixtureId(1), name: "MH6".into(), fixture_type: mh6, mode: 0, universe: 0, address: 1 };
        patch.add(fixture).unwrap();
        let dimmer = ParamKey { fixture: FixtureId(1), parameter: 1 };
        let engine = spawn(EngineConfig { universes: 1, rate_hz: 200.0 }, Vec::new());
        let value = |e: &EngineHandle| e.snapshot().values.get(&dimmer).copied().unwrap_or(0);
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        engine.send(Command::SetPatch(Arc::new(patch)));
        engine.send(Command::FadeAttribute { key: dimmer, value: Some(0xFF00), fade: 0.6, delay: 0.3 });
        wait(150);
        assert_eq!(value(&engine), 0, "pendant le délai, rien ne bouge");
        assert_eq!(engine.snapshot().attributes[&dimmer], 0xFF00, "le programmer tient déjà sa valeur");
        wait(450);
        let middle = value(&engine);
        assert!((0x2000..0xE000).contains(&middle), "à mi-fondu : {middle:#x}");
        wait(500);
        assert_eq!(value(&engine), 0xFF00, "fondu fini");

        engine.send(Command::ClearProgrammerTimed(HashMap::from([(dimmer, (0.6, 0.0))])));
        wait(300);
        let middle = value(&engine);
        assert!((0x2000..0xE000).contains(&middle), "Clear en fondu, à mi-chemin : {middle:#x}");
        assert!(engine.snapshot().attributes.is_empty(), "le programmer est déjà vide");
        wait(500);
        assert_eq!(value(&engine), 0, "revenu à la valeur par défaut");

        engine.send(Command::FadeAttribute { key: dimmer, value: Some(0x8000), fade: 5.0, delay: 0.0 });
        engine.send(Command::SetAttribute { key: dimmer, value: 0x4000 });
        wait(50);
        assert_eq!(value(&engine), 0x4000, "une valeur sans temps coupe le fondu");
        engine.shutdown();
    }
}
