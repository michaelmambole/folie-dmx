//! Effets du programmer et tempo.

use std::time::{Duration, Instant};

use folie_engine::{Command as EngineCommand, EffectInstance, EffectLine as EngineLine, Rate, Waveform as EngineWave};
use std::collections::BTreeMap;

use folie_fixture::{FeatureGroup, ParamKey, Patch};
use folie_show::{DEFAULT_TEMPO, Effect, EffectRate, Preset, SPEED_MASTERS, Step, Waveform, effects::templates};

use crate::{CommandError, Console, Outcome, invalid};

/// Identifiants des effets du programmer, à l'écart de ceux des cues.
pub(crate) const PROGRAMMER_IDS: u64 = 1 << 62;

/// Au-delà, un tap recommence une nouvelle mesure du tempo.
const TAP_TIMEOUT: Duration = Duration::from_secs(2);

/// Forme d'onde du moteur, qui sait la calculer.
pub fn waveform(w: Waveform) -> EngineWave {
    match w {
        Waveform::Sine => EngineWave::Sine,
        Waveform::RampUp => EngineWave::RampUp,
        Waveform::RampDown => EngineWave::RampDown,
        Waveform::Square => EngineWave::Square,
        Waveform::Triangle => EngineWave::Triangle,
        Waveform::Random => EngineWave::Random,
    }
}

fn percent(p: f32) -> u16 {
    (p.clamp(0.0, 100.0) / 100.0 * u16::MAX as f32).round() as u16
}

/// Presets du show, pour les pas qui en citent.
pub type Presets = BTreeMap<(FeatureGroup, u32), Preset>;

/// Traduit un effet en paramètres concrets : pour chaque cible, les paramètres
/// de l'attribut visé, avec la phase de la cible et celle de la ligne. Les pas
/// deviennent une ligne de plus, avec la valeur de chaque paramètre à chaque pas.
pub fn instance(effect: &Effect, id: u64, patch: &Patch, presets: &Presets) -> EffectInstance {
    let mut lines: Vec<EngineLine> = effect
        .lines
        .iter()
        .map(|line| {
            let params = effect
                .targets
                .iter()
                .enumerate()
                .flat_map(|(index, target)| {
                    let phase = effect.phase_of(index) + line.phase / 360.0;
                    patch
                        .parameters_of(*target)
                        .into_iter()
                        .filter(|(_, p)| p.attribute == line.attribute)
                        .map(move |(parameter, _)| (ParamKey { fixture: target.fixture, parameter }, phase))
                })
                .collect();
            // Relatif : écarts signés autour de la valeur en cours ; sinon valeurs de 0 à 100 %.
            let level = |p: f32| {
                if line.relative { (p.clamp(-100.0, 100.0) / 100.0 * u16::MAX as f32).round() as i32 } else { percent(p) as i32 }
            };
            EngineLine {
                waveform: waveform(line.waveform),
                low: level(line.low),
                high: level(line.high),
                relative: line.relative,
                duty: line.duty.clamp(1.0, 99.0) / 100.0,
                params,
                steps: Vec::new(),
                transition: 0.0,
                curve: false,
            }
        })
        .collect();
    if let Some(line) = step_line(effect, patch, presets) {
        lines.push(line);
    }
    let rate = match effect.rate {
        EffectRate::Hz(hz) => Rate::Hz(hz),
        EffectRate::Beats(beats) => Rate::Beats(beats),
    };
    EffectInstance { id, rate, lines, fade_in: effect.fade_in, fade_out: effect.fade_out }
}

/// Valeur d'un pas pour un paramètre d'une fixture ; `None` si le pas ne le touche pas.
fn step_value(step: &Step, patch: &Patch, presets: &Presets, key: ParamKey, parameter: &folie_fixture::Parameter) -> Option<u16> {
    match step {
        Step::Preset(family, number) => presets.get(&(*family, *number))?.value_for(patch, key.fixture, &parameter.name),
        Step::Values(values) => values.iter().find(|(a, _)| *a == parameter.attribute).map(|(_, v)| percent(*v)),
    }
}

