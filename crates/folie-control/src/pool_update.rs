//! Retoucher un groupe ou un preset sans tout remplacer.
//!
//! ```text
//! Update Preset 4.1          les valeurs du programmer remplacent celles du preset ; rien n'est ajouté
//! Store Preset 4.1 Merge     les valeurs du programmer s'y ajoutent aussi (Update Preset 4.1 Merge pareil)
//! Store Group 3 Merge        la sélection s'ajoute au groupe (Update Group 3 pareil)
//! ```

use folie_fixture::{FeatureGroup, Target};

use crate::command::Object;
use crate::{CommandError, Console, Outcome, ParamKey, invalid, plural};

impl Console {
    /// `Update Preset 4.1`, `Store Preset 4.1 Merge`, `Store Group 3 Merge`.
    pub fn merge(&mut self, object: Object, only_existing: bool) -> Result<Outcome, CommandError> {
        match object {
            Object::Group(number) => self.merge_group(number),
            Object::Preset(family, number) => self.merge_preset(family, number, only_existing),
            Object::Cue(_) | Object::Macro(_) => invalid("Merge s'applique aux groupes et aux presets"),
        }
    }

    /// La sélection s'ajoute au groupe, à la suite, sans doublon.
    pub fn merge_group(&mut self, number: u32) -> Result<Outcome, CommandError> {
        if self.selection.is_empty() {
            return invalid("aucune sélection à ajouter");
        }
        let Some(group) = self.show.groups.get_mut(&number) else {
            return invalid(format!("le groupe {number} n'existe pas : Store Group {number} pour le créer"));
        };
        let mut added = 0;
        for target in &self.selection {
            if !group.targets.contains(target) {
                group.targets.push(*target);
                added += 1;
            }
        }
        let message = format!("Groupe {number} « {} »", group.name);
        if added == 0 {
            return Ok(Outcome::info(format!("{message} : la sélection y est déjà")));
        }
        let total = group.targets.len();
        Ok(Outcome::changed(format!("{message} : {} ajoutée(s), {total} en tout", plural(added, "cible"))))
    }

    /// Les valeurs du programmer de cette famille, sur la sélection (sinon sur tout), entrent
    /// dans le preset ; `only_existing` : seulement celles qu'il contient déjà.
    pub fn merge_preset(&mut self, family: FeatureGroup, number: u32, only_existing: bool) -> Result<Outcome, CommandError> {
        let label = format!("{}.{number}", family.preset_number());
        let Some(preset) = self.show.presets.get(&(family, number)) else {
            return invalid(format!("le preset {label} n'existe pas : Store Preset {label} pour le créer"));
        };
        if preset.is_fan() {
            return invalid(format!("le preset {label} est en éventail : Store Preset {label} Fan pour le refaire"));
        }
        let targets: Vec<Target> = if self.selection.is_empty() {
            self.show.patch.fixtures().iter().map(|f| Target::whole(f.id)).collect()
        } else {
            self.selection.clone()
        };
        let mut found = Vec::new();
        for target in targets {
            for (index, parameter) in self.show.patch.parameters_of(target) {
                if parameter.attribute.group() != family {
                    continue;
                }
                let key = ParamKey { fixture: target.fixture, parameter: index };
                if let Some(value) = self.programmer.get(&key) {
                    found.push((target.fixture, parameter.name.clone(), *value));
                }
            }
        }
        if found.is_empty() {
            return invalid(format!("aucune valeur « {} » dans le programmer", family.label()));
        }
        let preset = self.show.presets.get_mut(&(family, number)).expect("vérifié plus haut");
        let (mut changed, mut added, mut same, mut skipped) = (0, 0, 0, 0);
        for (fixture, name, value) in found {
            let held = preset.values.get(&fixture).and_then(|p| p.get(&name)).copied();
            match held {
                Some(v) if v == value => same += 1,
                Some(_) => {
                    preset.values.entry(fixture).or_default().insert(name, value);
                    changed += 1;
                }
                None if only_existing => skipped += 1,
                None => {
                    preset.values.entry(fixture).or_default().insert(name, value);
                    added += 1;
                }
            }
        }
        let name = preset.name.clone();
        if changed + added == 0 {
            if skipped > 0 && same == 0 {
                return invalid(format!(
                    "le preset {label} ne contient aucune de ces valeurs : Store Preset {label} Merge pour les ajouter"
                ));
            }
            return Ok(Outcome::info(format!("Preset {label} « {name} » : déjà à jour")));
        }
        self.sync_playback(); // les cues qui l'utilisent changent avec lui
        let mut parts = Vec::new();
        if changed > 0 {
            parts.push(format!("{changed} changée(s)"));
        }
        if added > 0 {
            parts.push(format!("{added} ajoutée(s)"));
        }
        if skipped > 0 {
            parts.push(format!("{skipped} ignorée(s), absentes du preset (Merge pour les ajouter)"));
        }
        Ok(Outcome::changed(format!("Preset {label} « {name} » mis à jour : {}", parts.join(", "))))
    }
}

#[cfg(test)]
mod tests {
    use folie_fixture::{FeatureGroup, FixtureId};

    use crate::tests::console;

    #[test]
    fn update_and_merge_presets_and_groups() {
        let mut c = console();
        c.execute("Fixture 1 At 50").unwrap();
        c.execute("Store Preset 1.1 \"Mi\"").unwrap();
        c.execute("ClearAll").unwrap();
        let dimmer = |c: &crate::Console, f: u32| c.show.presets[&(FeatureGroup::Dimmer, 1)].values.get(&FixtureId(f)).cloned();

        // Update : la fixture 1 change, la 2 n'est pas ajoutée.
        c.execute("Fixture 1 Thru 2 At 80").unwrap();
        let outcome = c.execute("Update Preset 1.1").unwrap();
        assert!(outcome.message.contains("1 changée(s)") && outcome.message.contains("1 ignorée(s)"), "{}", outcome.message);
        assert!(dimmer(&c, 2).is_none());
        let at_80 = dimmer(&c, 1).unwrap();

        // Merge : la 2 s'ajoute.
        assert!(c.execute("Store Preset 1.1 Merge").unwrap().message.contains("1 ajoutée(s)"));
        assert_eq!(dimmer(&c, 2), Some(at_80));
        assert_eq!(c.show.presets[&(FeatureGroup::Dimmer, 1)].name, "Mi", "le nom reste");

        assert!(c.execute("Update Preset 1.9").is_err());
        c.execute("ClearAll").unwrap();
        c.execute("Fixture 3 At 10").unwrap();
        assert!(c.execute("Update Preset 1.1").is_err(), "rien de commun avec le preset");

        // Groupe : la sélection s'ajoute, sans doublon.
        c.execute("ClearAll").unwrap();
        c.execute("Fixture 1 Thru 2").unwrap();
        c.execute("Store Group 1 \"Face\"").unwrap();
        c.execute("ClearAll").unwrap();
        c.execute("Fixture 2 Thru 3").unwrap();
        assert!(c.execute("Store Group 1 Merge").unwrap().message.contains("1 cible ajoutée(s), 3 en tout"));
        assert_eq!(c.show.groups[&1].targets.len(), 3);
        assert!(c.execute("Update Group 1").unwrap().message.contains("déjà"));
    }
}
