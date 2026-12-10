//! Cue suivante vue canal par canal, pour la banque de faders : valeur que chaque
//! canal DMX d'un univers prendra dans la cue après la cue en cours (état suivi
//! compris), et écriture d'un canal dans cette cue.

use std::collections::BTreeMap;

use folie_dmx::CHANNELS_PER_UNIVERSE;
use folie_fixture::FixtureId;
use folie_show::{CueNumber, CueValue};

use crate::{CommandError, Console, Outcome, invalid};

/// Ce que tient un paramètre dans la cue visée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextState {
    /// Enregistré dans cette cue même.
    Own,
    /// Suivi depuis une cue précédente.
    Tracked,
    /// Relâché dans cette cue.
    Released,
    /// Pas tenu par la séquence (ou preset disparu).
    Empty,
}

/// Un canal patché : le paramètre qu'il porte et la valeur de la cue visée.
#[derive(Debug, Clone, PartialEq)]
pub struct NextChannel {
    pub fixture: FixtureId,
    pub parameter: String,
    /// Octet du paramètre porté par ce canal : 0 coarse, 1 fine.
    pub byte: usize,
    /// Nombre d'octets du paramètre (2 pour un paramètre 16 bits).
    pub bytes: usize,
    pub state: NextState,
    /// Valeur 16 bits du paramètre dans la cue (presets résolus), si elle en tient une.
    pub value: Option<u16>,
}

impl NextChannel {
    /// Valeur DMX de ce canal dans la cue, s'il y en a une.
    pub fn dmx(&self) -> Option<u8> {
        self.value.map(|v| v.to_be_bytes()[self.byte.min(1)])
    }

    /// Valeur 16 bits du paramètre une fois ce canal mis à `dmx`, l'autre octet gardé.
    pub fn with_dmx(&self, dmx: u8) -> u16 {
        if self.bytes < 2 {
            return dmx as u16 * 257;
        }
        let [coarse, fine] = self.value.unwrap_or(0).to_be_bytes();
        if self.byte == 0 { u16::from_be_bytes([dmx, fine]) } else { u16::from_be_bytes([coarse, dmx]) }
    }
}

/// La cue visée et ses canaux sur un univers (index 0 : canal 1).
#[derive(Debug, Clone, PartialEq)]
pub struct NextCue {
    pub number: CueNumber,
    pub name: String,
    /// Position dans la séquence.
    pub index: usize,
    pub channels: Vec<Option<NextChannel>>,
}

impl NextCue {
    pub fn channel(&self, channel: u16) -> Option<&NextChannel> {
        self.channels.get((channel as usize).checked_sub(1)?)?.as_ref()
    }
}

impl Console {
    /// Cue suivante de l'executor : celle après `current`, la première s'il est éteint ;
    /// `None` en fin de séquence ou sans séquence.
    pub fn next_cue(&self, executor: u32, current: Option<usize>, universe: usize) -> Option<NextCue> {
        let (_, sequence) = self.executor(executor)?;
        let index = current.map_or(Some(0), |c| c.checked_add(1))?;
        let (number, cue) = sequence.cues.iter().nth(index)?;

        // État tenu à la cue visée : dernière valeur de chaque paramètre et si elle est d'ici.
        let mut held: BTreeMap<(FixtureId, &str), (CueValue, bool)> = BTreeMap::new();
        for (i, c) in sequence.cues.values().take(index + 1).enumerate() {
            held.retain(|_, (v, _)| *v != CueValue::Release);
            for (fixture, parameters) in &c.values {
                for (name, value) in parameters {
                    held.insert((*fixture, name.as_str()), (*value, i == index));
                }
            }
        }

        let mut channels = vec![None; CHANNELS_PER_UNIVERSE];
        for fixture in self.show.patch.fixtures().iter().filter(|f| f.universe == universe) {
            for parameter in &fixture.mode().parameters {
                let (state, value) = match held.get(&(fixture.id, parameter.name.as_str())) {
                    Some((CueValue::Release, _)) => (NextState::Released, None),
                    Some((value, own)) => {
                        let resolved = crate::cues::resolve(*value, fixture.id, &parameter.name, &self.show.patch, &self.show.presets);
                        let state = match (resolved, own) {
                            (None, _) => NextState::Empty,
                            (Some(_), true) => NextState::Own,
                            (Some(_), false) => NextState::Tracked,
                        };
                        (state, resolved)
                    }
                    None => (NextState::Empty, None),
                };
                for (byte, offset) in parameter.offsets.iter().enumerate() {
                    let slot = fixture.address as usize - 1 + *offset as usize;
                    if let Some(slot) = channels.get_mut(slot) {
                        *slot = Some(NextChannel {
                            fixture: fixture.id,
                            parameter: parameter.name.clone(),
                            byte,
                            bytes: parameter.offsets.len(),
                            state,
                            value,
                        });
                    }
                }
            }
        }
        Some(NextCue { number: *number, name: cue.name.clone(), index, channels })
    }

