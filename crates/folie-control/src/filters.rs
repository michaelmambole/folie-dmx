//! IfOutput et IfProg : garder, dans une sélection, les fixtures selon ce qui sort ou ce que
//! tient le programmer.
//!
//! ```text
//! IfOutput                      intensité au-dessus de 0
//! IfOutput At 50 Thru 75        intensité de sortie entre 50 et 75 %
//! IfOutput Preset 4.1           sortent les valeurs du preset 4.1, d'où qu'elles viennent
//! IfOutput Executor 3           au moins une valeur de sortie vient de l'executor 3
//! IfOutput Cue 5                changées par la cue 5, en cours sur l'executor sélectionné
//! IfProg                        ont des valeurs dans le programmer
//! IfProg Preset 4.1             ont le preset 4.1 dans le programmer
//! IfProg Attribute "Pan"        ont du pan dans le programmer
//! Group 3 IfOutput IfProg       les filtres s'enchaînent ; seuls, ils cherchent dans tout le patch
//! ```

use std::collections::HashSet;

use folie_engine::Snapshot;
use folie_fixture::{FixtureId, Target};

use crate::command::{Filter, OutputFilter, ProgFilter, Selection};
use crate::{CommandError, Console, Outcome, ParamKey, invalid, is_named, plural};

/// Écart toléré entre la sortie et un preset ou une plage : fondus et arrondis.
const TOLERANCE: f32 = 0.005;

impl Console {
    /// `Group 3 IfOutput Preset 4.1` : la sélection devient les cibles qui passent tous les filtres.
    pub fn filter_selection(&mut self, selection: Option<Selection>, filters: &[Filter]) -> Result<Outcome, CommandError> {
        let candidates: Vec<Target> = match &selection {
            Some(selection) => {
                let mut targets: Vec<Target> = Vec::new();
                for (add, list) in self.resolve(selection)? {
                    if add {
                        targets.extend(list.into_iter().filter(|t| !targets.contains(t)).collect::<Vec<_>>());
                    } else {
                        targets.retain(|t| !list.contains(t));
                    }
                }
                targets
            }
            None => self.show.patch.fixtures().iter().map(|f| Target::whole(f.id)).collect(),
        };
        let snapshot = self.engine.snapshot();
        let mut kept = candidates.clone();
        for filter in filters {
            let test = self.filter_test(filter, &snapshot)?;
            kept.retain(|t| test(self, t));
        }
        let what = filters.iter().map(|f| self.describe(f)).collect::<Vec<_>>().join(", ");
        if kept.is_empty() {
            return invalid(format!("aucune fixture ne {what} : la sélection ne change pas"));
        }
        let message = format!("{} sur {} : {what}", plural(kept.len(), "cible"), candidates.len());
        self.selection = kept;
        self.selection_used = false;
        Ok(Outcome::info(message))
    }

    fn describe(&self, filter: &Filter) -> String {
        match filter {
            Filter::Output(OutputFilter::On) => "sort de l'intensité".into(),
            Filter::Output(OutputFilter::Level { from, to }) if from == to => format!("sort à {from} %"),
            Filter::Output(OutputFilter::Level { from, to }) => format!("sort entre {from} et {to} %"),
            Filter::Output(OutputFilter::Preset(family, number)) => format!("sort le preset {}.{number}", family.preset_number()),
            Filter::Output(OutputFilter::Executor(x)) => {
                format!("sort de l'executor {}", folie_show::executor_label(self.resolve_executor(*x)))
            }
            Filter::Output(OutputFilter::Cue(number)) => format!("sort de la cue {number}"),
            Filter::Output(OutputFilter::Group(number)) | Filter::Prog(ProgFilter::Group(number)) => {
                format!("est dans le groupe {number}")
            }
            Filter::Prog(ProgFilter::Any) => "a des valeurs dans le programmer".into(),
            Filter::Prog(ProgFilter::Preset(family, number)) => {
                format!("a le preset {}.{number} dans le programmer", family.preset_number())
            }
            Filter::Prog(ProgFilter::Attribute(name)) => format!("a « {name} » dans le programmer"),
        }
    }

