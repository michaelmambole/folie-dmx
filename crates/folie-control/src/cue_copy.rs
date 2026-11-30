//! Copy et Move de cues, en respectant le tracking.
//!
//! ```text
//! Copy Cue 3 At 5             la cue 5 a l'aspect de la cue 3 ; les cues après 5 gardent le leur
//! Move Cue 3 At 2.5           la cue 3 devient la 2.5, avec son aspect ; les autres gardent le leur
//! Copy Cue 3 At 5 Tracking    les changements de la nouvelle cue se propagent aux suivantes
//! ```
//!
//! Une cue ne mémorise que ce qui change : copiée ou déplacée telle quelle, elle n'aurait
//! plus le même aspect à sa nouvelle place, et les cues qui la suivent changeraient aussi.
//! La cue arrivée prend donc l'état complet de la cue d'origine (seules les valeurs
//! différentes de ce qu'elle reçoit y sont écrites). Pour les cues qui suivent, sauf avec
//! `Tracking`, la première cue après chaque changement reçoit en dur ce qu'elle voyait
//! avant (comme « Cue Only » sur la grandMA2).

use std::collections::BTreeMap;
use std::ops::Bound;

use folie_fixture::FixtureId;
use folie_show::{Cue, CueNumber, CueValue, Sequence};

use crate::{CommandError, Console, Outcome, invalid};

type Values = BTreeMap<(FixtureId, String), CueValue>;

