//! Highlight : la sélection passe à fond, ouverte et en blanc, par-dessus tout, sans rien
//! enregistrer. Avec Next et Previous, on parcourt la sélection une fixture à la fois.
//!
//! Valeurs de highlight d'un paramètre, selon son attribut :
//! - dimmer : à fond ;
//! - shutter : sa plage « Open » (sinon sa valeur par défaut) ;
//! - couleurs, macros de couleur, température, gobos, prisme, effets, iris : la valeur par
//!   défaut de la fiche, qui est le blanc ouvert dans la bibliothèque de Folie ;
//! - position, zoom, focus, contrôle : rien, la fixture reste où elle est.

use std::collections::HashMap;

use folie_engine::Command as EngineCommand;
use folie_fixture::{Attribute, CapabilityKind, ParamKey, Parameter, Target};

use crate::{Console, Outcome};

/// Valeur de highlight d'un paramètre, `None` s'il n'y participe pas.
pub fn highlight_value(parameter: &Parameter) -> Option<u16> {
    match parameter.attribute {
        Attribute::Dimmer => Some(u16::MAX),
        Attribute::Shutter => {
            let open = |c: &&folie_fixture::Capability| matches!(&c.kind, CapabilityKind::Shutter { effect, .. } if effect == "Open");
            let mut opens = parameter.capabilities.iter().filter(open);
            let first = opens.clone().find(|c| !c.hidden).or_else(|| opens.next());
            Some(first.map_or(parameter.default, |c| c.select_value()))
        }
        Attribute::ColorMix(_)
        | Attribute::ColorMacro
        | Attribute::ColorTemperature
        | Attribute::Gobo
        | Attribute::Prism
        | Attribute::Effect
        | Attribute::Iris => Some(parameter.default),
        _ => None,
    }
}

/// Parcours de la sélection par Next et Previous : la sélection complète et la place en cours.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stepping {
    all: Vec<Target>,
    index: usize,
}

impl Console {
    pub fn highlight(&self) -> bool {
        self.highlight
    }

    /// Allume ou éteint le highlight.
    pub fn set_highlight(&mut self, on: bool) -> Outcome {
        self.highlight = on;
        self.sync_highlight();
        Outcome::info(if on { "Highlight : la sélection à fond, en blanc (rien n'est enregistré)" } else { "Highlight coupé" })
    }

    /// Le moteur reçoit les valeurs de highlight de la sélection en cours, si elles ont
    /// changé. À appeler après tout changement de sélection (l'interface le fait à chaque image).
    pub fn sync_highlight(&mut self) {
        let values: HashMap<ParamKey, u16> = if self.highlight {
            self.selection
                .iter()
                .flat_map(|&target| {
                    self.show.patch.parameters_of(target).into_iter().filter_map(move |(parameter, p)| {
                        Some((ParamKey { fixture: target.fixture, parameter }, highlight_value(p)?))
                    })
                })
                .collect()
        } else {
            HashMap::new()
        };
        if values != self.highlight_sent {
            self.engine.send(EngineCommand::SetHighlight(values.clone()));
            self.highlight_sent = values;
        }
    }

    /// Next (`forward`) ou Previous : la sélection se réduit à la fixture suivante (ou
    /// précédente) de la sélection d'origine, en boucle. `All` la rend entière.
    pub fn step_selection(&mut self, forward: bool) -> Outcome {
        let stepping = self.stepping.take().filter(|s| s.all.get(s.index).is_some_and(|t| self.selection == [*t]));
        let next = match stepping {
            Some(s) => {
                let len = s.all.len();
                let index = if forward { (s.index + 1) % len } else { (s.index + len - 1) % len };
                Stepping { all: s.all, index }
            }
            None if self.selection.is_empty() => return Outcome::info("Next : aucune sélection à parcourir"),
            None => {
                let index = if forward { 0 } else { self.selection.len() - 1 };
                Stepping { all: self.selection.clone(), index }
            }
        };
        let target = next.all[next.index];
        let message = format!("{target} ({}/{})", next.index + 1, next.all.len());
        self.selection = vec![target];
        self.selection_used = false;
        self.stepping = Some(next);
        self.sync_highlight();
        Outcome::info(message)
    }

    /// Rend la sélection d'avant Next et Previous.
    pub fn select_all_stepped(&mut self) -> Outcome {
        match self.stepping.take() {
            Some(s) => {
                let count = s.all.len();
                self.selection = s.all;
                self.selection_used = false;
                self.sync_highlight();
                Outcome::info(format!("Sélection entière : {count} cible(s)"))
            }
            None => Outcome::info("Pas de parcours en cours"),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::command::fixture;
    use crate::tests::{console, dmx, run};

    /// Highlight sur des MH 6 au noir et en rouge : dimmer à fond, shutter ouvert, roue
    /// de couleur au blanc, rien dans le programmer ; Store n'enregistre pas le highlight.
    #[test]
    fn highlight_is_full_white_and_never_stored() {
        let mut c = console();
        run(&mut c, "Fixture 1 Thru 2 At 0");
        run(&mut c, r#"Attribute "Color Wheel" At 40"#);
        let wheel = dmx(&c, 8);
        assert_ne!(wheel, 0);
        run(&mut c, "Highlight");
        assert!(c.highlight());
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (255, 255), "dimmers à fond");
        assert_eq!(dmx(&c, 8), 0, "roue de couleur au blanc (défaut)");
        assert!((8..=15).contains(&dmx(&c, 1)), "shutter ouvert : {}", dmx(&c, 1));
        assert_eq!(dmx(&c, 30), 0, "fixture 3 non sélectionnée");
        run(&mut c, "Store Cue 1");
        let cue = &c.show.sequences[&1].cues[&folie_show::CueNumber::whole(1)];
        assert!(cue.values[&folie_fixture::FixtureId(1)].values().all(|v| *v != folie_show::CueValue::Value(u16::MAX)), "pas de 100 % enregistré");
        run(&mut c, "Highlight Off");
        assert_eq!((dmx(&c, 2), dmx(&c, 8)), (0, wheel), "le programmer revient");
    }

    /// Next et Previous parcourent la sélection, en boucle ; le highlight suit ; All la rend.
    #[test]
    fn next_and_previous_walk_the_selection() {
        let mut c = console();
        run(&mut c, "Fixture 1 Thru 3");
        run(&mut c, "Highlight");
        assert_eq!(run(&mut c, "Next").message, "1 (1/3)");
        assert_eq!(c.selection(), [fixture(1)]);
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (255, 0), "le highlight suit la fixture en cours");
        run(&mut c, "Next");
        assert_eq!(c.selection(), [fixture(2)]);
        assert_eq!((dmx(&c, 2), dmx(&c, 16)), (0, 255));
        run(&mut c, "Previous");
        run(&mut c, "Previous");
        assert_eq!(c.selection(), [fixture(3)], "en boucle");
        run(&mut c, "All");
        assert_eq!(c.selection().len(), 3);
        // Une nouvelle sélection repart d'elle.
        run(&mut c, "Clear");
        run(&mut c, "Fixture 4");
        run(&mut c, "Next");
        assert_eq!(c.selection(), [fixture(4)]);
        assert!(c.execute("Next 2").is_err());
    }
}