    /// Le test d'un filtre, préparé une fois (et vérifié : preset, groupe, cue existent).
    #[allow(clippy::type_complexity)]
    fn filter_test<'a>(&self, filter: &Filter, snapshot: &'a Snapshot) -> Result<Box<dyn Fn(&Console, &Target) -> bool + 'a>, CommandError> {
        let output = |key: &ParamKey, console: &Console| -> Option<f32> {
            let parameter = console.show.patch.get(key.fixture)?.mode().parameters.get(key.parameter)?;
            let value = snapshot.values.get(key).copied().unwrap_or(parameter.default);
            Some(value as f32 / u16::MAX as f32)
        };
        // Intensité de sortie d'une cible, de 0 à 1 : le plus haut de ses dimmers (pas le volet).
        let intensity = move |console: &Console, t: &Target| -> Option<f32> {
            console
                .show
                .patch
                .parameters_of(*t)
                .into_iter()
                .filter(|(_, p)| is_named(p, None))
                .filter_map(|(i, _)| output(&ParamKey { fixture: t.fixture, parameter: i }, console))
                .reduce(f32::max)
        };
        Ok(match filter {
            Filter::Output(OutputFilter::On) => Box::new(move |c, t| intensity(c, t).is_some_and(|v| v > TOLERANCE)),
            Filter::Output(OutputFilter::Level { from, to }) => {
                let (low, high) = (from / 100.0 - TOLERANCE, to / 100.0 + TOLERANCE);
                Box::new(move |c, t| intensity(c, t).is_some_and(|v| (low..=high).contains(&v)))
            }
            Filter::Output(OutputFilter::Preset(family, number)) => {
                let (family, number) = (*family, *number);
                let label = format!("{}.{number}", family.preset_number());
                let Some(preset) = self.show.presets.get(&(family, number)) else {
                    return invalid(format!("le preset {label} n'existe pas"));
                };
                if preset.is_fan() {
                    return invalid(format!("le preset {label} est en éventail : sa valeur dépend de la sélection"));
                }
                let preset = preset.clone();
                Box::new(move |c, t| {
                    let mut compared = 0;
                    for (i, p) in c.show.patch.parameters_of(*t) {
                        if p.attribute.group() != family {
                            continue;
                        }
                        let Some(expected) = preset.value_for(&c.show.patch, t.fixture, &p.name) else { continue };
                        let Some(actual) = output(&ParamKey { fixture: t.fixture, parameter: i }, c) else { continue };
                        if (actual - expected as f32 / u16::MAX as f32).abs() > TOLERANCE {
                            return false;
                        }
                        compared += 1;
                    }
                    compared > 0
                })
            }
            Filter::Output(OutputFilter::Executor(x)) => {
                let executor = self.resolve_executor(*x);
                let owned: HashSet<ParamKey> = snapshot
                    .stage_sources
                    .iter()
                    .filter(|(k, e)| **e == executor && !snapshot.attributes.contains_key(k))
                    .map(|(k, _)| *k)
                    .collect();
                Box::new(move |c, t| {
                    c.show.patch.parameters_of(*t).into_iter().any(|(i, _)| owned.contains(&ParamKey { fixture: t.fixture, parameter: i }))
                })
            }
            Filter::Output(OutputFilter::Cue(number)) => {
                let executor = self.selected_executor();
                let Some((_, sequence)) = self.executor(executor) else {
                    return invalid(format!("l'executor {} est vide", folie_show::executor_label(executor)));
                };
                let Some(cue) = sequence.cues.get(number) else { return invalid(format!("la cue {number} n'existe pas")) };
                let current = snapshot.executors.get(&executor).and_then(|s| s.cue).and_then(|i| sequence.cues.keys().nth(i));
                if current != Some(number) {
                    return invalid(format!(
                        "la cue {number} n'est pas en cours sur l'executor {}",
                        folie_show::executor_label(executor)
                    ));
                }
                let fixtures: HashSet<FixtureId> = cue.values.keys().copied().collect();
                let owned: HashSet<FixtureId> = snapshot
                    .stage_sources
                    .iter()
                    .filter(|(k, e)| **e == executor && !snapshot.attributes.contains_key(k))
                    .map(|(k, _)| k.fixture)
                    .collect();
                Box::new(move |_, t| fixtures.contains(&t.fixture) && owned.contains(&t.fixture))
            }
            Filter::Output(OutputFilter::Group(number)) | Filter::Prog(ProgFilter::Group(number)) => {
                let Some(group) = self.show.groups.get(number) else { return invalid(format!("le groupe {number} n'existe pas")) };
                let members: Vec<Target> = group.targets.clone();
                Box::new(move |_, t| members.iter().any(|m| m == t || m.fixture == t.fixture && (m.head.is_none() || t.head.is_none())))
            }
            Filter::Prog(ProgFilter::Any) => Box::new(|c, t| c.programmed(t, |_, _| true)),
            Filter::Prog(ProgFilter::Preset(family, number)) => {
                let preset = (*family, *number);
                if !self.show.presets.contains_key(&preset) {
                    return invalid(format!("le preset {}.{number} n'existe pas", family.preset_number()));
                }
                Box::new(move |c, t| c.programmed(t, |key, _| c.origins.get(key) == Some(&preset)))
            }
            Filter::Prog(ProgFilter::Attribute(name)) => {
                let name = name.clone();
                Box::new(move |c, t| c.programmed(t, |_, p| is_named(p, Some(&name))))
            }
        })
    }

    /// La cible a dans le programmer une valeur qui passe `test`.
    fn programmed(&self, t: &Target, test: impl Fn(&ParamKey, &folie_fixture::Parameter) -> bool) -> bool {
        self.show.patch.parameters_of(*t).into_iter().any(|(i, p)| {
            let key = ParamKey { fixture: t.fixture, parameter: i };
            self.programmer.contains_key(&key) && test(&key, p)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::tests::{console, settled};

    #[test]
    fn if_output_and_if_prog() {
        let mut c = console();
        let count = |c: &crate::Console| c.selection().len();
        c.execute("Fixture 1 Thru 2 At 60").unwrap();
        c.execute("Store Preset 1.1 \"Soixante\"").unwrap();
        c.execute("Store Executor 3").unwrap();
        // Sans fondu : la cue est en place dès le Go.
        let sequence = c.show.executors[&3].sequence;
        c.show.sequences.get_mut(&sequence).unwrap().cues.values_mut().for_each(|cue| cue.fade = 0.0);
        c.sync_playback();
        c.execute("ClearAll").unwrap();
        c.execute("Go Executor 3").unwrap();
        c.execute("Fixture 3 At 20").unwrap();
        settled(&c);

        let m = c.execute("IfOutput").unwrap().message;
        assert!(m.starts_with("3 cibles"), "{m}");
        c.execute("IfOutput At 50 Thru 70").unwrap();
        assert_eq!(count(&c), 2);
        c.execute("IfOutput Preset 1.1").unwrap();
        assert_eq!(count(&c), 2);
        c.execute("IfOutput Executor 3").unwrap();
        assert_eq!(count(&c), 2, "la fixture 3 vient du programmer");
        c.execute("IfOutput Cue 1").unwrap();
        assert_eq!(count(&c), 2);
        c.execute("IfProg").unwrap();
        assert_eq!(count(&c), 1);
        c.execute("IfProg Attribute \"Pan\"").expect_err("aucun pan dans le programmer");
        assert_eq!(count(&c), 1, "la sélection ne change pas");

        // Parmi une sélection, et filtres enchaînés.
        c.execute("Fixture 2 Thru 4 IfOutput").unwrap();
        assert_eq!(count(&c), 2);
        c.execute("Fixture 2 Thru 4 IfOutput IfProg").unwrap();
        assert_eq!(count(&c), 1);
        assert!(c.execute("IfOutput Preset 1.9").is_err());
        assert!(c.execute("IfOutput Cue 2").is_err());
    }
}
