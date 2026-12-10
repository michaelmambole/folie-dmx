use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use folie_dmx::{CHANNELS_PER_UNIVERSE, Universe};
use thiserror::Error;

use crate::{FixtureType, Mode};

/// Numéro de fixture choisi par l'utilisateur (« Fixture 12 »).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FixtureId(pub u32);

impl std::fmt::Display for FixtureId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Ce qu'on sélectionne : une fixture entière (« 5 ») ou une sous-fixture (« 5.3 »).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Target {
    pub fixture: FixtureId,
    /// Index dans `Mode::heads`, `None` pour la fixture entière.
    pub head: Option<usize>,
}

impl Target {
    pub fn whole(fixture: FixtureId) -> Self {
        Self { fixture, head: None }
    }

    /// La fixture entière pilote tous ses paramètres, une sous-fixture seulement les siens.
    pub fn covers(&self, parameter: &crate::Parameter) -> bool {
        self.head.is_none() || parameter.head == self.head
    }
}

/// « 5 » ou « 5.3 » : les sous-fixtures sont numérotées à partir de 1, comme sur MA.
impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.head {
            None => write!(f, "{}", self.fixture),
            Some(head) => write!(f, "{}.{}", self.fixture, head + 1),
        }
    }
}

impl std::str::FromStr for Target {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || format!("cible invalide : « {s} »");
        let number = |part: &str| part.trim().parse::<u32>().map_err(|_| invalid());
        match s.split_once('.') {
            None => Ok(Self::whole(FixtureId(number(s)?))),
            Some((fixture, head)) => {
                let head = number(head)?.checked_sub(1).ok_or_else(invalid)?;
                Ok(Self { fixture: FixtureId(number(fixture)?), head: Some(head as usize) })
            }
        }
    }
}

/// Désigne un paramètre d'une fixture patchée (index dans `Mode::parameters`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParamKey {
    pub fixture: FixtureId,
    pub parameter: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PatchedFixture {
    pub id: FixtureId,
    pub name: String,
    pub fixture_type: Arc<FixtureType>,
    pub mode: usize,
    /// Univers en base 0.
    pub universe: usize,
    /// Adresse de départ, 1 à 512.
    pub address: u16,
}

impl PatchedFixture {
    pub fn mode(&self) -> &Mode {
        &self.fixture_type.modes[self.mode]
    }

    pub fn last_address(&self) -> u16 {
        self.address + self.mode().footprint.saturating_sub(1)
    }

    fn overlaps(&self, other: &PatchedFixture) -> bool {
        self.universe == other.universe
            && self.address <= other.last_address()
            && other.address <= self.last_address()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PatchError {
    #[error("la fixture {0} existe déjà")]
    DuplicateId(FixtureId),
    #[error("mode inexistant pour ce type de fixture")]
    InvalidMode,
    #[error("adresses {start}–{end} hors de l'univers (1–512)")]
    OutOfRange { start: u16, end: u16 },
    #[error("chevauche la fixture {0}")]
    Overlap(FixtureId),
    #[error("la fixture {0} n'est pas patchée")]
    NotPatched(FixtureId),
}

/// Montage d'un projecteur asservi : corrections faites à la sortie. Le programmer, les
/// presets et les cues gardent les valeurs d'un appareil posé droit ; c'est le pan et le
/// tilt vus par l'utilisateur qui sont inversés, puis échangés.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Orientation {
    pub invert_pan: bool,
    pub invert_tilt: bool,
    /// Le pan pilote le moteur de tilt et inversement (appareil monté sur le côté).
    pub swap_pan_tilt: bool,
}

impl Orientation {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Valeur logique, inversée si le montage le demande.
    fn logical(&self, attribute: &crate::Attribute, value: u16) -> u16 {
        let inverted = match attribute {
            crate::Attribute::Pan => self.invert_pan,
            crate::Attribute::Tilt => self.invert_tilt,
            _ => false,
        };
        if inverted { u16::MAX - value } else { value }
    }
}

/// Liste des fixtures patchées, triée par numéro.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Patch {
    fixtures: Vec<PatchedFixture>,
    /// Montages autres que « posé droit ».
    orientations: BTreeMap<FixtureId, Orientation>,
}

impl Patch {
    pub fn fixtures(&self) -> &[PatchedFixture] {
        &self.fixtures
    }

    pub fn get(&self, id: FixtureId) -> Option<&PatchedFixture> {
        self.fixtures.binary_search_by_key(&id, |f| f.id).ok().map(|i| &self.fixtures[i])
    }

    pub fn orientation(&self, id: FixtureId) -> Orientation {
        self.orientations.get(&id).copied().unwrap_or_default()
    }

