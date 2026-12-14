//! `At Preset` et `At Fixture` : des valeurs prises ailleurs, avec des temps.
//!
//! ```text
//! Fixture 1 Thru 4 At Preset 4.1 Fade 3     le preset 4.1 (le lien est gardé), en 3 secondes
//! Fixture 1 Thru 4 At Fixture 7             les valeurs de la fixture 7 telles qu'elles sortent
//! Attribute "Pan" At Fixture 7              seulement son pan
//! ```
//!
//! Avec `At Fixture`, chaque paramètre prend celui de même nom chez la source, à défaut
//! celui du même attribut : deux modèles différents s'échangent leurs valeurs communes.
//! Une valeur que la source tient d'un preset reste liée à ce preset.

use folie_fixture::{FeatureGroup, Parameter, Target};

use crate::command::{Selection, Time};
use crate::{CommandError, Console, Outcome, ParamKey, invalid, is_named, plural};

/// Un paramètre de la source, sa valeur, et le preset dont elle vient.
type SourceValue = (Parameter, u16, Option<(FeatureGroup, u32)>);

impl Console {
    pub fn at_preset(
        &mut self,
        selection: Option<Selection>,
        family: FeatureGroup,
        number: u32,
        fade: Option<Time>,
        delay: Option<Time>,
    ) -> Result<Outcome, CommandError> {
        if let Some(selection) = selection {
            self.execute_selection(&selection)?;
        }
        let Some(preset) = self.show.presets.get(&(family, number)) else {
            return invalid(format!("le preset {}.{number} n'existe pas", family.preset_number()));
        };
        // Sans sélection, le preset prend ses propres fixtures : les temps doivent les viser.
        if self.selection.is_empty() && !preset.is_fan() {
            self.selection = preset.values.keys().map(|id| Target::whole(*id)).collect();
        }
        // Les temps d'abord : les valeurs partent avec eux (en Prog Time).
        let times = if fade.is_some() || delay.is_some() {
            Some(self.set_times_where(|p| p.attribute.group() == family, fade, delay)?)
        } else {
            None
        };
        let outcome = self.apply_preset(family, number)?;
        Ok(match times {
            Some(times) => Outcome::info(format!("{} ; {times}", outcome.message)),
            None => outcome,
        })
    }

    pub fn at_fixture(
        &mut self,
        selection: Option<Selection>,
        attribute: Option<&str>,
        source: Target,
        fade: Option<Time>,
        delay: Option<Time>,
    ) -> Result<Outcome, CommandError> {
        if let Some(selection) = selection {
            self.execute_selection(&selection)?;
        }
        if !self.show.patch.contains(source) {
            return invalid(format!("Fixture {source} n'est pas patchée"));
        }
        let targets: Vec<Target> = self.selection.iter().copied().filter(|t| t.fixture != source.fixture).collect();
        if targets.is_empty() {
            return invalid(format!("aucune autre fixture sélectionnée pour prendre les valeurs de la fixture {source}"));
        }
        let wanted = |p: &Parameter| attribute.is_none() || is_named(p, attribute);
        // Valeurs de la source : le programmer, sinon ce qui sort ; avec leur preset éventuel.
        let from: Vec<SourceValue> = self
            .show
            .patch
            .parameters_of(source)
            .into_iter()
            .filter(|(_, p)| wanted(p))
            .filter_map(|(i, p)| {
                let key = ParamKey { fixture: source.fixture, parameter: i };
                let value = self.programmer.get(&key).copied().or_else(|| self.live_value(key))?;
                Some((p.clone(), value, self.origins.get(&key).copied()))
            })
            .collect();
        if from.is_empty() {
            let what = attribute.map_or_else(String::new, |a| format!(" « {a} »"));
            return invalid(format!("la fixture {source} n'a pas de paramètre{what}"));
        }
        let times = if fade.is_some() || delay.is_some() {
            let shared = |p: &Parameter| from.iter().any(|(q, _, _)| q.name == p.name || q.attribute == p.attribute);
            Some(self.set_times_where(|p| wanted(p) && shared(p), fade, delay)?)
        } else {
            None
        };
        let (mut copied, mut values) = (0, 0);
        for target in targets {
            let mut any = false;
            for (index, parameter) in self.show.patch.parameters_of(target) {
                if !wanted(parameter) {
                    continue;
                }
                // Même nom d'abord, sinon même attribut.
                let found = from
                    .iter()
                    .find(|(p, _, _)| p.name == parameter.name)
                    .or_else(|| from.iter().find(|(p, _, _)| p.attribute == parameter.attribute));
                let Some((_, value, origin)) = found else { continue };
                let key = ParamKey { fixture: target.fixture, parameter: index };
                self.send_attribute(key, *value);
                self.programmer.insert(key, *value);
                self.released.remove(&key);
                match origin {
                    Some(origin) => self.origins.insert(key, *origin),
                    None => self.origins.remove(&key),
                };
                any = true;
                values += 1;
            }
            copied += usize::from(any);
        }
        if copied == 0 {
            return invalid(format!("aucun paramètre en commun avec la fixture {source}"));
        }
        self.selection_used = true;
        let message = format!("Valeurs de la fixture {source} sur {} ({})", plural(copied, "cible"), plural(values, "valeur"));
        Ok(Outcome::info(match times {
            Some(times) => format!("{message} ; {times}"),
            None => message,
        }))
    }
}

