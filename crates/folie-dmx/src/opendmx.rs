//! Interfaces « simples » à puce FTDI : Enttec Open DMX USB, Eurolite USB-DMX512 (non PRO)
//! et leurs clones. **Non testé sur matériel.**
//!
//! Elles n'ont pas de processeur : la puce FTDI ne fait que convertir l'USB en liaison série
//! RS-485. C'est donc l'ordinateur qui produit le signal DMX, trame après trame, dans un
//! thread dédié :
//!
//! ```text
//! break (≥ 92 µs) | mark after break (≥ 12 µs) | 0x00 (start code) | 512 canaux
//! ```
//!
//! à 250 000 bauds, 8 bits, sans parité, 2 bits de stop, environ 40 fois par seconde.
//!
//! Limites :
//! - Le break et le MAB passent par des requêtes USB au pilote (`set_break`/`clear_break` de
//!   la crate `serialport` : `TIOCSBRK`/`TIOCCBRK` sur macOS, `SetCommBreak`/`ClearCommBreak`
//!   sur Windows). Leur durée réelle dépend de la latence USB : de l'ordre d'une à quelques
//!   millisecondes au lieu de 100 µs. C'est dans la norme (le break et le MAB n'ont pas de
//!   maximum utile en dessous d'une seconde), mais certains appareils sont plus exigeants.
//! - L'ordinateur ne sait pas quand le dernier octet est vraiment sorti de la puce : on attend
//!   la durée théorique de la trame sur le fil (44 µs par octet) plus une marge avant le break
//!   suivant. Si le pilote garde des octets plus longtemps, la fin de trame serait coupée.
//! - Le 250 000 bauds est un débit « non standard » : sur macOS, `serialport` le règle par
//!   l'ioctl `IOSSIOSPEED`, accepté par le pilote FTDI d'Apple et celui de FTDI ; sur Windows,
//!   le pilote VCP de FTDI l'accepte (diviseur exact de son horloge à 3 MHz).
//! - Le flux s'arrête si l'application est figée ou très chargée : les projecteurs gardent alors
//!   leur dernière valeur ou s'éteignent, selon les modèles.

use std::io::Write;
use std::time::{Duration, Instant};

use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};

use crate::worker::{Device, Frame, Worker};
use crate::{CHANNELS_PER_UNIVERSE, OutputError};

pub const BAUD_RATE: u32 = 250_000;
/// Un octet sur le fil : 1 bit de start, 8 de données, 2 de stop.
const BITS_PER_BYTE: u32 = 11;
/// Break demandé ; la latence USB l'allonge.
pub const BREAK: Duration = Duration::from_micros(150);
/// Mark after break demandé ; la latence USB l'allonge.
pub const MARK_AFTER_BREAK: Duration = Duration::from_micros(20);
/// Marge après la durée théorique de la trame, pour que la puce ait vidé son tampon.
const DRAIN_MARGIN: Duration = Duration::from_millis(1);
/// Une trame toutes les 25 ms : 40 trames par seconde (une trame complète dure ~23 ms).
pub const PERIOD: Duration = Duration::from_millis(25);

/// Durée d'émission de `bytes` octets à 250 000 bauds en 8N2.
pub fn wire_time(bytes: usize) -> Duration {
    Duration::from_micros(bytes as u64 * BITS_PER_BYTE as u64 * 1_000_000 / BAUD_RATE as u64)
}

/// Ce que l'on demande à la liaison série : de quoi tester la trame sans interface.
pub trait BreakLine: Send + 'static {
    fn set_break(&mut self, on: bool) -> Result<(), OutputError>;
    /// Écrit les octets et attend que le pilote les ait pris.
    fn write_all(&mut self, data: &[u8]) -> Result<(), OutputError>;
}

impl BreakLine for Box<dyn SerialPort> {
    fn set_break(&mut self, on: bool) -> Result<(), OutputError> {
        if on {
            SerialPort::set_break(self.as_ref())?;
        } else {
            SerialPort::clear_break(self.as_ref())?;
        }
        Ok(())
    }

    fn write_all(&mut self, data: &[u8]) -> Result<(), OutputError> {
        Write::write_all(self, data)?;
        // tcdrain sur macOS, FlushFileBuffers sur Windows.
        Write::flush(self)?;
        Ok(())
    }
}

/// Attente précise : sommeil pour l'essentiel, attente active pour la fin (les sommeils
/// courts durent souvent bien plus que demandé, surtout sous Windows).
fn wait_until(deadline: Instant) {
    loop {
        let now = Instant::now();
        let Some(rest) = deadline.checked_duration_since(now) else { return };
        if rest > Duration::from_millis(2) {
            std::thread::sleep(rest - Duration::from_millis(1));
        } else {
            std::hint::spin_loop();
        }
    }
}

/// Envoie une trame complète (`data` commence par le start code) : break, MAB, octets, puis
/// attend qu'ils soient sortis sur le fil.
pub fn send_frame<L: BreakLine>(line: &mut L, data: &[u8]) -> Result<(), OutputError> {
    line.set_break(true)?;
    wait_until(Instant::now() + BREAK);
    line.set_break(false)?;
    wait_until(Instant::now() + MARK_AFTER_BREAK);
    let start = Instant::now();
    line.write_all(data)?;
    // Les octets ne peuvent pas être sortis avant leur durée sur le fil : le break suivant
    // ne doit pas couper la fin de la trame.
    wait_until(start + wire_time(data.len()) + DRAIN_MARGIN);
    Ok(())
}

