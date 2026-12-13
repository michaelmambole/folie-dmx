//! `Dmx` : forcer des canaux DMX à la main, pour essayer un appareil ou une adresse.
//!
//! Les canaux forcés passent par-dessus tout (programmer, executors, Grand Master), sauf le
//! Blackout. Ils le restent jusqu'à `Dmx Off`, Clear ou « Relâcher les canaux forcés ».

use crate::command::{DmxAction, DmxAddress};
use crate::{invalid, CommandError, Console, Outcome};
use folie_engine::{Command as EngineCommand, MAX_UNIVERSES};

/// Au-delà de ce nombre de canaux allumés d'un coup, la commande est à valider deux fois.
pub const CONFIRM_ABOVE: usize = 64;

impl Console {
    /// Faut-il valider cette commande une seconde fois ? Beaucoup de canaux allumés d'un
    /// coup peuvent lancer des strobes, des moteurs, une machine à fumée…
    pub(crate) fn dmx_needs_confirmation(channels: &[DmxAddress], action: DmxAction) -> bool {
        channels.len() > CONFIRM_ABOVE && action.values(channels.len()).iter().any(|v| *v > 0)
    }

    pub(crate) fn dmx(&mut self, channels: Option<Vec<DmxAddress>>, action: DmxAction) -> Result<Outcome, CommandError> {
        let Some(channels) = channels else {
            if action != DmxAction::Release {
                return invalid("canaux attendus : Dmx 1 Thru 12 At 255");
            }
            self.engine.send(EngineCommand::ReleaseAllChannels);
            return Ok(Outcome::info("tous les canaux forcés sont rendus"));
        };
        if let Some(far) = channels.iter().find(|c| c.universe as usize > MAX_UNIVERSES) {
            return invalid(format!("univers {} : Folie en sort {MAX_UNIVERSES} au plus", far.universe));
        }
        let count = if channels.len() > 1 { format!("{} canaux", channels.len()) } else { "1 canal".to_string() };
        let place = describe(&channels);
        match action {
            DmxAction::Release => {
                for c in &channels {
                    self.engine.send(EngineCommand::ReleaseChannel { universe: c.universe as usize - 1, channel: c.channel });
                }
                Ok(Outcome::info(format!("{count} rendu{} ({place})", if channels.len() > 1 { "s" } else { "" })))
            }
            DmxAction::Set { from, to, back } => {
                let values = action.values(channels.len());
                for (c, value) in channels.iter().zip(values) {
                    self.engine.set_channel(c.universe as usize - 1, c.channel, value);
                }
                let level = match (to, back) {
                    (None, _) => format!("à {from}"),
                    (Some(to), None) => format!("de {from} à {to}"),
                    (Some(to), Some(back)) => format!("de {from} à {to} puis {back}"),
                };
                let s = if channels.len() > 1 { "s" } else { "" };
                Ok(Outcome::info(format!("{count} forcé{s} {level} ({place}) ; Dmx Off pour les rendre")))
            }
        }
    }
}

/// `1.1 à 1.12`, `2.17`, ou `1.1 à 1.12 et 3 autres`.
fn describe(channels: &[DmxAddress]) -> String {
    let first = channels[0];
    let last = channels[channels.len() - 1];
    let contiguous = channels.windows(2).all(|w| w[1].universe == w[0].universe && w[1].channel == w[0].channel + 1);
    match channels.len() {
        1 => first.to_string(),
        _ if contiguous => format!("{first} à {last}"),
        n => format!("{first} … {last}, {n} adresses"),
    }
}

#[cfg(test)]
mod tests {
    use crate::command::{parse, Command, DmxAction};
    use crate::tests::{console, settled};

    fn channels(line: &str) -> Vec<String> {
        match parse(line).unwrap() {
            Command::Dmx { channels: Some(c), .. } => c.iter().map(ToString::to_string).collect(),
            other => panic!("{line} : {other:?}"),
        }
    }