    /// Règle un canal DMX dans la cue visée (séquence de l'executor sélectionné) :
    /// le paramètre qu'il porte y est enregistré, l'autre octet d'un 16 bits gardé.
    pub fn set_next_cue_channel(&mut self, next: &NextCue, channel: u16, dmx: u8) -> Result<Outcome, CommandError> {
        let Some(c) = next.channel(channel) else {
            return invalid(format!("le canal {channel} n'est pas patché"));
        };
        self.set_cue_value(next.number, c.fixture, &c.parameter, CueValue::Value(c.with_dmx(dmx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{console, run};

    #[test]
    fn channels_of_the_next_cue() {
        let mut c = console();
        assert!(c.next_cue(1, None, 0).is_none(), "executor vide");
        run(&mut c, "Fixture 1 At 100");
        run(&mut c, "Store Cue 1");
        run(&mut c, "ClearAll");
        run(&mut c, "Fixture 2 At 50");
        run(&mut c, "Store Cue 2");
        run(&mut c, "ClearAll");

        // Éteint : la première cue. Dimmer 16 bits de la MH 6 en canaux 2 (coarse) et 3 (fine).
        let next = c.next_cue(1, None, 0).unwrap();
        assert_eq!((next.number, next.index), (CueNumber::whole(1), 0));
        let dimmer = next.channel(2).unwrap();
        assert_eq!((dimmer.parameter.as_str(), dimmer.byte, dimmer.bytes), ("Dimmer", 0, 2));
        assert_eq!((dimmer.state, dimmer.dmx()), (NextState::Own, Some(255)));
        assert_eq!(next.channel(3).unwrap().byte, 1);
        assert_eq!(next.channel(16).unwrap().state, NextState::Empty, "fixture 2 pas encore tenue");
        assert!(next.channel(60).is_none(), "canal non patché");

        // Cue 1 en cours : la cue 2, où la fixture 1 est suivie.
        let next = c.next_cue(1, Some(0), 0).unwrap();
        assert_eq!(next.number, CueNumber::whole(2));
        assert_eq!((next.channel(2).unwrap().state, next.channel(2).unwrap().dmx()), (NextState::Tracked, Some(255)));
        assert_eq!((next.channel(16).unwrap().state, next.channel(16).unwrap().dmx()), (NextState::Own, Some(128)));
        assert!(c.next_cue(1, Some(1), 0).is_none(), "fin de séquence");
        assert!(c.next_cue(1, None, 1).unwrap().channels.iter().all(Option::is_none), "univers 2 vide");

        // Écrire le canal coarse : la valeur suivie devient propre à la cue 2, le fine gardé.
        run(&mut c, "Fixture 1 At 0");
        run(&mut c, "Store Cue 1");
        run(&mut c, "ClearAll");
        let next = c.next_cue(1, Some(0), 0).unwrap();
        c.set_next_cue_channel(&next, 2, 128).unwrap();
        let next = c.next_cue(1, Some(0), 0).unwrap();
        assert_eq!((next.channel(2).unwrap().state, next.channel(2).unwrap().value), (NextState::Own, Some(0x8000)));
        c.set_next_cue_channel(&next, 3, 0x12).unwrap();
        assert_eq!(c.next_cue(1, Some(0), 0).unwrap().channel(2).unwrap().value, Some(0x8012), "fine écrit");
        assert!(c.set_next_cue_channel(&next, 60, 10).is_err(), "non patché");

        // Relâché dans la cue visée : plus de valeur.
        c.set_cue_value(CueNumber::whole(2), FixtureId(1), "Dimmer", CueValue::Release).unwrap();
        let next = c.next_cue(1, Some(0), 0).unwrap();
        assert_eq!((next.channel(2).unwrap().state, next.channel(2).unwrap().dmx()), (NextState::Released, None));
    }

    #[test]
    fn eight_bit_channel_scales_to_sixteen_bits() {
        let c = NextChannel {
            fixture: FixtureId(1),
            parameter: "Zoom".into(),
            byte: 0,
            bytes: 1,
            state: NextState::Own,
            value: Some(0),
        };
        assert_eq!(c.with_dmx(255), u16::MAX);
        assert_eq!(c.with_dmx(128), 128 * 257);
    }
}