/// Ligne des pas : chaque paramètre touché par au moins un pas, avec sa valeur à chaque pas.
fn step_line(effect: &Effect, patch: &Patch, presets: &Presets) -> Option<EngineLine> {
    if effect.steps.len() < 2 {
        return None;
    }
    let (mut params, mut steps) = (Vec::new(), Vec::new());
    for (index, target) in effect.targets.iter().enumerate() {
        let phase = effect.phase_of(index);
        for (parameter_index, parameter) in patch.parameters_of(*target) {
            let key = ParamKey { fixture: target.fixture, parameter: parameter_index };
            let values: Vec<Option<u16>> = effect.steps.iter().map(|s| step_value(s, patch, presets, key, parameter)).collect();
            if values.iter().any(Option::is_some) {
                params.push((key, phase));
                steps.push(values);
            }
        }
    }
    Some(EngineLine {
        waveform: EngineWave::Sine,
        low: 0,
        high: 0,
        relative: false,
        duty: 0.5,
        params,
        steps,
        transition: effect.transition.clamp(0.0, 100.0) / 100.0,
        curve: effect.curve,
    })
}

/// Mesure du tempo par taps successifs.
#[derive(Debug, Default)]
pub struct TapTempo {
    taps: Vec<Instant>,
}

impl TapTempo {
    /// Enregistre un tap ; renvoie le tempo dès qu'il y a deux taps rapprochés.
    pub fn tap(&mut self, now: Instant) -> Option<f32> {
        if self.taps.last().is_some_and(|last| now.saturating_duration_since(*last) > TAP_TIMEOUT) {
            self.taps.clear();
        }
        self.taps.push(now);
        // Les 4 derniers intervalles suffisent et suivent un tempo qui bouge.
        let start = self.taps.len().saturating_sub(5);
        let taps = &self.taps[start..];
        if taps.len() < 2 {
            return None;
        }
        let span = taps[taps.len() - 1].saturating_duration_since(taps[0]).as_secs_f32();
        let bpm = 60.0 * (taps.len() - 1) as f32 / span;
        bpm.is_finite().then(|| bpm.clamp(1.0, 999.0))
    }
}

impl Console {
    pub fn programmer_effects(&self) -> &[Effect] {
        &self.effects
    }

    /// Pour la fenêtre Effets ; appeler [`Console::effects_changed`] ensuite.
    pub fn programmer_effects_mut(&mut self) -> &mut Vec<Effect> {
        &mut self.effects
    }

    pub fn effects_changed(&self) {
        let instances = self
            .effects
            .iter()
            .enumerate()
            .map(|(i, e)| instance(e, PROGRAMMER_IDS + i as u64, &self.show.patch, &self.show.presets))
            .collect();
        self.send_programmer(EngineCommand::SetProgrammerEffects(instances));
    }

    /// Lance l'effet modèle n° `number` (à partir de 1) sur la sélection.
    pub fn apply_effect(&mut self, number: u32) -> Result<Outcome, CommandError> {
        let all = templates();
        let Some(template) = number.checked_sub(1).and_then(|i| all.get(i as usize)) else {
            return invalid(format!("l'effet {number} n'existe pas (1 à {})", all.len()));
        };
        self.launch(template.clone())
    }

    /// Lance un effet (modèle ou du pool) sur la sélection, dans le programmer. Fan et
    /// Wings, s'ils ne sont pas au réglage de départ, donnent sa forme à l'éventail.
    fn launch(&mut self, mut effect: Effect) -> Result<Outcome, CommandError> {
        if self.selection.is_empty() {
            return invalid("aucune sélection");
        }
        effect.targets = self.selection.clone();
        let spreading = self.spreading();
        let shaped = if spreading.is_default() {
            String::new()
        } else {
            effect.fan = spreading.shape;
            effect.wings = u32::from(spreading.wings);
            format!(" ({})", spreading.describe())
        };
        let name = effect.name.clone();
        self.effects.push(effect);
        self.effects_changed();
        self.selection_used = true;
        Ok(Outcome::info(format!("Effet « {name} » sur {} cible(s){shaped}", self.selection.len())))
    }

