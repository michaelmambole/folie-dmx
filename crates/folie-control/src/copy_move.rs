//! Copy et Move de groupes, presets, macros et executors.
//!
//! ```text
//! Copy Group 3 At 7          le groupe 7 reçoit une copie du 3 (la case doit être libre)
//! Move Preset 4.1 At 5       le preset 4.1 devient le 4.5 ; si la case est prise, les deux s'échangent
//! Copy Macro 2 At 9
//! Move Executor 3 At 2.5     l'executor 3 de la page en cours va en place 5 de la page 2
//! ```
//!
//! Déplacer garde les liens : les cues et les effets qui jouent un preset suivent son
//! nouveau numéro ; un executor emporte sa séquence, sa macro et ses réactions au son.
//! Copier un executor copie aussi sa séquence : les deux se modifient ensuite séparément.
//! Les lignes de texte (macros, commandes « Au départ » des cues) ne sont pas réécrites.

use folie_fixture::FeatureGroup;
use folie_show::{CueValue, Step, executor_label, executor_place};

use crate::command::Slot;
use crate::cues::FADER_SLOTS;
use crate::{CommandError, Console, Outcome, invalid};

type PresetRef = (FeatureGroup, u32);

/// Ce qui occupe une place d'executor : une séquence et ses options, ou une macro.
#[derive(Clone, Copy)]
struct ExecutorContent {
    executor: Option<folie_show::Executor>,
    macro_number: Option<u32>,
}

impl Console {
    /// `Copy Group 3 At 7` et pareil pour les presets, macros, executors.
    pub fn copy_slot(&mut self, from: Slot, to: Slot) -> Result<Outcome, CommandError> {
        match (from, to) {
            (Slot::Group(a), Slot::Group(b)) => {
                let Some(group) = self.show.groups.get(&a).cloned() else { return invalid(format!("le groupe {a} n'existe pas")) };
                if a == b || self.show.groups.contains_key(&b) {
                    return invalid(format!("le groupe {b} existe déjà : Delete Group {b} d'abord, ou Move pour échanger"));
                }
                let message = format!("Groupe {a} « {} » copié en {b}", group.name);
                self.show.groups.insert(b, group);
                Ok(Outcome::changed(message))
            }
            (Slot::Preset(family, a), Slot::Preset(_, b)) => {
                let name = |n: u32| format!("{}.{n}", family.preset_number());
                let Some(preset) = self.show.presets.get(&(family, a)).cloned() else {
                    return invalid(format!("le preset {} n'existe pas", name(a)));
                };
                if a == b || self.show.presets.contains_key(&(family, b)) {
                    return invalid(format!("le preset {} existe déjà : Delete Preset {} d'abord, ou Move pour échanger", name(b), name(b)));
                }
                let message = format!("Preset {} « {} » copié en {}", name(a), preset.name, name(b));
                self.show.presets.insert((family, b), preset);
                Ok(Outcome::changed(message))
            }
            (Slot::Macro(a), Slot::Macro(b)) => {
                let Some(entry) = self.show.macros.get(&a).cloned() else { return invalid(format!("la macro {a} n'existe pas")) };
                if a == b || self.show.macros.contains_key(&b) {
                    return invalid(format!("la macro {b} existe déjà : Delete Macro {b} d'abord, ou Move pour échanger"));
                }
                let message = format!("Macro {a} « {} » copiée en {b}", entry.name);
                self.show.macros.insert(b, entry);
                Ok(Outcome::changed(message))
            }
            (Slot::Executor(a), Slot::Executor(b)) => {
                let (a, b) = (self.resolve_executor(a), self.resolve_executor(b));
                self.copy_executor(a, b)
            }
            _ => invalid("Copy : départ et arrivée de même sorte attendus"),
        }
    }

