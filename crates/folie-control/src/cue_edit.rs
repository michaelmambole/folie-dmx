//! Retoucher une cue comme sur grandMA2 : `At Cue 5` charge ses valeurs dans le
//! programmer (en blind aussi, pour préparer la suite sans toucher la scène), puis
//! `Update` réécrit dans la cue ce que le programmer y change.
//!
//! ```text
//! At Cue 5               valeurs propres de la cue 5 (ce qu'elle change elle-même)
//! At Cue 5 Tracking      état suivi complet de la cue 5 (hérité compris)
//! Fixture 1 At Cue 5     seulement les valeurs de la fixture 1
//! At Executor 3 Cue 5    la cue 5 de l'executor 3
//! Update                 la cue chargée, sinon la cue en cours de l'executor sélectionné
//! Update Cue 5           la cue 5 de l'executor sélectionné
//! ```

use std::collections::{BTreeMap, HashSet};
use std::ops::Bound;

use folie_fixture::{FeatureGroup, FixtureId, ParamKey, Patch, Target};
use folie_show::{CueNumber, CueValue, Preset, Sequence, executor_label};

use crate::{CommandError, Console, Outcome, invalid, plural};

type Values = BTreeMap<(FixtureId, String), CueValue>;

/// Ce que la séquence tient jusqu'à `upto` : `Included(5)`, l'état complet de la cue 5 ;
/// `Excluded(5)`, ce qu'elle reçoit des cues précédentes.
fn values_of(sequence: &Sequence, upto: Bound<CueNumber>) -> Values {
    let mut held = Values::new();
    for cue in sequence.cues.range((Bound::Unbounded, upto)).map(|(_, c)| c) {
        for (fixture, parameters) in &cue.values {
            for (name, value) in parameters {
                match value {
                    CueValue::Release => held.remove(&(*fixture, name.clone())),
                    value => held.insert((*fixture, name.clone()), *value),
                };
            }
        }
    }
    held
}

/// Valeur DMX d'une valeur de cue ; `None` pour un relâchement ou un preset disparu.
fn resolved(
    value: CueValue,
    fixture: FixtureId,
    parameter: &str,
    patch: &Patch,
    presets: &BTreeMap<(FeatureGroup, u32), Preset>,
) -> Option<u16> {
    match value {
        CueValue::Value(v) => Some(v),
        CueValue::Preset(family, number) => presets.get(&(family, number))?.value_for(patch, fixture, parameter),
        CueValue::Release => None,
    }
}

impl Console {
    fn sequence_of(&self, executor: u32) -> Result<&Sequence, CommandError> {
        match self.executor(executor) {
            Some((_, sequence)) => Ok(sequence),
            None => invalid(format!("l'executor {} n'a pas de séquence", executor_label(executor))),
        }
    }

    /// Cue chargée dans le programmer en cours (`At Cue 5`), si elle existe encore.
    pub fn loaded_cue(&self) -> Option<(u32, CueNumber)> {
        self.loaded_cue
            .filter(|(executor, number)| self.executor(*executor).is_some_and(|(_, s)| s.cues.contains_key(number)))
    }

