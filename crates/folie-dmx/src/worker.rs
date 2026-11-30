//! Sortie qui tourne dans son propre thread, pour les interfaces qui demandent à
//! l'ordinateur de produire le flux DMX lui-même (Open DMX) ou dont l'envoi peut bloquer
//! plusieurs millisecondes (uDMX). Le moteur ne fait que déposer la dernière trame.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::{CHANNELS_PER_UNIVERSE, DmxOutput, OutputError, Retry, Universe};

pub(crate) type Frame = [u8; CHANNELS_PER_UNIVERSE];

/// Ce que le thread sait faire d'une trame : l'envoyer à l'interface.
pub(crate) trait Device: Send + 'static {
    fn emit(&mut self, frame: &Frame) -> Result<(), OutputError>;
}

struct Shared {
    frame: Mutex<Frame>,
    stop: AtomicBool,
    connected: AtomicBool,
    /// La liaison vient d'être perdue : `send` le signale une fois au moteur.
    lost: AtomicBool,
}

pub(crate) struct Worker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    name: String,
}

impl Worker {
    /// Lance le thread avec un appareil déjà ouvert ; `reopen` le rouvre après une
    /// déconnexion (une tentative par seconde).
    pub(crate) fn spawn<D, O>(name: String, period: Duration, device: D, mut reopen: O) -> Self
    where
        D: Device,
        O: FnMut() -> Result<D, OutputError> + Send + 'static,
    {
        let shared = Arc::new(Shared {
            frame: Mutex::new([0; CHANNELS_PER_UNIVERSE]),
            stop: AtomicBool::new(false),
            connected: AtomicBool::new(true),
            lost: AtomicBool::new(false),
        });
        let thread_shared = Arc::clone(&shared);
        let thread_name = name.clone();
        let thread = std::thread::Builder::new()
            .name(format!("sortie {name}"))
            .spawn(move || {
                let shared = thread_shared;
                let mut device = Some(device);
                let mut retry = Retry::default();
                while !shared.stop.load(Ordering::Relaxed) {
                    let start = Instant::now();
                    if device.is_none()
                        && retry.due(start)
                        && let Ok(d) = reopen()
                    {
                        log::info!("{thread_name} reconnectée");
                        device = Some(d);
                        shared.connected.store(true, Ordering::Relaxed);
                    }
                    if let Some(d) = device.as_mut() {
                        let frame = *shared.frame.lock().unwrap_or_else(|e| e.into_inner());
                        if let Err(err) = d.emit(&frame) {
                            log::warn!("{thread_name} perdue : {err}");
                            device = None;
                            retry.lost(Instant::now());
                            shared.connected.store(false, Ordering::Relaxed);
                            shared.lost.store(true, Ordering::Relaxed);
                        }
                    }
                    if let Some(rest) = period.checked_sub(start.elapsed()) {
                        std::thread::sleep(rest);
                    }
                }
            })
            .expect("création du thread de sortie");
        Self { shared, thread: Some(thread), name }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        // Au plus une trame à finir : l'appareil est fermé avant de rendre la main, pour
        // qu'on puisse le rouvrir tout de suite (changement de type d'interface).
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl DmxOutput for Worker {
    fn name(&self) -> &str {
        &self.name
    }

    fn send(&mut self, universe: &Universe) -> Result<(), OutputError> {
        *self.shared.frame.lock().unwrap_or_else(|e| e.into_inner()) = *universe.as_slice();
        if self.shared.lost.swap(false, Ordering::Relaxed) {
            return Err(OutputError::Disconnected);
        }
        Ok(())
    }

    fn connected(&self) -> bool {
        self.shared.connected.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    struct Recorder {
        frames: mpsc::Sender<Frame>,
        fail_after: Option<usize>,
    }

    impl Device for Recorder {
        fn emit(&mut self, frame: &Frame) -> Result<(), OutputError> {
            if let Some(n) = self.fail_after.as_mut() {
                if *n == 0 {
                    return Err(OutputError::Disconnected);
                }
                *n -= 1;
            }
            let _ = self.frames.send(*frame);
            Ok(())
        }
    }

    #[test]
    fn the_thread_sends_the_latest_frame() {
        let (tx, rx) = mpsc::channel();
        let device = Recorder { frames: tx.clone(), fail_after: None };
        let mut worker = Worker::spawn("essai".into(), Duration::from_millis(2), device, move || {
            Ok(Recorder { frames: tx.clone(), fail_after: None })
        });
        let mut u = Universe::new();
        u.set(1, 200).unwrap();
        worker.send(&u).unwrap();
        let got = rx.iter().find(|f| f[0] == 200).expect("trame envoyée");
        assert_eq!(got[1], 0);
        assert!(worker.connected());
        drop(worker);
    }

    #[test]
    fn a_lost_device_is_reported_then_reopened() {
        let (tx, rx) = mpsc::channel();
        let device = Recorder { frames: tx.clone(), fail_after: Some(1) };
        let mut worker = Worker::spawn("essai".into(), Duration::from_millis(2), device, move || {
            Ok(Recorder { frames: tx.clone(), fail_after: None })
        });
        rx.recv().unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        while worker.connected() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!worker.connected(), "perte vue");
        assert!(matches!(worker.send(&Universe::new()), Err(OutputError::Disconnected)));
        assert!(worker.send(&Universe::new()).is_ok(), "signalée une seule fois");
        // Reconnexion une seconde après la perte.
        let deadline = Instant::now() + Duration::from_secs(3);
        while !worker.connected() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(worker.connected(), "rouverte");
    }
}