#[cfg(test)]
mod tests {
    use folie_fixture::{FeatureGroup, FixtureId};

    use crate::ParamKey;
    use crate::tests::console;

    #[test]
    fn at_preset_and_at_fixture() {
        let mut c = console();
        let pan = |c: &crate::Console, f: u32| {
            let index = c.show.patch.get(FixtureId(f)).unwrap().mode().parameters.iter().position(|p| p.name == "Pan").unwrap();
            c.programmer().get(&ParamKey { fixture: FixtureId(f), parameter: index }).copied()
        };
        c.execute("Fixture 1 Attribute \"Pan\" At 30").unwrap();
        c.execute("Fixture 1 At 70").unwrap();
        c.execute("ClearAll").unwrap();
        c.execute("Fixture 4 Attribute \"Pan\" At 30").unwrap();
        c.execute("Store Preset 2.1 \"Face\"").unwrap();
        c.execute("ClearAll").unwrap();

        // At Preset avec un fondu : le lien au preset est gardé.
        let outcome = c.execute("Fixture 1 Thru 2 At Preset 2.1 Fade 3").unwrap();
        assert!(outcome.message.contains("fondu 3"), "{}", outcome.message);
        assert_eq!(c.programmer_presets(), [(FeatureGroup::Position, 1)].into_iter().collect());
        c.execute("ClearAll").unwrap();

        // At Fixture : les valeurs de la 1 (son pan vient du preset, il y reste lié).
        c.execute("Fixture 1 At Preset 2.1").unwrap();
        c.execute("Fixture 1 At 70").unwrap();
        c.execute("Fixture 2 Thru 3 At Fixture 1").unwrap();
        assert_eq!(pan(&c, 2), pan(&c, 1));
        assert!(c.programmer_presets().contains(&(FeatureGroup::Position, 1)));
        // Seulement un attribut.
        c.execute("ClearAll").unwrap();
        c.execute("Fixture 1 Attribute \"Pan\" At 80").unwrap();
        c.execute("Fixture 1 At 10").unwrap();
        c.execute("Fixture 4 Attribute \"Pan\" At Fixture 1").unwrap();
        assert_eq!(pan(&c, 4), pan(&c, 1));
        assert_eq!(c.programmer().keys().filter(|k| k.fixture == FixtureId(4)).count(), 1, "seul le pan");
        assert!(c.execute("Fixture 1 At Fixture 1").is_err());
    }
}
