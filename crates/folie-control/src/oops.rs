//! Oops : annuler les dernières opérations de programmation, comme sur la grandMA2.
//!
//! La console garde l'état « posé » du show et des deux programmers (live et blind). À
//! chaque point de contrôle (après une commande, à la fin d'un geste dans l'interface),
//! si cet état a changé, l'ancien part sur la pile. `Oops` le reprend.
//!
//! Le jeu n'y entre pas : Go, Back, faders d'executors, Blackout, Grand Master, page,
//! sélection d'executor ne touchent ni au show ni au programmer. Le tempo (tapé en jouant)
//! et l'état Blind sont laissés tels qu'ils sont.

use folie_engine::Command as EngineCommand;
use folie_show::Show;

use crate::effects::{PROGRAMMER_IDS, instance};
use crate::{CommandError, Console, Outcome, ProgrammerState, invalid};

/// Niveaux d'annulation gardés.
pub const DEPTH: usize = 30;

/// Ce qu'Oops sait remettre.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Recorded {
    /// Le show, tempo neutralisé (il n'est pas annulé).
    show: Show,
    live: ProgrammerState,
    blind: ProgrammerState,
}

/// Une étape annulable : l'état d'avant, et ce qui l'a changé.
#[derive(Debug, Clone)]
pub(crate) struct Step {
    before: Recorded,
    what: Option<String>,
}

/// Pile d'Oops de la console.
#[derive(Debug, Clone, Default)]
pub(crate) struct History {
    /// État au dernier point de contrôle.
    base: Option<Recorded>,
    steps: Vec<Step>,
    /// Un Oops vient de remettre un ancien patch : l'interface doit se remettre à jour.
    restored: bool,
}

impl Console {
    fn recorded(&self) -> Recorded {
        let mut show = self.show.clone();
        show.tempo = 0.0;
        let current = self.programmer_state();
        let (live, blind) = if self.blind { (self.stash.clone(), current) } else { (current, self.stash.clone()) };
        Recorded { show, live, blind }
    }

    /// Point de contrôle : si le show ou un programmer a changé depuis le précédent,
    /// l'état d'avant devient annulable. `what` : la commande en cause, s'il y en a une.
    pub fn checkpoint(&mut self, what: Option<&str>) {
        let now = self.recorded();
        match self.history.base.take() {
            Some(before) if before != now => {
                self.history.steps.push(Step { before, what: what.map(str::to_string) });
                if self.history.steps.len() > DEPTH {
                    self.history.steps.remove(0);
                }
            }
            _ => {}
        }
        self.history.base = Some(now);
    }

    /// Nombre d'opérations qu'Oops peut encore annuler.
    pub fn oops_levels(&self) -> usize {
        self.history.steps.len()
    }

    /// Oublie tout l'historique (nouveau show, show ouvert).
    pub fn forget_oops(&mut self) {
        self.history = History::default();
    }

    /// Un Oops a remis un état ancien depuis le dernier appel : patch et libellés à revoir.
    pub fn take_oops_restored(&mut self) -> bool {
        std::mem::take(&mut self.history.restored)
    }

    /// Annule la dernière opération de programmation.
    pub fn oops(&mut self) -> Result<Outcome, CommandError> {
        // Une modification faite à la souris, pas encore notée, est annulable elle aussi.
        self.checkpoint(None);
        let Some(step) = self.history.steps.pop() else {
            return invalid("Oops : rien à annuler");
        };
        let Recorded { mut show, live, blind } = step.before.clone();
        show.tempo = self.show.tempo;
        self.show = show;
        let (current, other) = if self.blind { (blind, live) } else { (live, blind) };
        self.put_programmer(current);
        self.stash = other;
        self.patch_changed();
        self.resend_live_programmer();
        self.history.base = Some(self.recorded());
        self.history.restored = true;
        let left = self.history.steps.len();
        let what = step.what.map_or_else(|| "dernière modification annulée".to_string(), |w| format!("« {w} » annulé"));
        let left = match left {
            0 => "plus rien à annuler".to_string(),
            1 => "encore 1 niveau".to_string(),
            n => format!("encore {n} niveaux"),
        };
        Ok(Outcome::changed(format!("Oops : {what} ({left})")))
    }