/// Ce que tient la séquence jusqu'à `upto` (relâchés retirés).
fn held(cues: &BTreeMap<CueNumber, Cue>, upto: Bound<CueNumber>) -> Values {
    let mut held = Values::new();
    for cue in cues.range((Bound::Unbounded, upto)).map(|(_, c)| c) {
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

/// Valeurs à écrire pour passer de `from` à `to` : ce qui change, et des relâchements
/// pour ce que `to` ne tient plus.
fn difference(from: &Values, to: &Values) -> Values {
    let mut changes: Values = to.iter().filter(|(k, v)| from.get(*k) != Some(*v)).map(|(k, v)| (k.clone(), *v)).collect();
    for key in from.keys().filter(|k| !to.contains_key(*k)) {
        changes.insert(key.clone(), CueValue::Release);
    }
    changes
}

/// La première cue après `after` garde ce qu'elle voyait (`seen`) pour chaque paramètre
/// dont la valeur reçue a changé, sauf ceux qu'elle écrit elle-même.
fn keep_next(cues: &mut BTreeMap<CueNumber, Cue>, after: CueNumber, seen: &Values, now: &Values) -> usize {
    let Some((_, next)) = cues.range_mut((Bound::Excluded(after), Bound::Unbounded)).next() else { return 0 };
    let mut written = 0;
    for ((fixture, name), value) in difference(now, seen) {
        if let std::collections::btree_map::Entry::Vacant(entry) = next.values.entry(fixture).or_default().entry(name) {
            entry.insert(value);
            written += 1;
        }
    }
    next.values.retain(|_, p| !p.is_empty());
    written
}

/// Pose à `to` une cue qui a l'aspect `look`, faite d'après `model` (nom, temps, effets…).
/// Renvoie le nombre de valeurs écrites dans la cue suivante pour garder son aspect.
fn place(cues: &mut BTreeMap<CueNumber, Cue>, to: CueNumber, model: Cue, look: &Values, keep: bool) -> usize {
    let before = held(cues, Bound::Excluded(to));
    let seen_by_next = held(cues, Bound::Included(to));
    let mut cue = model;
    cue.values = BTreeMap::new();
    cue.timecode = None;
    for ((fixture, name), value) in difference(&before, look) {
        cue.values.entry(fixture).or_default().insert(name, value);
    }
    cues.insert(to, cue);
    if keep { keep_next(cues, to, &seen_by_next, look) } else { 0 }
}

/// `Copy Cue from At to` sur une séquence.
pub fn copy_cue(sequence: &mut Sequence, from: CueNumber, to: CueNumber, keep: bool) -> Result<usize, String> {
    let Some(model) = sequence.cues.get(&from).cloned() else { return Err(format!("la cue {from} n'existe pas")) };
    if sequence.cues.contains_key(&to) {
        return Err(format!("la cue {to} existe déjà : choisir un numéro libre"));
    }
    let look = held(&sequence.cues, Bound::Included(from));
    Ok(place(&mut sequence.cues, to, model, &look, keep))
}

/// `Move Cue from At to` sur une séquence.
pub fn move_cue(sequence: &mut Sequence, from: CueNumber, to: CueNumber, keep: bool) -> Result<usize, String> {
    if from == to {
        return Err(format!("la cue {from} est déjà à cette place"));
    }
    if sequence.cues.contains_key(&to) {
        return Err(format!("la cue {to} existe déjà : choisir un numéro libre"));
    }
    let look = held(&sequence.cues, Bound::Included(from));
    let before = held(&sequence.cues, Bound::Excluded(from));
    let Some(model) = sequence.cues.remove(&from) else { return Err(format!("la cue {from} n'existe pas")) };
    // À son ancienne place : la cue qui la suivait voyait `look`, elle verra `before`.
    let mut written = if keep { keep_next(&mut sequence.cues, from, &look, &before) } else { 0 };
    written += place(&mut sequence.cues, to, model, &look, keep);
    Ok(written)
}

impl Console {
    /// `Copy Cue 3 At 5` sur la séquence sélectionnée ; `keep` : les cues qui suivent
    /// gardent leur aspect.
    pub fn copy_cue(&mut self, from: CueNumber, to: CueNumber, keep: bool) -> Result<Outcome, CommandError> {
        let written = match copy_cue(self.selected_sequence_mut()?, from, to, keep) {
            Ok(written) => written,
            Err(message) => return invalid(message),
        };
        self.sync_playback();
        Ok(Outcome::changed(format!("Cue {from} copiée en {to}{}", kept(keep, written))))
    }

    /// `Move Cue 3 At 2.5` sur la séquence sélectionnée.
    pub fn move_cue(&mut self, from: CueNumber, to: CueNumber, keep: bool) -> Result<Outcome, CommandError> {
        let written = match move_cue(self.selected_sequence_mut()?, from, to, keep) {
            Ok(written) => written,
            Err(message) => return invalid(message),
        };
        if self.loaded_cue.is_some_and(|(_, n)| n == from) {
            self.loaded_cue = None;
        }
        self.sync_playback();
        Ok(Outcome::changed(format!("Cue {from} déplacée en {to}{}", kept(keep, written))))
    }
}

fn kept(keep: bool, written: usize) -> String {
    match (keep, written) {
        (false, _) => " ; les cues suivantes suivent le changement".into(),
        (true, 0) => String::new(),
        (true, 1) => " ; 1 valeur écrite pour garder l'aspect des cues suivantes".into(),
        (true, n) => format!(" ; {n} valeurs écrites pour garder l'aspect des cues suivantes"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ops::Bound;

    use folie_fixture::FixtureId;
    use folie_show::{Cue, CueNumber, CueValue, Sequence};

    use super::{copy_cue, held, move_cue};
    use crate::tests::{console, run};

    fn n(text: &str) -> CueNumber {
        text.parse().unwrap()
    }

    /// Dimmer de chaque fixture tenu par chaque cue.
    fn sequence(cues: &[(&str, &[(u32, u16)])]) -> Sequence {
        let mut sequence = Sequence::default();
        for (number, values) in cues {
            let mut cue = Cue::new(format!("c{number}"));
            for (fixture, value) in *values {
                cue.values.entry(FixtureId(*fixture)).or_default().insert("Dimmer".into(), CueValue::Value(*value));
            }
            sequence.cues.insert(n(number), cue);
        }
        sequence
    }

    /// Aspect de chaque cue : fixture -> dimmer.
    fn looks(sequence: &Sequence) -> BTreeMap<CueNumber, Vec<(u32, u16)>> {
        sequence
            .cues
            .keys()
            .map(|number| {
                let state = held(&sequence.cues, Bound::Included(*number));
                let values = state
                    .iter()
                    .map(|((f, _), v)| (f.0, if let CueValue::Value(v) = v { *v } else { 0 }))
                    .collect();
                (*number, values)
            })
            .collect()
    }

    fn example() -> Sequence {
        sequence(&[("1", &[(1, 10)]), ("2", &[(1, 20), (2, 50)]), ("3", &[(2, 60)]), ("4", &[(3, 70)])])
    }

    #[test]
    fn copy_keeps_the_look_of_the_copy_and_of_what_follows() {
        let mut s = example();
        let before = looks(&s);
        let written = copy_cue(&mut s, n("1"), n("3.5"), true).unwrap();
        let after = looks(&s);
        assert_eq!(after[&n("3.5")], before[&n("1")], "la copie a l'aspect de la cue 1");
        assert_eq!(after[&n("4")], before[&n("4")], "la cue 4 n'a pas changé");
        assert_eq!(written, 2);
        assert_eq!(s.cues[&n("3.5")].name, "c1");
        assert!(copy_cue(&mut s, n("1"), n("2"), true).unwrap_err().contains("existe déjà"));
        assert!(copy_cue(&mut s, n("9"), n("10"), true).is_err());

        // Tracking : la cue 4 suit le changement.
        let mut s = example();
        copy_cue(&mut s, n("1"), n("3.5"), false).unwrap();
        assert_eq!(looks(&s)[&n("4")], [(3, 70)].iter().copied().chain([(1, 10)]).collect::<BTreeMap<_, _>>().into_iter().collect::<Vec<_>>());
    }

    #[test]
    fn move_keeps_every_look() {
        let mut s = example();
        let before = looks(&s);
        move_cue(&mut s, n("2"), n("5"), true).unwrap();
        let after = looks(&s);
        assert!(!s.cues.contains_key(&n("2")));
        assert_eq!(after[&n("5")], before[&n("2")], "la cue déplacée garde son aspect");
        for cue in ["1", "3", "4"] {
            assert_eq!(after[&n(cue)], before[&n(cue)], "cue {cue} intacte");
        }
        // Vers l'arrière aussi.
        let mut s = example();
        let before = looks(&s);
        move_cue(&mut s, n("4"), n("0.5"), true).unwrap();
        let after = looks(&s);
        assert_eq!(after[&n("0.5")], before[&n("4")]);
        for cue in ["1", "2", "3"] {
            assert_eq!(after[&n(cue)], before[&n(cue)], "cue {cue} intacte");
        }
        // Sans protection, la cue 3 perd ce que la 2 lui donnait.
        let mut s = example();
        move_cue(&mut s, n("2"), n("5"), false).unwrap();
        assert_eq!(looks(&s)[&n("3")], [(1, 10), (2, 60)]);
        assert!(move_cue(&mut s, n("1"), n("1"), true).is_err());
    }

    /// En ligne de commande, et annulable par Oops.
    #[test]
    fn copy_and_move_from_the_command_line() {
        let mut c = console();
        for (cue, level) in [(1, 20), (2, 40)] {
            run(&mut c, &format!("Fixture 1 At {level}"));
            run(&mut c, &format!("Store Cue {cue}"));
        }
        assert_eq!(run(&mut c, "Copy Cue 1 At 3").message, "Cue 1 copiée en 3");
        assert_eq!(run(&mut c, "Move Cue 3 At 1.5").message, "Cue 3 déplacée en 1.5", "même aspect que la 1 : rien à écrire");
        let numbers: Vec<String> = c.show.sequences[&1].cues.keys().map(|n| n.to_string()).collect();
        assert_eq!(numbers, ["1", "1.5", "2"]);
        assert!(c.execute("Copy Cue 1 At 2").is_err());
        assert!(c.execute("Copy Cue 1").is_err());
        assert!(run(&mut c, "Copy Cue 2 At Cue 4 Tracking").message.contains("suivent le changement"));
        run(&mut c, "Oops");
        run(&mut c, "Oops");
        let numbers: Vec<String> = c.show.sequences[&1].cues.keys().map(|n| n.to_string()).collect();
        assert_eq!(numbers, ["1", "2", "3"], "Move annulé par Oops");
    }
}
