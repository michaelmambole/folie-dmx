//! Park : des paramètres figés à la sortie, quoi que fassent le programmer et les executors.
//! Sert aux servitudes (lumière de travail, machine à fumée) et à garder un projecteur
//! en place pendant un réglage. Le park est enregistré dans le show.

use std::collections::{BTreeMap, HashMap};

use folie_engine::Command as EngineCommand;
use folie_fixture::{FixtureId, ParamKey};

use crate::{CommandError, Console, Outcome, invalid, plural};

impl Console {
    /// Valeurs parquées, prêtes pour le moteur (noms de paramètres résolus dans le patch).
    fn parked_values(&self) -> HashMap<ParamKey, u16> {
        let mut values = HashMap::new();
        for (id, parameters) in &self.show.parked {
            let Some(fixture) = self.show.patch.get(*id) else { continue };
            for (index, parameter) in fixture.mode().parameters.iter().enumerate() {
                if let Some(value) = parameters.get(&parameter.name) {
                    values.insert(ParamKey { fixture: *id, parameter: index }, *value);
                }
            }
        }
        values
    }

    pub(crate) fn send_parked(&mut self) {
        let patch = &self.show.patch;
        self.show.parked.retain(|id, _| patch.get(*id).is_some());
        self.engine.send(EngineCommand::SetParked(self.parked_values()));
    }

    /// Paramètres parqués d'une fixture, par nom, avec leur valeur.
    pub fn parked(&self, fixture: FixtureId) -> Option<&BTreeMap<String, u16>> {
        self.show.parked.get(&fixture)
    }

    /// `Park` : tous les paramètres de la sélection restent à leur valeur de sortie actuelle.
    pub fn park(&mut self) -> Result<Outcome, CommandError> {
        if self.selection.is_empty() {
            return invalid("aucune sélection à parquer");
        }
        let snapshot = self.engine.snapshot();
        let mut fixtures = Vec::new();
        for &target in &self.selection {
            let Some(fixture) = self.show.patch.get(target.fixture) else { continue };
            let names: Vec<(usize, String, u16)> = self
                .show
                .patch
                .parameters_of(target)
                .into_iter()
                .map(|(index, p)| (index, p.name.clone(), p.default))
                .collect();
            let entry = self.show.parked.entry(fixture.id).or_default();
            for (index, name, default) in names {
                // Ce que le programmer vient de demander passe avant la dernière trame du moteur.
                let key = ParamKey { fixture: target.fixture, parameter: index };
                let live = snapshot.values.get(&key).copied().unwrap_or(default);
                entry.insert(name, if self.blind { live } else { self.programmer.get(&key).copied().unwrap_or(live) });
            }
            if !fixtures.contains(&target.fixture) {
                fixtures.push(target.fixture);
            }
        }
        self.selection_used = true;
        self.send_parked();
        Ok(Outcome::changed(format!("{} parquée(s) : elles ne bougent plus (Unpark pour les libérer)", plural(fixtures.len(), "fixture"))))
    }

    /// `Unpark` : libère la sélection ; `Unpark All` : tout.
    pub fn unpark(&mut self, all: bool) -> Result<Outcome, CommandError> {
        if self.show.parked.is_empty() {
            return invalid("rien n'est parqué");
        }
        let count = if all {
            let count = self.show.parked.len();
            self.show.parked.clear();
            count
        } else {
            if self.selection.is_empty() {
                return invalid("aucune sélection (Unpark All libère tout)");
            }
            let mut count = 0;
            for &target in &self.selection {
                let names: Vec<String> = self.show.patch.parameters_of(target).into_iter().map(|(_, p)| p.name.clone()).collect();
                let Some(entry) = self.show.parked.get_mut(&target.fixture) else { continue };
                let before = entry.len();
                entry.retain(|name, _| !names.contains(name));
                count += usize::from(entry.len() < before);
                if entry.is_empty() {
                    self.show.parked.remove(&target.fixture);
                }
            }
            self.selection_used = true;
            if count == 0 {
                return invalid("la sélection n'est pas parquée");
            }
            count
        };
        self.send_parked();
        Ok(Outcome::changed(format!("{} libérée(s) du park", plural(count, "fixture"))))
    }
}