    /// « Au pool » : l'effet du programmer, sans ses cibles, dans la première case libre.
    pub fn store_effect_in_pool(&mut self, index: usize) -> Result<Outcome, CommandError> {
        let Some(effect) = self.effects.get(index) else { return invalid("cet effet n'est plus dans le programmer") };
        let mut effect = effect.clone();
        effect.targets.clear();
        let number = (1..).find(|n| !self.show.effect_pool.contains_key(n)).expect("toujours une case libre");
        let name = effect.name.clone();
        self.show.effect_pool.insert(number, effect);
        Ok(Outcome::changed(format!("Effet « {name} » enregistré dans Mes effets ({number})")))
    }

    /// Relance un effet du pool sur la sélection.
    pub fn apply_pool_effect(&mut self, number: u32) -> Result<Outcome, CommandError> {
        let Some(effect) = self.show.effect_pool.get(&number).cloned() else {
            return invalid(format!("Mes effets : la case {number} est vide"));
        };
        self.launch(effect)
    }

    pub fn rename_pool_effect(&mut self, number: u32, name: String) -> Result<Outcome, CommandError> {
        let Some(effect) = self.show.effect_pool.get_mut(&number) else {
            return invalid(format!("Mes effets : la case {number} est vide"));
        };
        effect.name = name.clone();
        Ok(Outcome::changed(format!("Mes effets {number} renommé « {name} »")))
    }

    pub fn delete_pool_effect(&mut self, number: u32) -> Result<Outcome, CommandError> {
        match self.show.effect_pool.remove(&number) {
            Some(effect) => Ok(Outcome::changed(format!("Effet « {} » retiré de Mes effets", effect.name))),
            None => invalid(format!("Mes effets : la case {number} est vide")),
        }
    }

    /// `Step …` : agit sur les pas du dernier effet lancé dans le programmer.
    pub fn step_command(&mut self, step: crate::command::StepCommand) -> Result<Outcome, CommandError> {
        use crate::command::StepCommand;
        let Some(index) = self.effects.len().checked_sub(1) else {
            return invalid("aucun effet dans le programmer : lancez-en un d'abord (Effect 8)");
        };
        if step == StepCommand::Programmer {
            return self.add_effect_step_from_programmer(index);
        }
        let effect = &mut self.effects[index];
        let name = effect.name.clone();
        let message = match step {
            StepCommand::Programmer => unreachable!(),
            StepCommand::Preset(family, number) => {
                let Some(preset) = self.show.presets.get(&(family, number)) else {
                    return invalid(format!("le preset {}.{number} n'existe pas", family.preset_number()));
                };
                effect.steps.push(Step::Preset(family, number));
                let label = if preset.name.is_empty() { String::new() } else { format!(" « {} »", preset.name) };
                format!("Pas {} de « {name} » : preset {}.{number}{label}", effect.steps.len(), family.preset_number())
            }
            StepCommand::Delete(number) => {
                let count = effect.steps.len();
                if number == 0 || number as usize > count {
                    return invalid(format!("« {name} » n'a pas de pas {number} ({count} pas)"));
                }
                effect.steps.remove(number as usize - 1);
                format!("Pas {number} retiré de « {name} »")
            }
            StepCommand::Transition(percent) => {
                effect.transition = percent;
                format!("« {name} » : transition {percent} %")
            }
            StepCommand::Off => {
                effect.steps.clear();
                format!("« {name} » : plus aucun pas")
            }
        };
        self.effects_changed();
        Ok(Outcome::info(message))
    }