    /// `At Cue 5` : les valeurs de la cue entrent dans le programmer, comme si on les
    /// tapait ; en blind, dans le programmer blind. `tracking` : l'état complet de la cue,
    /// hérité compris ; sinon ses valeurs propres (relâchements compris). `only` : les
    /// cibles dont on veut les valeurs ; sans, toute la cue, et ses fixtures sont sélectionnées.
    pub fn load_cue(
        &mut self,
        executor: Option<u32>,
        number: CueNumber,
        tracking: bool,
        only: Option<&[Target]>,
    ) -> Result<Outcome, CommandError> {
        let executor = executor.unwrap_or(self.selected_executor);
        let sequence = self.sequence_of(executor)?;
        let Some(cue) = sequence.cues.get(&number) else {
            return invalid(format!("la cue {number} n'existe pas sur l'executor {}", executor_label(executor)));
        };
        let values: Values = if tracking {
            values_of(sequence, Bound::Included(number))
        } else {
            cue.values
                .iter()
                .flat_map(|(fixture, parameters)| parameters.iter().map(|(name, value)| ((*fixture, name.clone()), *value)))
                .collect()
        };
        let cue_times = cue.param_times.clone();
        let wanted: Option<HashSet<ParamKey>> = only.map(|targets| {
            targets
                .iter()
                .flat_map(|t| {
                    self.show.patch.parameters_of(*t).into_iter().map(|(parameter, _)| ParamKey { fixture: t.fixture, parameter })
                })
                .collect()
        });

        let mut loaded = 0;
        let mut fixtures: Vec<FixtureId> = Vec::new();
        for ((fixture, name), value) in values {
            let Some(index) = self.show.patch.get(fixture).and_then(|f| f.mode().parameters.iter().position(|p| p.name == name))
            else {
                continue;
            };
            let key = ParamKey { fixture, parameter: index };
            if wanted.as_ref().is_some_and(|w| !w.contains(&key)) {
                continue;
            }
            // Les temps propres de la cue chargée reviennent avec ses valeurs.
            match cue_times.get(&fixture).and_then(|p| p.get(&name)) {
                Some(timing) => self.param_times.insert(key, *timing),
                None => self.param_times.remove(&key),
            };
            match value {
                CueValue::Release => {
                    self.origins.remove(&key);
                    self.programmer.remove(&key);
                    self.released.insert(key);
                    self.send_release(key);
                }
                value => {
                    let Some(dmx) = resolved(value, fixture, &name, &self.show.patch, &self.show.presets) else { continue };
                    self.released.remove(&key);
                    match value {
                        CueValue::Preset(family, preset) => self.origins.insert(key, (family, preset)),
                        _ => self.origins.remove(&key),
                    };
                    self.programmer.insert(key, dmx);
                    self.send_attribute(key, dmx);
                }
            }
            loaded += 1;
            if !fixtures.contains(&fixture) {
                fixtures.push(fixture);
            }
        }
        if loaded == 0 {
            return invalid(format!(
                "la cue {number} ne tient rien{}",
                if only.is_some() { " pour la sélection" } else { "" }
            ));
        }
        if only.is_none() {
            self.selection = fixtures.iter().map(|f| Target::whole(*f)).collect();
        }
        self.selection_used = true;
        self.loaded_cue = Some((executor, number));
        let what = if tracking { "état suivi" } else { "valeurs propres" };
        let blind = if self.blind { ", en blind" } else { "" };
        Ok(Outcome::info(format!(
            "Cue {number} de l'executor {} chargée ({what}{blind}) : {}, {} — Update pour l'enregistrer",
            executor_label(executor),
            plural(loaded, "valeur"),
            plural(fixtures.len(), "fixture"),
        )))
    }

    /// Cue visée par `Update` sans numéro : la cue chargée, sinon la cue en cours.
    fn update_target(&self, executor: Option<u32>) -> Result<(u32, CueNumber), CommandError> {
        if executor.is_none()
            && let Some(loaded) = self.loaded_cue()
        {
            return Ok(loaded);
        }
        let executor = executor.unwrap_or(self.selected_executor);
        let sequence = self.sequence_of(executor)?;
        let current = self.engine.snapshot().executors.get(&executor).and_then(|x| x.cue);
        match current.and_then(|i| sequence.cues.keys().nth(i)) {
            Some(number) => Ok((executor, *number)),
            None => invalid(format!(
                "aucune cue à mettre à jour : l'executor {} ne joue rien (chargez une cue avec At Cue 5, ou écrivez Update Cue 5)",
                executor_label(executor)
            )),
        }
    }

    /// `Update` : réécrit dans la cue les valeurs du programmer qui y changent quelque
    /// chose. Une valeur que la cue suit déjà telle quelle n'est pas écrite en dur : le
    /// tracking reste intact. Le programmer est gardé.
    /// Update, en « cue only » si la case est cochée.
    pub fn update_cue(&mut self, executor: Option<u32>, number: Option<CueNumber>) -> Result<Outcome, CommandError> {
        self.update_cue_with(executor, number, self.cue_only)
    }