    #[test]
    fn parses_addresses_ranges_and_universes() {
        assert_eq!(channels("Dmx 17 At 255"), ["1.17"]);
        assert_eq!(channels("Dmx 1 Thru 3 + 9 At 0"), ["1.1", "1.2", "1.3", "1.9"]);
        assert_eq!(channels("Dmx 1 Thru 5 - 3 At 0"), ["1.1", "1.2", "1.4", "1.5"]);
        // Un numéro seul reste dans l'univers précédent.
        assert_eq!(channels("Dmx 2.10 Thru 12 + 20 At 0"), ["2.10", "2.11", "2.12", "2.20"]);
        assert_eq!(channels("Dmx 1.511 Thru 2.2 At 0"), ["1.511", "1.512", "2.1", "2.2"]);
        assert_eq!(channels("Dmx 3 Thru 1 At 0"), ["1.3", "1.2", "1.1"], "à l'envers : l'éventail aussi");
        assert_eq!(channels("Dmx Universe 2 At 0").len(), 512);
        assert_eq!(channels("dm 2.1 t 2.512 at 0").len(), 512, "abréviations");
        assert_eq!(parse("Dmx Off").unwrap(), Command::Dmx { channels: None, action: DmxAction::Release });
        assert!(matches!(parse("Dmx 4 Off").unwrap(), Command::Dmx { action: DmxAction::Release, .. }));
        for wrong in ["Dmx 0 At 1", "Dmx 513 At 1", "Dmx 0.4 At 1", "Dmx 1 At 256", "Dmx 1 At 1.5", "Dmx 1 At 101 %", "Dmx 1 2 At 0", "Dmx 1"] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn values_in_dmx_percent_and_fans() {
        let action = |line: &str| match parse(line).unwrap() {
            Command::Dmx { action, .. } => action,
            other => panic!("{other:?}"),
        };
        assert_eq!(action("Dmx 1 At 50 %").values(1), [128]);
        assert_eq!(action("Dmx 1 At 50%").values(1), [128]);
        assert_eq!(action("Dmx 1 At Full").values(1), [255]);
        assert_eq!(action("Dmx 1 Thru 3 At 0 Thru 200").values(3), [0, 100, 200]);
        assert_eq!(action("Dmx 1 Thru 5 At 0 Thru 200 Thru 0").values(5), [0, 100, 200, 100, 0]);
        // Le reste de la ligne accepte aussi le %.
        assert!(parse("Fixture 1 At 50 %").is_ok());
    }

    #[test]
    fn forces_and_releases_channels() {
        let mut c = console();
        c.execute("Dmx 200 Thru 203 At 0 Thru 255").unwrap();
        let snapshot = settled(&c);
        let forced: Vec<_> = (199..203).map(|i| snapshot.channel_overrides[0][i]).collect();
        assert_eq!(forced, [Some(0), Some(85), Some(170), Some(255)]);
        assert_eq!(snapshot.output[0].get(203).unwrap(), 255, "sort par-dessus tout");
        // Un univers que le patch n'utilise pas s'ouvre.
        c.execute("Dmx 3.7 At 12").unwrap();
        assert_eq!(settled(&c).channel_overrides[2][6], Some(12));
        c.execute("Dmx 200 Off").unwrap();
        let snapshot = settled(&c);
        assert_eq!(snapshot.channel_overrides[0][199], None);
        assert_eq!(snapshot.channel_overrides[0][200], Some(85));
        c.execute("Dmx Off").unwrap();
        let snapshot = settled(&c);
        assert!(snapshot.channel_overrides.iter().all(|u| u.iter().all(Option::is_none)));
        assert!(c.execute("Dmx 65.1 At 1").is_err(), "au-delà des univers de Folie");
    }

    #[test]
    fn many_channels_ask_for_a_second_enter() {
        let mut c = console();
        let line = "Dmx 1 Thru 512 At 255";
        let first = c.execute(line).unwrap_err().to_string();
        assert!(first.contains("512 canaux"), "{first}");
        assert_eq!(settled(&c).channel_overrides[0][0], None, "rien n'est parti");
        c.execute(line).unwrap();
        assert_eq!(settled(&c).channel_overrides[0][511], Some(255));
        // Une autre commande entre les deux annule l'attente.
        c.execute("Dmx Off").unwrap();
        assert!(c.execute(line).is_err());
        c.execute("Fixture 1").unwrap();
        assert!(c.execute(line).is_err());
        // Tout à 0 ou peu de canaux : tout de suite.
        c.execute("Dmx Universe 1 At 0").unwrap();
        c.execute("Dmx 1 Thru 64 At 255").unwrap();
    }
}