    /// `Move Group 3 At 7` : si la case d'arrivée est prise, les deux s'échangent.
    pub fn move_slot(&mut self, from: Slot, to: Slot) -> Result<Outcome, CommandError> {
        match (from, to) {
            (Slot::Group(a), Slot::Group(b)) => {
                let Some(group) = self.show.groups.remove(&a) else { return invalid(format!("le groupe {a} n'existe pas")) };
                let name = group.name.clone();
                let swapped = swap_in(&mut self.show.groups, a, b, group);
                Ok(Outcome::changed(moved("Groupe", &a.to_string(), &name, &b.to_string(), swapped)))
            }
            (Slot::Preset(family, a), Slot::Preset(_, b)) => {
                let label = |n: u32| format!("{}.{n}", family.preset_number());
                let Some(preset) = self.show.presets.remove(&(family, a)) else {
                    return invalid(format!("le preset {} n'existe pas", label(a)));
                };
                let name = preset.name.clone();
                let swapped = swap_in(&mut self.show.presets, (family, a), (family, b), preset);
                self.rename_preset_refs((family, a), (family, b), swapped.is_some());
                self.sync_playback();
                Ok(Outcome::changed(moved("Preset", &label(a), &name, &label(b), swapped)))
            }
            (Slot::Macro(a), Slot::Macro(b)) => {
                let Some(entry) = self.show.macros.remove(&a) else { return invalid(format!("la macro {a} n'existe pas")) };
                let name = entry.name.clone();
                let swapped = swap_in(&mut self.show.macros, a, b, entry);
                // Les executors qui lançaient la macro la suivent.
                for number in self.show.macro_executors.values_mut() {
                    if *number == a {
                        *number = b;
                    } else if *number == b && swapped.is_some() {
                        *number = a;
                    }
                }
                Ok(Outcome::changed(moved("Macro", &a.to_string(), &name, &b.to_string(), swapped)))
            }
            (Slot::Executor(a), Slot::Executor(b)) => {
                let (a, b) = (self.resolve_executor(a), self.resolve_executor(b));
                self.move_executor(a, b)
            }
            _ => invalid("Move : départ et arrivée de même sorte attendus"),
        }
    }

    /// Les cues, effets et programmers qui jouent le preset `a` jouent `b` ; avec `swap`,
    /// ceux qui jouaient `b` jouent `a`.
    fn rename_preset_refs(&mut self, a: PresetRef, b: PresetRef, swap: bool) {
        let map = |r: PresetRef| {
            if r == a {
                Some(b)
            } else if swap && r == b {
                Some(a)
            } else {
                None
            }
        };
        let fix_steps = |steps: &mut Vec<Step>| {
            for step in steps {
                if let Step::Preset(family, number) = step
                    && let Some((f, n)) = map((*family, *number))
                {
                    *step = Step::Preset(f, n);
                }
            }
        };
        for sequence in self.show.sequences.values_mut() {
            for cue in sequence.cues.values_mut() {
                for value in cue.values.values_mut().flat_map(|p| p.values_mut()) {
                    if let CueValue::Preset(family, number) = value
                        && let Some((f, n)) = map((*family, *number))
                    {
                        *value = CueValue::Preset(f, n);
                    }
                }
                for effect in cue.effects.iter_mut().flatten() {
                    fix_steps(&mut effect.steps);
                }
            }
        }
        for effect in self.show.effect_pool.values_mut() {
            fix_steps(&mut effect.steps);
        }
        for effect in self.effects.iter_mut().chain(self.stash.effects.iter_mut()) {
            fix_steps(&mut effect.steps);
        }
        for origin in self.origins.values_mut().chain(self.stash.origins.values_mut()) {
            if let Some(r) = map(*origin) {
                *origin = r;
            }
        }
    }

    fn executor_content(&self, id: u32) -> Option<ExecutorContent> {
        let content = ExecutorContent {
            executor: self.show.executors.get(&id).copied(),
            macro_number: self.show.macro_executors.get(&id).copied(),
        };
        (content.executor.is_some() || content.macro_number.is_some()).then_some(content)
    }

    fn put_executor(&mut self, id: u32, content: Option<ExecutorContent>) {
        self.show.executors.remove(&id);
        self.show.macro_executors.remove(&id);
        if let Some(content) = content {
            if let Some(x) = content.executor {
                self.show.executors.insert(id, x);
            }
            if let Some(m) = content.macro_number {
                self.show.macro_executors.insert(id, m);
            }
        }
    }

    /// Un executor qui joue ne change pas de place : on l'éteint d'abord.
    fn check_not_playing(&self, id: u32) -> Result<(), CommandError> {
        let playing = self.engine.snapshot().executors.get(&id).is_some_and(|s| s.cue.is_some());
        if playing {
            return invalid(format!("l'executor {} joue : Off d'abord", executor_label(id)));
        }
        Ok(())
    }