    pub fn set_orientation(&mut self, id: FixtureId, orientation: Orientation) -> Result<(), PatchError> {
        self.get(id).ok_or(PatchError::NotPatched(id))?;
        if orientation.is_default() {
            self.orientations.remove(&id);
        } else {
            self.orientations.insert(id, orientation);
        }
        Ok(())
    }

    pub fn add(&mut self, fixture: PatchedFixture) -> Result<(), PatchError> {
        if fixture.mode >= fixture.fixture_type.modes.len() {
            return Err(PatchError::InvalidMode);
        }
        let end = fixture.address as usize + fixture.mode().footprint as usize - 1;
        if fixture.address == 0 || end > CHANNELS_PER_UNIVERSE {
            return Err(PatchError::OutOfRange { start: fixture.address, end: end as u16 });
        }
        let index = match self.fixtures.binary_search_by_key(&fixture.id, |f| f.id) {
            Ok(_) => return Err(PatchError::DuplicateId(fixture.id)),
            Err(index) => index,
        };
        if let Some(other) = self.fixtures.iter().find(|f| f.overlaps(&fixture)) {
            return Err(PatchError::Overlap(other.id));
        }
        self.fixtures.insert(index, fixture);
        Ok(())
    }

    /// Paramètres pilotés par une cible, avec leur index dans le mode.
    /// Vide si la fixture n'est pas patchée ou si la sous-fixture n'existe pas.
    pub fn parameters_of(&self, target: Target) -> Vec<(usize, &crate::Parameter)> {
        let Some(fixture) = self.get(target.fixture) else { return Vec::new() };
        if target.head.is_some_and(|h| h >= fixture.mode().heads.len()) {
            return Vec::new();
        }
        fixture.mode().parameters.iter().enumerate().filter(|(_, p)| target.covers(p)).collect()
    }

    /// La cible désigne-t-elle quelque chose de patché ?
    pub fn contains(&self, target: Target) -> bool {
        match (self.get(target.fixture), target.head) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(f), Some(head)) => head < f.mode().heads.len(),
        }
    }

    /// Change l'adresse d'une fixture patchée, sans toucher à son numéro :
    /// ses valeurs (programmer, cues, presets, groupes) la suivent.
    pub fn readdress(&mut self, id: FixtureId, universe: usize, address: u16) -> Result<(), PatchError> {
        self.readdress_many(&[(id, universe, address)])
    }

    /// Réadresse plusieurs fixtures d'un coup, ou aucune en cas d'erreur.
    /// Elles peuvent échanger leurs places : seules comptent les nouvelles adresses.
    pub fn readdress_many(&mut self, moves: &[(FixtureId, usize, u16)]) -> Result<(), PatchError> {
        let mut candidate = self.clone();
        let mut moved = Vec::new();
        for &(id, universe, address) in moves {
            let fixture = candidate.remove(id).ok_or(PatchError::NotPatched(id))?;
            moved.push(PatchedFixture { universe, address, ..fixture });
        }
        for fixture in moved {
            candidate.add(fixture)?;
        }
        *self = candidate;
        Ok(())
    }

    pub fn remove(&mut self, id: FixtureId) -> Option<PatchedFixture> {
        let index = self.fixtures.binary_search_by_key(&id, |f| f.id).ok()?;
        self.orientations.remove(&id);
        Some(self.fixtures.remove(index))
    }

    pub fn next_free_id(&self) -> FixtureId {
        FixtureId(self.fixtures.last().map_or(1, |f| f.id.0 + 1))
    }

    /// Première adresse libre d'un univers pouvant accueillir `footprint` canaux.
    pub fn next_free_address(&self, universe: usize, footprint: u16) -> Option<u16> {
        let mut used: Vec<(u16, u16)> = self
            .fixtures
            .iter()
            .filter(|f| f.universe == universe)
            .map(|f| (f.address, f.last_address()))
            .collect();
        used.sort();
        let mut candidate = 1u16;
        for (start, end) in used {
            if candidate + footprint <= start {
                break;
            }
            candidate = candidate.max(end + 1);
        }
        (candidate as usize + footprint as usize - 1 <= CHANNELS_PER_UNIVERSE).then_some(candidate)
    }

    /// Comme [`Patch::render`], mais n'écrit que les paramètres présents dans `values` :
    /// les autres canaux gardent ce qu'ils avaient (0 dans un univers vide).
    pub fn render_only(&self, values: &HashMap<ParamKey, u16>, universes: &mut [Universe]) {
        self.render_with(universes, |key, _| values.get(&key).copied());
    }

    /// Écrit dans les univers la valeur de chaque paramètre patché :
    /// celle de `values` si elle existe, sinon la valeur par défaut du paramètre.
    pub fn render(&self, values: &HashMap<ParamKey, u16>, universes: &mut [Universe]) {
        self.render_with(universes, |key, parameter| Some(values.get(&key).copied().unwrap_or(parameter.default)));
    }

    /// Écrit chaque paramètre dont `value` donne la valeur, montage appliqué.
    fn render_with(&self, universes: &mut [Universe], value: impl Fn(ParamKey, &crate::Parameter) -> Option<u16>) {
        for fixture in &self.fixtures {
            let Some(universe) = universes.get_mut(fixture.universe) else { continue };
            let start = fixture.address as usize - 1;
            let dmx = &mut universe.as_mut_slice()[start..];
            let parameters = &fixture.mode().parameters;
            let orientation = self.orientation(fixture.id);
            for (index, parameter) in parameters.iter().enumerate() {
                // Le canal reçoit la valeur du paramètre logique qui le pilote.
                let source = if orientation.swap_pan_tilt { partner(parameters, index).unwrap_or(index) } else { index };
                let logical = &parameters[source];
                if let Some(v) = value(ParamKey { fixture: fixture.id, parameter: source }, logical) {
                    parameter.write(orientation.logical(&logical.attribute, v), dmx);
                }
            }
        }
    }
}