    /// `cue_only` : la cue suivante garde ce qu'elle voyait (Update CueOnly).
    pub fn update_cue_with(&mut self, executor: Option<u32>, number: Option<CueNumber>, cue_only: bool) -> Result<Outcome, CommandError> {
        let (executor, number) = match number {
            Some(number) => (executor.unwrap_or(self.selected_executor), number),
            None => self.update_target(executor)?,
        };
        let sequence = self.sequence_of(executor)?;
        let Some(cue) = sequence.cues.get(&number) else {
            return invalid(format!("la cue {number} n'existe pas sur l'executor {}", executor_label(executor)));
        };
        if self.programmer.is_empty() && self.released.is_empty() && self.effects.is_empty() {
            return invalid("programmer vide : rien à mettre à jour");
        }
        let tracked = values_of(sequence, Bound::Excluded(number));

        // Ce que le programmer veut pour chaque paramètre.
        let mut wanted: Vec<(FixtureId, String, CueValue)> = Vec::new();
        for (key, value) in &self.programmer {
            let Some(parameter) = self.show.patch.get(key.fixture).and_then(|f| f.mode().parameters.get(key.parameter)) else {
                continue;
            };
            let value = match self.origins.get(key) {
                Some(&(family, preset)) if self.show.presets.contains_key(&(family, preset)) => CueValue::Preset(family, preset),
                _ => CueValue::Value(*value),
            };
            wanted.push((key.fixture, parameter.name.clone(), value));
        }
        for key in &self.released {
            if let Some(parameter) = self.show.patch.get(key.fixture).and_then(|f| f.mode().parameters.get(key.parameter)) {
                wanted.push((key.fixture, parameter.name.clone(), CueValue::Release));
            }
        }

        let (patch, presets) = (&self.show.patch, &self.show.presets);
        let same = |a: CueValue, b: CueValue, fixture: FixtureId, name: &str| {
            a == b
                || (a != CueValue::Release
                    && b != CueValue::Release
                    && resolved(a, fixture, name, patch, presets).is_some_and(|v| resolved(b, fixture, name, patch, presets) == Some(v)))
        };
        let (mut changed, mut added, mut kept) = (0, 0, 0);
        let mut writes = Vec::new();
        for (fixture, name, value) in wanted {
            let own = cue.values.get(&fixture).and_then(|p| p.get(&name)).copied();
            let inherited = tracked.get(&(fixture, name.clone())).copied();
            match own {
                Some(own) if same(own, value, fixture, &name) => kept += 1,
                Some(_) => {
                    changed += 1;
                    writes.push((fixture, name, value));
                }
                // Pas dans la cue : écrite seulement si elle change ce que la cue suit.
                None => match (inherited, value) {
                    (None, CueValue::Release) => kept += 1,
                    (Some(inherited), value) if same(inherited, value, fixture, &name) => kept += 1,
                    _ => {
                        added += 1;
                        writes.push((fixture, name, value));
                    }
                },
            }
        }
        let effects = (!self.effects.is_empty()).then(|| self.effects.clone());
        // Temps propres du programmer : réécrits s'ils diffèrent de ceux de la cue.
        let times: Vec<(FixtureId, String, folie_show::ParamTiming)> = self
            .stored_times()
            .into_iter()
            .flat_map(|(fixture, params)| params.into_iter().map(move |(name, timing)| (fixture, name, timing)))
            .filter(|(fixture, name, timing)| cue.param_times.get(fixture).and_then(|p| p.get(name)) != Some(timing))
            .collect();
        let timed = times.len();

        let label = executor_label(executor);
        if writes.is_empty() && effects.is_none() && times.is_empty() {
            return Ok(Outcome::info(format!(
                "Cue {number} de l'executor {label} : rien à mettre à jour, le programmer donne déjà ce que fait la cue"
            )));
        }
        let sequence_number = self.show.executors[&executor].sequence;
        let sequence = self.show.sequences.get_mut(&sequence_number).expect("séquence vérifiée plus haut");
        let before = crate::cue_copy::look_at(&sequence.cues, number);
        let cue = sequence.cues.get_mut(&number).expect("cue vérifiée plus haut");
        for (fixture, name, value) in writes {
            cue.values.entry(fixture).or_default().insert(name, value);
        }
        for (fixture, name, timing) in times {
            cue.param_times.entry(fixture).or_default().insert(name, timing);
        }
        if let Some(effects) = effects {
            cue.effects = Some(effects);
        }
        let protected = if cue_only {
            crate::cue_copy::protected_message(crate::cue_copy::protect_following(&mut sequence.cues, number, &before))
        } else {
            String::new()
        };
        self.sync_playback();

        let mut parts = Vec::new();
        if changed > 0 {
            parts.push(format!("{} changée{}", plural(changed, "valeur"), if changed > 1 { "s" } else { "" }));
        }
        if added > 0 {
            parts.push(format!("{} ajoutée{}", plural(added, "valeur"), if added > 1 { "s" } else { "" }));
        }
        if kept > 0 {
            parts.push(format!("{kept} déjà identique{} laissée{}", if kept > 1 { "s" } else { "" }, if kept > 1 { "s" } else { "" }));
        }
        if !self.effects.is_empty() {
            parts.push("effets remplacés".into());
        }
        if timed > 0 {
            parts.push(format!("{} écrit{}", plural(timed, "temps"), if timed > 1 { "s" } else { "" }));
        }
        Ok(Outcome::changed(format!("Cue {number} de l'executor {label} mise à jour : {}{protected}", parts.join(", "))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{console, dmx, run, settled};

    fn held(c: &Console, cue: u32, fixture: u32) -> Option<CueValue> {
        c.show.sequences[&1].cues[&CueNumber::whole(cue)].values.get(&FixtureId(fixture))?.get("Dimmer").copied()
    }

    /// Deux cues : la fixture 1 à 100 en cue 1 (suivie en cue 2), la fixture 2 à 50 en cue 2.
    fn two_cues() -> Console {
        let mut c = console();
        run(&mut c, "Fixture 1 At 100");
        run(&mut c, "Store Cue 1 Fade 0");
        run(&mut c, "ClearAll");
        run(&mut c, "Fixture 2 At 50");
        run(&mut c, "Store Cue 2 Fade 0");
        run(&mut c, "ClearAll");
        c
    }

    #[test]
    fn load_own_values_or_tracked_state() {
        let mut c = two_cues();
        let dimmer = |f| ParamKey { fixture: FixtureId(f), parameter: 1 };
        let outcome = run(&mut c, "At Cue 2");
        assert_eq!(outcome.message, "Cue 2 de l'executor 1 chargée (valeurs propres) : 1 valeur, 1 fixture — Update pour l'enregistrer");
        assert_eq!(c.programmer().keys().copied().collect::<Vec<_>>(), [dimmer(2)]);
        assert_eq!(c.selection(), [crate::command::fixture(2)], "ses fixtures sont sélectionnées");
        assert_eq!(c.loaded_cue(), Some((1, CueNumber::whole(2))));

        run(&mut c, "ClearAll");
        assert_eq!(c.loaded_cue(), None, "programmer vidé : plus de cue chargée");
        run(&mut c, "At Cue 2 Tracking");
        assert_eq!(c.programmer().len(), 2, "la fixture 1 suivie depuis la cue 1, la 2");
        assert_eq!(c.programmer()[&dimmer(1)], u16::MAX);

        // Avec une sélection, seulement ses valeurs.
        run(&mut c, "ClearAll");
        run(&mut c, "Fixture 1 At Cue 2 Tracking");
        assert_eq!(c.programmer().keys().copied().collect::<Vec<_>>(), [dimmer(1)]);
        assert!(c.execute("Fixture 3 At Cue 2").is_err(), "rien pour la fixture 3");
        assert!(c.execute("At Cue 9").is_err());
        assert!(c.execute("At Executor 5 Cue 1").is_err(), "executor vide");

        // Un relâchement de la cue est chargé comme tel.
        c.set_cue_value(CueNumber::whole(2), FixtureId(1), "Dimmer", CueValue::Release).unwrap();
        run(&mut c, "ClearAll");
        run(&mut c, "At Cue 2");
        assert!(c.released().contains(&dimmer(1)));
    }

    /// En blind, on charge la cue suivante, on la retouche et on l'enregistre sans que la scène bouge.
    #[test]
    fn retouch_next_cue_in_blind() {
        let mut c = two_cues();
        run(&mut c, "Go");
        assert_eq!(dmx(&c, 2), 255, "cue 1 sur scène");
        assert_eq!(dmx(&c, 16), 0);

        run(&mut c, "Blind");
        let outcome = run(&mut c, "At Cue 2");
        assert!(outcome.message.contains("en blind"), "{}", outcome.message);
        run(&mut c, "At 80");
        assert_eq!(dmx(&c, 16), 0, "blind : la scène ne bouge pas");
        let outcome = run(&mut c, "Update");
        assert_eq!(outcome.message, "Cue 2 de l'executor 1 mise à jour : 1 valeur changée");
        assert!(outcome.show_changed);
        let eighty = c.programmer()[&ParamKey { fixture: FixtureId(2), parameter: 1 }];
        assert_eq!(held(&c, 2, 2), Some(CueValue::Value(eighty)));
        assert_eq!(dmx(&c, 16), 0, "toujours la cue 1 sur scène");
        run(&mut c, "Blind Off");
        run(&mut c, "Go");
        assert_eq!(dmx(&c, 16), (eighty >> 8) as u8, "la cue 2 retouchée");
    }

    /// Update n'écrit pas en dur ce que la cue suit déjà ; une valeur nouvelle s'ajoute.
    #[test]
    fn update_respects_tracking() {
        let mut c = two_cues();
        run(&mut c, "At Cue 2 Tracking");
        let outcome = run(&mut c, "Update");
        assert!(outcome.message.contains("rien à mettre à jour"), "{}", outcome.message);
        assert!(!outcome.show_changed);
        assert_eq!(held(&c, 2, 1), None, "la fixture 1 reste suivie depuis la cue 1");

        run(&mut c, "Fixture 1 At 30");
        let outcome = run(&mut c, "Update");
        assert_eq!(outcome.message, "Cue 2 de l'executor 1 mise à jour : 1 valeur ajoutée, 1 déjà identique laissée");
        assert!(matches!(held(&c, 2, 1), Some(CueValue::Value(_))));
        assert_eq!(held(&c, 1, 1), Some(CueValue::Value(u16::MAX)), "la cue 1 n'a pas bougé");

        // Release : la cue cesse de tenir la fixture 2.
        run(&mut c, "Fixture 2 Release");
        run(&mut c, "Update Cue 2");
        assert_eq!(held(&c, 2, 2), Some(CueValue::Release));
    }

    /// Sans cue chargée, Update vise la cue en cours de l'executor sélectionné.
    #[test]
    fn update_defaults_to_the_current_cue() {
        let mut c = two_cues();
        run(&mut c, "Fixture 3 At 40");
        assert!(c.execute("Update").is_err(), "rien ne joue, rien de chargé");
        run(&mut c, "Go");
        run(&mut c, "Go");
        settled(&c);
        let outcome = run(&mut c, "Update");
        assert!(outcome.message.starts_with("Cue 2 de l'executor 1 mise à jour"), "{}", outcome.message);
        assert!(held(&c, 2, 3).is_some());
        assert_eq!(held(&c, 1, 3), None);

        // Update Cue 1 : explicite ; une valeur identique n'est pas réécrite.
        run(&mut c, "ClearAll");
        run(&mut c, "Fixture 1 At 100");
        assert!(run(&mut c, "Update Cue 1").message.contains("rien à mettre à jour"));
        assert!(c.execute("Update Cue 7").is_err());
        run(&mut c, "ClearAll");
        assert!(c.execute("Update Cue 1").is_err(), "programmer vide");
    }
}
