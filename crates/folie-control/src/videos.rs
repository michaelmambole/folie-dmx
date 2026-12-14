//! Commandes vidéo : `Video 2`, `Video 2 Off Fade 2`, `Video Off`. Comme pour les sons, la
//! console ne projette rien : elle range les demandes, que l'interface passe à la sortie.

use crate::{CommandError, Console, Outcome, invalid};

/// Ce que la sortie vidéo doit faire.
#[derive(Debug, Clone, PartialEq)]
pub enum VideoRequest {
    Play(u32),
    Stop { number: u32, fade: f32 },
    StopAll { fade: f32 },
}

impl Console {
    pub(crate) fn video_command(&mut self, number: Option<u32>, stop: Option<f32>) -> Result<Outcome, CommandError> {
        let Some(number) = number else {
            let fade = stop.unwrap_or(0.0);
            self.video_requests.push(VideoRequest::StopAll { fade });
            return Ok(Outcome::info("Tous les clips arrêtés"));
        };
        let Some(video) = self.show.videos.get(&number) else {
            return invalid(format!("le clip {number} n'existe pas"));
        };
        let name = if video.name.is_empty() { String::new() } else { format!(" « {} »", video.name) };
        Ok(match stop {
            Some(fade) => {
                self.video_requests.push(VideoRequest::Stop { number, fade });
                Outcome::info(format!("Clip {number}{name} arrêté"))
            }
            None => {
                self.video_requests.push(VideoRequest::Play(number));
                Outcome::info(format!("Clip {number}{name} lancé"))
            }
        })
    }

    /// Demandes vidéo en attente, à passer à la sortie (une seule fois).
    pub fn take_video_requests(&mut self) -> Vec<VideoRequest> {
        std::mem::take(&mut self.video_requests)
    }

    /// La projection du clip `number` est passée de `previous` à `position` (s dans le
    /// fichier) : les commandes des marqueurs franchis partent, dans l'ordre. Comme pour les
    /// sons, un retour en arrière (boucle, relance) repart de l'entrée.
    pub fn video_markers_tick(&mut self, number: u32, previous: Option<f64>, position: f64) -> Vec<Result<Outcome, CommandError>> {
        let Some(video) = self.show.videos.get(&number) else { return Vec::new() };
        let from = match previous {
            Some(p) if p <= position => p,
            _ => video.start - 1e-6,
        };
        let commands: Vec<String> = video
            .markers
            .iter()
            .filter(|m| m.time > from && m.time <= position && !m.command.trim().is_empty())
            .map(|m| m.command.clone())
            .collect();
        let mut results = Vec::new();
        for command in commands {
            for line in crate::osc_out::split_commands(&command) {
                results.push(self.execute_unattended(&line));
            }
        }
        results
    }
}

#[cfg(test)]
mod tests {
    use folie_show::media::{Marker, Video};

    use super::VideoRequest;
    use crate::tests::{console, run};

    #[test]
    fn video_commands_and_markers() {
        let mut c = console();
        assert!(c.execute("Video 2").is_err(), "pas de clip 2");
        let markers = vec![Marker { time: 3.0, name: "Éclair".into(), command: "Fixture 1 At 100; Video 1 Off Fade 2".into() }];
        c.show.videos.insert(2, Video { name: "Orage".into(), markers, ..Default::default() });
        c.show.videos.insert(1, Video::default());
        assert_eq!(run(&mut c, "Video 2").message, "Clip 2 « Orage » lancé");
        assert_eq!(run(&mut c, "Video Off Fade 3").message, "Tous les clips arrêtés");
        assert_eq!(c.take_video_requests(), [VideoRequest::Play(2), VideoRequest::StopAll { fade: 3.0 }]);
        assert!(c.take_video_requests().is_empty(), "rendues une seule fois");

        assert!(c.video_markers_tick(2, Some(1.0), 2.9).is_empty());
        let results = c.video_markers_tick(2, Some(2.9), 3.1);
        assert_eq!(results.len(), 2, "deux commandes séparées par « ; »");
        assert!(results.iter().all(|r| r.is_ok()), "{results:?}");
        assert_eq!(c.take_video_requests(), [VideoRequest::Stop { number: 1, fade: 2.0 }]);
    }
}