/// Le tilt d'un pan (et inversement), dans la même cellule.
fn partner(parameters: &[crate::Parameter], index: usize) -> Option<usize> {
    let wanted = match parameters[index].attribute {
        crate::Attribute::Pan => crate::Attribute::Tilt,
        crate::Attribute::Tilt => crate::Attribute::Pan,
        _ => return None,
    };
    let head = parameters[index].head;
    parameters.iter().position(|p| p.attribute == wanted && p.head == head)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Attribute, Parameter};

    fn fixture_type(footprint: u16) -> Arc<FixtureType> {
        let parameters = (0..footprint)
            .map(|i| Parameter {
                name: format!("P{i}"),
                base_name: format!("P{i}"),
                head: None,
                attribute: Attribute::Dimmer,
                offsets: vec![i],
                default: 0x0A00,
                capabilities: Vec::new(),
                turns_off: Vec::new(),
            })
            .collect();
        Arc::new(FixtureType {
            key: "test/t".into(),
            manufacturer: "Test".into(),
            name: "T".into(),
            short_name: "T".into(),
            categories: Vec::new(),
            modes: vec![Mode {
                name: "m".into(),
                short_name: "m".into(),
                footprint,
                heads: Vec::new(),
                parameters,
            }],
            warnings: Vec::new(),
            ofl_source: String::new(),
            gobos: Default::default(),
        })
    }

    fn patched(id: u32, address: u16, t: &Arc<FixtureType>) -> PatchedFixture {
        PatchedFixture {
            id: FixtureId(id),
            name: format!("F{id}"),
            fixture_type: t.clone(),
            mode: 0,
            universe: 0,
            address,
        }
    }

    /// Lyre : pan 16 bits (canaux 1-2), tilt 8 bits (canal 3), dimmer (canal 4).
    fn moving_head() -> Arc<FixtureType> {
        let parameter = |name: &str, attribute: Attribute, offsets: Vec<u16>| Parameter {
            name: name.into(),
            base_name: name.into(),
            head: None,
            attribute,
            offsets,
            default: 0,
            capabilities: Vec::new(),
            turns_off: Vec::new(),
        };
        let mut t = (*fixture_type(4)).clone();
        t.modes[0].parameters = vec![
            parameter("Pan", Attribute::Pan, vec![0, 1]),
            parameter("Tilt", Attribute::Tilt, vec![2]),
            parameter("Dimmer", Attribute::Dimmer, vec![3]),
        ];
        Arc::new(t)
    }

    #[test]
    fn orientation_inverts_and_swaps_pan_and_tilt_at_the_output() {
        let mut patch = Patch::default();
        patch.add(patched(1, 1, &moving_head())).unwrap();
        let key = |parameter| ParamKey { fixture: FixtureId(1), parameter };
        let values = HashMap::from([(key(0), 0x1000), (key(1), 0x4000), (key(2), 0x8000)]);
        let out = |patch: &Patch| {
            let mut universes = vec![Universe::default()];
            patch.render(&values, &mut universes);
            universes[0].as_slice()[..4].to_vec()
        };
        assert_eq!(out(&patch), [0x10, 0x00, 0x40, 0x80], "posé droit : rien ne change");

        let flipped = Orientation { invert_pan: true, invert_tilt: true, ..Default::default() };
        patch.set_orientation(FixtureId(1), flipped).unwrap();
        assert_eq!(out(&patch), [0xEF, 0xFF, 0xBF, 0x80], "pan et tilt inversés, dimmer intact");

        // Échangés : le pan logique part sur le canal de tilt (8 bits), le tilt sur le pan.
        let swapped = Orientation { swap_pan_tilt: true, ..Default::default() };
        patch.set_orientation(FixtureId(1), swapped).unwrap();
        assert_eq!(out(&patch), [0x40, 0x00, 0x10, 0x80]);

        // Retiré du patch : le montage est oublié.
        patch.remove(FixtureId(1));
        assert_eq!(patch.orientation(FixtureId(1)), Orientation::default());
        assert!(patch.set_orientation(FixtureId(1), flipped).is_err());
    }

    #[test]
    fn rejects_overlaps_duplicates_and_overflow() {
        let t = fixture_type(14);
        let mut patch = Patch::default();
        patch.add(patched(1, 1, &t)).unwrap();
        assert_eq!(patch.add(patched(2, 14, &t)), Err(PatchError::Overlap(FixtureId(1))));
        assert_eq!(patch.add(patched(1, 100, &t)), Err(PatchError::DuplicateId(FixtureId(1))));
        assert!(matches!(patch.add(patched(3, 500, &t)), Err(PatchError::OutOfRange { .. })));
        patch.add(patched(2, 15, &t)).unwrap();
    }

    #[test]
    fn readdresses_ignoring_itself() {
        let t = fixture_type(10);
        let mut patch = Patch::default();
        patch.add(patched(1, 1, &t)).unwrap();
        patch.add(patched(2, 21, &t)).unwrap();
        // Recouvrir sa propre ancienne plage est permis.
        patch.readdress(FixtureId(1), 0, 5).unwrap();
        assert_eq!(patch.get(FixtureId(1)).unwrap().address, 5);
        assert_eq!(patch.readdress(FixtureId(1), 0, 15), Err(PatchError::Overlap(FixtureId(2))));
        assert!(matches!(patch.readdress(FixtureId(1), 0, 510), Err(PatchError::OutOfRange { .. })));
        assert!(matches!(patch.readdress(FixtureId(1), 0, 0), Err(PatchError::OutOfRange { .. })));
        assert_eq!(patch.readdress(FixtureId(9), 0, 100), Err(PatchError::NotPatched(FixtureId(9))));
        assert_eq!(patch.get(FixtureId(1)).unwrap().address, 5, "erreur : rien ne bouge");
        // Un autre univers est libre.
        patch.readdress(FixtureId(1), 1, 21).unwrap();
        assert_eq!(patch.get(FixtureId(1)).unwrap().universe, 1);
    }

    #[test]
    fn readdress_many_is_all_or_nothing_and_allows_swaps() {
        let t = fixture_type(10);
        let mut patch = Patch::default();
        patch.add(patched(1, 1, &t)).unwrap();
        patch.add(patched(2, 11, &t)).unwrap();
        patch.add(patched(3, 41, &t)).unwrap();
        patch.readdress_many(&[(FixtureId(1), 0, 11), (FixtureId(2), 0, 1)]).unwrap();
        assert_eq!((patch.get(FixtureId(1)).unwrap().address, patch.get(FixtureId(2)).unwrap().address), (11, 1));
        let before = patch.clone();
        assert_eq!(
            patch.readdress_many(&[(FixtureId(1), 0, 21), (FixtureId(2), 0, 31), (FixtureId(3), 0, 36)]),
            Err(PatchError::Overlap(FixtureId(2)))
        );
        assert_eq!(patch, before);
    }

    #[test]
    fn finds_free_addresses_in_gaps() {
        let t = fixture_type(10);
        let mut patch = Patch::default();
        patch.add(patched(1, 1, &t)).unwrap();
        patch.add(patched(2, 31, &t)).unwrap();
        assert_eq!(patch.next_free_address(0, 10), Some(11));
        assert_eq!(patch.next_free_address(0, 25), Some(41));
        assert_eq!(patch.next_free_address(0, 600), None);
        assert_eq!(patch.next_free_id(), FixtureId(3));
    }

    #[test]
    fn target_text_round_trip() {
        let sub: Target = "5.3".parse().unwrap();
        assert_eq!(sub, Target { fixture: FixtureId(5), head: Some(2) });
        assert_eq!(sub.to_string(), "5.3");
        assert_eq!("12".parse::<Target>().unwrap(), Target::whole(FixtureId(12)));
        assert!("5.0".parse::<Target>().is_err());
        assert!("x".parse::<Target>().is_err());
    }

    #[test]
    fn renders_defaults_and_values() {
        let t = fixture_type(2);
        let mut patch = Patch::default();
        patch.add(patched(7, 10, &t)).unwrap();
        let values = HashMap::from([(ParamKey { fixture: FixtureId(7), parameter: 1 }, 0xFF00)]);
        let mut universes = vec![Universe::new()];
        patch.render(&values, &mut universes);
        assert_eq!(universes[0].get(10), Ok(0x0A));
        assert_eq!(universes[0].get(11), Ok(0xFF));
    }
}