    /// Ajoute à l'effet n° `index` un pas fait des valeurs du programmer sur ses cibles :
    /// une valeur par attribut, prise sur la première cible qui en a.
    pub fn add_effect_step_from_programmer(&mut self, index: usize) -> Result<Outcome, CommandError> {
        let Some(effect) = self.effects.get(index) else { return invalid("cet effet n'est plus dans le programmer") };
        let mut values: Vec<(folie_fixture::Attribute, f32)> = Vec::new();
        for target in &effect.targets {
            for (parameter_index, parameter) in self.show.patch.parameters_of(*target) {
                let key = ParamKey { fixture: target.fixture, parameter: parameter_index };
                let Some(value) = self.programmer.get(&key) else { continue };
                if !values.iter().any(|(a, _)| *a == parameter.attribute) {
                    values.push((parameter.attribute.clone(), *value as f32 / u16::MAX as f32 * 100.0));
                }
            }
        }
        if values.is_empty() {
            return invalid("le programmer ne tient aucune valeur pour les cibles de cet effet");
        }
        let effect = &mut self.effects[index];
        effect.steps.push(Step::Values(values));
        let count = effect.steps.len();
        let name = effect.name.clone();
        self.effects_changed();
        Ok(Outcome::info(format!("Pas {count} de « {name} » : les valeurs du programmer")))
    }

    pub fn remove_effect(&mut self, index: usize) {
        if index < self.effects.len() {
            self.effects.remove(index);
            self.effects_changed();
        }
    }

    pub fn tempo(&self) -> f32 {
        self.show.tempo
    }

    pub fn set_tempo(&mut self, bpm: f32) -> Outcome {
        self.show.tempo = bpm.clamp(1.0, 999.0);
        self.engine.send(EngineCommand::SetTempo(self.show.tempo));
        Outcome::changed(format!("Tempo {:.1} BPM", self.show.tempo))
    }

    pub fn tap_tempo(&mut self) -> Option<Outcome> {
        let bpm = self.taps.tap(Instant::now())?;
        Some(self.set_tempo(bpm))
    }

    /// Tempo du master de vitesse `master` (1 à 4).
    pub fn speed_master(&self, master: usize) -> Option<f32> {
        self.show.speed_masters.get(master.checked_sub(1)?).copied()
    }

    /// `Speed 2 At 96` : tempo d'un master de vitesse (1 à 4).
    pub fn set_speed_master(&mut self, master: usize, bpm: f32) -> Result<Outcome, CommandError> {
        let Some(slot) = master.checked_sub(1).and_then(|m| self.show.speed_masters.get_mut(m)) else {
            return invalid(format!("master de vitesse {master} inexistant (1 à {SPEED_MASTERS})"));
        };
        *slot = if bpm.is_finite() { bpm.clamp(1.0, 999.0) } else { DEFAULT_TEMPO };
        let bpm = *slot;
        self.send_speed_masters();
        Ok(Outcome::changed(format!("Master de vitesse {master} à {bpm:.1} BPM")))
    }

    /// Tap sur un master de vitesse : à partir de la deuxième frappe.
    pub fn tap_speed_master(&mut self, master: usize) -> Option<Outcome> {
        let taps = self.master_taps.get_mut(master.checked_sub(1)?)?;
        let bpm = taps.tap(Instant::now())?;
        self.set_speed_master(master, bpm).ok()
    }

    pub(crate) fn send_speed_masters(&self) {
        self.engine.send(EngineCommand::SetSpeedMasters(self.show.speed_masters.to_vec()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tap_tempo_measures_and_resets() {
        let mut tap = TapTempo::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(tap.tap(at(0)), None);
        assert_eq!(tap.tap(at(500)), Some(120.0));
        assert_eq!(tap.tap(at(1000)), Some(120.0));
        // Longue pause : on repart à zéro.
        assert_eq!(tap.tap(at(5000)), None);
        let bpm = tap.tap(at(5400)).unwrap();
        assert!((bpm - 150.0).abs() < 0.01, "{bpm}");
    }
}