    /// Faders plus larges qui recouvriraient une autre place, deux executors fixés à la
    /// même place : la disposition des executors ne tient pas.
    fn layout_problem(&self) -> Option<String> {
        for (&id, x) in &self.show.executors {
            let slot = executor_place(id).1;
            let width = x.options.width() as u32;
            if width > 1 {
                if slot + width - 1 > FADER_SLOTS {
                    return Some(format!(
                        "l'executor {} a {width} faders : pas la place en {slot}, la rangée à faders s'arrête à {FADER_SLOTS}",
                        executor_label(id)
                    ));
                }
                if let Some(other) = (id + 1..id + width).find(|e| self.executor_used(*e)) {
                    return Some(format!("les faders de l'executor {} recouvriraient l'executor {}", executor_label(id), executor_label(other)));
                }
            }
            if x.options.fixed
                && let Some(other) = self.show.executors.iter().find(|(o, ox)| **o != id && ox.options.fixed && executor_place(**o).1 == slot)
            {
                return Some(format!("les executors {} et {} seraient fixés à la même place", executor_label(id), executor_label(*other.0)));
            }
        }
        None
    }

    fn copy_executor(&mut self, a: u32, b: u32) -> Result<Outcome, CommandError> {
        let Some(mut content) = self.executor_content(a) else { return invalid(format!("l'executor {} est vide", executor_label(a))) };
        if a == b || self.executor_used(b) {
            return invalid(format!("l'executor {} est pris : videz-le d'abord, ou Move pour échanger", executor_label(b)));
        }
        self.check_not_covered(b)?;
        // Sa propre séquence : les deux executors se modifient ensuite séparément.
        let mut copied_sequence = None;
        if let Some(x) = content.executor.as_mut()
            && let Some(sequence) = self.show.sequences.get(&x.sequence).cloned()
        {
            let number = self.show.sequences.keys().next_back().map_or(1, |n| n + 1);
            self.show.sequences.insert(number, sequence);
            x.sequence = number;
            copied_sequence = Some(number);
        }
        self.put_executor(b, Some(content));
        if let Some(problem) = self.layout_problem() {
            self.put_executor(b, None);
            if let Some(number) = copied_sequence {
                self.show.sequences.remove(&number);
            }
            return invalid(problem);
        }
        self.sync_playback();
        Ok(Outcome::changed(format!("Executor {} copié en {}", executor_label(a), executor_label(b))))
    }

    fn move_executor(&mut self, a: u32, b: u32) -> Result<Outcome, CommandError> {
        let Some(content) = self.executor_content(a) else { return invalid(format!("l'executor {} est vide", executor_label(a))) };
        if a == b {
            return invalid(format!("l'executor {} est déjà à cette place", executor_label(a)));
        }
        let other = self.executor_content(b);
        self.check_not_playing(a)?;
        if other.is_some() {
            self.check_not_playing(b)?;
        }
        let before = (self.show.executors.clone(), self.show.macro_executors.clone());
        self.put_executor(a, other);
        self.put_executor(b, Some(content));
        if let Some(problem) = self.layout_problem().or_else(|| self.covered_by(b).map(|w| covered(b, w))) {
            (self.show.executors, self.show.macro_executors) = before;
            return invalid(problem);
        }
        let swap = other.is_some();
        let map = |e: u32| {
            if e == a {
                Some(b)
            } else if swap && e == b {
                Some(a)
            } else {
                None
            }
        };
        for reaction in &mut self.show.sound.reactions {
            if let Some(e) = map(reaction.executor) {
                reaction.executor = e;
            }
        }
        if let Some(e) = map(self.selected_executor) {
            self.selected_executor = e;
        }
        if let Some((executor, _)) = self.loaded_cue.as_mut()
            && let Some(e) = map(*executor)
        {
            *executor = e;
        }
        self.sync_playback();
        let (a, b) = (executor_label(a), executor_label(b));
        Ok(Outcome::changed(if swap {
            format!("Executors {a} et {b} échangés")
        } else {
            format!("Executor {a} déplacé en {b}")
        }))
    }
}

fn covered(executor: u32, wide: u32) -> String {
    format!("la place de l'executor {} est prise par les faders de l'executor {}", executor_label(executor), executor_label(wide))
}