struct OpenDmxDevice<L> {
    line: L,
    buf: [u8; CHANNELS_PER_UNIVERSE + 1],
}

impl<L: BreakLine> Device for OpenDmxDevice<L> {
    fn emit(&mut self, frame: &Frame) -> Result<(), OutputError> {
        self.buf[0] = 0; // start code DMX
        self.buf[1..].copy_from_slice(frame);
        send_frame(&mut self.line, &self.buf)
    }
}

fn open_port(path: &str) -> Result<Box<dyn SerialPort>, OutputError> {
    let mut port = serialport::new(path, BAUD_RATE)
        .data_bits(DataBits::Eight)
        .parity(Parity::None)
        .stop_bits(StopBits::Two)
        .flow_control(FlowControl::None)
        .timeout(Duration::from_millis(500))
        .open()?;
    // Comme le programme d'exemple d'Enttec (FT_ClrRts) : RTS au repos.
    let _ = port.write_request_to_send(false);
    let _ = port.clear(serialport::ClearBuffer::All);
    Ok(port)
}

/// Ouvre une interface Open DMX sur un port série et lance son thread d'envoi.
pub fn open(path: &str) -> Result<Box<dyn crate::DmxOutput>, OutputError> {
    let line = open_port(path)?;
    let path_owned = path.to_string();
    Ok(Box::new(spawn(format!("Open DMX ({path})"), line, move || open_port(&path_owned))))
}

fn spawn<L, O>(name: String, line: L, mut reopen: O) -> Worker
where
    L: BreakLine,
    O: FnMut() -> Result<L, OutputError> + Send + 'static,
{
    let device = OpenDmxDevice { line, buf: [0; CHANNELS_PER_UNIVERSE + 1] };
    Worker::spawn(name, PERIOD, device, move || {
        reopen().map(|line| OpenDmxDevice { line, buf: [0; CHANNELS_PER_UNIVERSE + 1] })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DmxOutput, Universe};
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Clone, PartialEq)]
    enum Event {
        Break(bool),
        Write(Vec<u8>),
    }

    #[derive(Clone, Default)]
    struct FakeLine(Arc<Mutex<Vec<(Instant, Event)>>>);

    impl BreakLine for FakeLine {
        fn set_break(&mut self, on: bool) -> Result<(), OutputError> {
            self.0.lock().unwrap().push((Instant::now(), Event::Break(on)));
            Ok(())
        }
        fn write_all(&mut self, data: &[u8]) -> Result<(), OutputError> {
            self.0.lock().unwrap().push((Instant::now(), Event::Write(data.to_vec())));
            Ok(())
        }
    }

    #[test]
    fn a_full_frame_fits_in_the_period() {
        assert_eq!(wire_time(1), Duration::from_micros(44));
        assert_eq!(wire_time(513), Duration::from_micros(22_572));
        assert!(wire_time(513) + BREAK + MARK_AFTER_BREAK + DRAIN_MARGIN < PERIOD, "40 trames/s tiennent");
    }

    #[test]
    fn break_then_mark_then_start_code_and_channels() {
        let mut line = FakeLine::default();
        let mut data = vec![0u8; 513];
        data[1] = 255;
        data[512] = 7;
        let start = Instant::now();
        send_frame(&mut line, &data).unwrap();
        let elapsed = start.elapsed();

        let events = line.0.lock().unwrap().clone();
        let kinds: Vec<_> = events.iter().map(|(_, e)| e.clone()).collect();
        assert_eq!(kinds, vec![Event::Break(true), Event::Break(false), Event::Write(data.clone())]);
        let break_len = events[1].0 - events[0].0;
        let mab_len = events[2].0 - events[1].0;
        assert!(break_len >= Duration::from_micros(92), "break {break_len:?} trop court (norme : 92 µs)");
        assert!(mab_len >= Duration::from_micros(12), "MAB {mab_len:?} trop court (norme : 12 µs)");
        assert!(elapsed >= wire_time(513), "le break suivant attend la fin de la trame ({elapsed:?})");
    }

    #[test]
    fn the_thread_streams_the_universe() {
        let line = FakeLine::default();
        let log = line.0.clone();
        let reopen_line = line.clone();
        let mut output = spawn("Open DMX (essai)".into(), line, move || Ok(reopen_line.clone()));
        let mut u = Universe::new();
        u.set(1, 255).unwrap();
        u.set(512, 9).unwrap();
        output.send(&u).unwrap();
        std::thread::sleep(PERIOD * 4);
        drop(output);

        let events = log.lock().unwrap();
        let frames: Vec<&Vec<u8>> = events
            .iter()
            .filter_map(|(_, e)| match e {
                Event::Write(d) => Some(d),
                _ => None,
            })
            .collect();
        assert!(frames.len() >= 2, "flux continu : {} trames", frames.len());
        let last = frames.last().unwrap();
        assert_eq!(last.len(), 513);
        assert_eq!((last[0], last[1], last[512]), (0, 255, 9));
        // Chaque trame est précédée de son break.
        let breaks = events.iter().filter(|(_, e)| *e == Event::Break(true)).count();
        assert_eq!(breaks, frames.len());
    }
}