    /// Le moteur reprend le programmer live tel que la console le tient.
    fn resend_live_programmer(&self) {
        let live = if self.blind { self.stash.clone() } else { self.programmer_state() };
        self.engine.send(EngineCommand::ClearProgrammer);
        for (key, value) in &live.values {
            self.engine.send(EngineCommand::SetAttribute { key: *key, value: *value });
        }
        let instances =
            live.effects.iter().enumerate().map(|(i, e)| instance(e, PROGRAMMER_IDS + i as u64, &self.show.patch, &self.show.presets)).collect();
        self.engine.send(EngineCommand::SetProgrammerEffects(instances));
    }
}

#[cfg(test)]
mod tests {
    use folie_show::CueNumber;

    use crate::tests::{console, dmx, run};

    /// Store, Label, Delete, valeurs du programmer, édition directe : chaque Oops défait
    /// la dernière, dans l'ordre inverse ; Go et les faders n'y entrent pas.
    #[test]
    fn oops_undoes_programming_but_not_playback() {
        let mut c = console();
        assert!(c.execute("Oops").is_err(), "rien à annuler");
        run(&mut c, "Fixture 1 At 50");
        run(&mut c, "Store Cue 1");
        run(&mut c, r#"Label Cue 1 "Entrée""#);
        run(&mut c, "Go");
        run(&mut c, "Executor 1 At 40");
        run(&mut c, "Tempo 90");
        // Une modification faite à la souris (sans commande) est annulable aussi.
        c.set_cue_times(CueNumber::whole(1), 5.0, 0.0).unwrap();
        let cue = |c: &crate::Console| c.show.sequences.get(&1).and_then(|s| s.cues.get(&CueNumber::whole(1))).cloned();

        let message = run(&mut c, "Oops").message;
        assert!(message.contains("dernière modification"), "{message}");
        assert_eq!(cue(&c).unwrap().fade, 2.0, "temps de la cue remis");
        assert!(run(&mut c, "Oops").message.contains("« Label Cue 1 \"Entrée\" »"), "Go, fader et tempo sautés");
        assert_eq!(cue(&c).unwrap().name, "");
        assert_eq!(c.show.tempo, 90.0, "le tempo n'est pas annulé");
        run(&mut c, "Oops");
        assert!(cue(&c).is_none(), "Store annulé");
        assert_eq!(dmx(&c, 2), 128, "le programmer est toujours là");
        run(&mut c, "Oops");
        assert!(c.programmer().is_empty(), "valeur du programmer annulée");
        assert_eq!(dmx(&c, 2), 0, "et le moteur l'a oubliée");
        assert!(c.execute("Oops").is_err());
    }

    /// Delete puis Oops rend la cue ; en blind, Oops agit sur le programmer blind sans
    /// sortir du blind ; la pile ne dépasse pas sa profondeur.
    #[test]
    fn oops_in_blind_and_depth() {
        let mut c = console();
        run(&mut c, "Fixture 1 At 50");
        run(&mut c, "Store Cue 1");
        run(&mut c, "Delete Cue 1");
        assert!(c.show.sequences[&1].cues.is_empty());
        run(&mut c, "Oops");
        assert_eq!(c.show.sequences[&1].cues.len(), 1, "cue rendue");
        run(&mut c, "Blind");
        run(&mut c, "Fixture 2 At 70");
        run(&mut c, "Oops");
        assert!(c.blind(), "toujours en blind");
        assert!(c.programmer().is_empty(), "programmer blind vidé");
        assert_eq!(dmx(&c, 2), 128, "le live sort toujours");
        run(&mut c, "Blind Off");
        assert_eq!(c.programmer().len(), 1, "le live intact");
        for level in 0..40 {
            run(&mut c, &format!("At {level}"));
        }
        assert_eq!(c.oops_levels(), super::DEPTH);
    }
}