/// Pose `value` en `to` ; ce qui y était part à la place de `from`, et est rendu.
fn swap_in<K: Ord + Copy, V>(map: &mut std::collections::BTreeMap<K, V>, from: K, to: K, value: V) -> Option<()> {
    let previous = map.insert(to, value);
    previous.map(|p| {
        map.insert(from, p);
    })
}

fn moved(what: &str, from: &str, name: &str, to: &str, swapped: Option<()>) -> String {
    match swapped {
        Some(()) => format!("{what} {from} « {name} » échangé avec le {to}"),
        None => format!("{what} {from} « {name} » déplacé en {to}"),
    }
}

#[cfg(test)]
mod tests {
    use crate::tests::console;

    #[test]
    fn copies_and_moves_groups_presets_macros() {
        let mut c = console();
        c.execute("Fixture 1 Thru 2").unwrap();
        c.execute("Store Group 3 \"Cour\"").unwrap();
        c.execute("At 50").unwrap();
        c.execute("Store Preset 1.1 \"Mi\"").unwrap();
        c.execute("ClearAll").unwrap();
        c.execute("Fixture 1 Thru 2").unwrap();
        c.execute("Preset 1.1").unwrap();
        c.execute("Store Cue 1").unwrap();

        assert!(c.execute("Copy Group 3 At 7").unwrap().message.contains("copié en 7"));
        assert_eq!(c.show.groups[&7].name, "Cour");
        assert!(c.execute("Copy Group 3 At 7").is_err(), "case prise");

        // Le preset déplacé : la cue qui le jouait suit.
        c.execute("Move Preset 1.1 At 4").unwrap();
        assert!(c.show.presets.contains_key(&(folie_fixture::FeatureGroup::Dimmer, 4)));
        let cue = c.show.sequences.values().next().unwrap().cues.values().next().unwrap();
        assert!(!cue.values.is_empty());
        assert!(cue.values.values().flat_map(|v| v.values()).all(|v| *v == folie_show::CueValue::Preset(folie_fixture::FeatureGroup::Dimmer, 4)));
        assert!(c.execute("Move Preset 1.4 At 2.1").is_err(), "pas de changement de famille");

        // Échange de deux groupes.
        c.execute("Fixture 3").unwrap();
        c.execute("Store Group 1 \"Seul\"").unwrap();
        assert!(c.execute("Move Group 1 At 3").unwrap().message.contains("échangé"));
        assert_eq!(c.show.groups[&3].name, "Seul");
        assert_eq!(c.show.groups[&1].name, "Cour");

        c.execute("Store Macro 2 \"Ballet\"").unwrap();
        c.execute("Copy Macro 2 At 9").unwrap();
        c.execute("Move Macro 9 At 5").unwrap();
        assert_eq!(c.show.macros.keys().copied().collect::<Vec<_>>(), vec![2, 5]);

        c.execute("Oops").unwrap();
        assert_eq!(c.show.macros.keys().copied().collect::<Vec<_>>(), vec![2, 9], "Oops annule le Move");
    }

    #[test]
    fn copies_and_moves_executors() {
        let mut c = console();
        c.execute("Fixture 1 At 100").unwrap();
        c.execute("Store Executor 3").unwrap();
        c.execute("ClearAll").unwrap();
        c.execute("Fixture 2 At 100").unwrap();
        c.execute("Store Executor 4").unwrap();

        c.execute("Copy Executor 3 At 6").unwrap();
        let (s3, s6) = (c.show.executors[&3].sequence, c.show.executors[&6].sequence);
        assert_ne!(s3, s6, "la copie a sa propre séquence");
        assert_eq!(c.show.sequences[&s3].cues, c.show.sequences[&s6].cues);
        assert!(c.execute("Copy Executor 3 At 4").is_err(), "place prise");

        c.execute("Move Executor 3 At 2.5").unwrap();
        assert!(!c.show.executors.contains_key(&3));
        assert_eq!(c.show.executors[&105].sequence, s3);

        let s4 = c.show.executors[&4].sequence;
        assert!(c.execute("Move Executor 4 At 6").unwrap().message.contains("échangés"));
        assert_eq!(c.show.executors[&6].sequence, s4);
        assert_eq!(c.show.executors[&4].sequence, s6);

        // Un executor qui joue ne bouge pas.
        c.execute("Go Executor 4").unwrap();
        crate::tests::settled(&c);
        assert!(c.execute("Move Executor 4 At 8").is_err());
    }
}
