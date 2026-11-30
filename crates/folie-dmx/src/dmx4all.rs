//! Interfaces DMX4ALL vues comme un port série (NanoDMX, Mini-USB-DMX-Interface,
//! USB-DMX STAGE-PROFI MK2/MK3…). **Non testé sur matériel.**
//!
//! Protocole tiré de la page officielle « Third-party developers » de DMX4ALL
//! (<https://www.dmx4all.de/third-party-developers/>, lue en novembre 2026) :
//! - liaison à 38 400 bauds, 8 bits, sans parité, 1 bit de stop, sans contrôle de flux ;
//! - écriture d'un bloc de canaux (« Write DMX-OUT ») :
//!   `0xFF | canal de départ L | canal de départ H (0x00 ou 0x01) | nombre | valeurs…`,
//!   canal en base 0 (exemple de la doc : canaux 10 à 15 → `FF 09 00 06 …`), réponse « G » ;
//! - commande texte `CxxxLyyy` (canal xxx de 000 à 511, valeur yyy), réponse « G ».
//!
//! La doc limite un bloc à 255 octets et ajoute que « la somme du canal de départ et du nombre
//! de canaux » ne doit pas dépasser 255. Comme l'octet H permet de viser 256 à 511, on la lit
//! sur l'octet L : un bloc ne franchit jamais une frontière de 256 canaux et `L + nombre ≤ 255`.
//! Les canaux 256 et 512 (L = 255) partent donc en commande texte.
//!
//! L'interface garde les valeurs et produit le DMX elle-même : on n'envoie que les blocs qui
//! changent (la liaison ne passe que ~3 800 octets par seconde, soit 7 univers complets), plus
//! un renvoi complet toutes les deux secondes. Les « G » reçus sont ignorés.
//!
//! Limites : certaines anciennes interfaces sont réglées à 19 200 bauds (non géré) ; le format
//! de réponse à la commande d'information « I » n'est pas documenté, il n'y a donc pas de
//! détection automatique : le type se choisit à la main pour le port.

use std::io::Write;
use std::time::{Duration, Instant};

use serialport::{DataBits, FlowControl, Parity, SerialPort, StopBits};

use crate::{CHANNELS_PER_UNIVERSE, DmxOutput, OutputError, Retry, Universe};

pub const BAUD_RATE: u32 = 38_400;
/// En-tête du bloc « Write DMX-OUT ».
pub const BLOCK_HEADER: u8 = 0xFF;
/// Taille des blocs : 8 par moitié d'univers, le dernier d'un canal plus court.
const BLOCK: usize = 32;
/// Octets envoyés par seconde au plus : 38 400 bauds en 8N1 font 3 840 octets, on garde une marge.
const BYTES_PER_SECOND: f64 = 3_400.0;
/// Réserve maximale : on n'envoie pas de rafale après un silence.
const MAX_CREDIT: f64 = 400.0;
/// Renvoi de tout l'univers, au cas où l'interface aurait été remise à zéro.
const REFRESH: Duration = Duration::from_secs(2);

/// Un morceau de l'univers et la façon de l'envoyer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Segment {
    /// Bloc binaire : premier canal (base 0) et nombre de canaux.
    Block { first: usize, len: usize },
    /// Commande texte pour un canal seul (base 0).
    Text { channel: usize },
}

impl Segment {
    fn range(self) -> std::ops::Range<usize> {
        match self {
            Self::Block { first, len } => first..first + len,
            Self::Text { channel } => channel..channel + 1,
        }
    }
}

/// Découpage de l'univers : chaque canal exactement une fois.
fn segments() -> Vec<Segment> {
    let mut out = Vec::new();
    for half in [0, 256] {
        for k in 0..8 {
            let first = half + k * BLOCK;
            // L + nombre ≤ 255 : le dernier bloc s'arrête avant le canal de poids faible 255.
            let len = if k == 7 { BLOCK - 1 } else { BLOCK };
            out.push(Segment::Block { first, len });
        }
        out.push(Segment::Text { channel: half + 255 });
    }
    out
}

/// Ajoute à `out` un bloc « Write DMX-OUT » : `values` à partir du canal `first` (base 0).
pub fn encode_block(first: usize, values: &[u8], out: &mut Vec<u8>) {
    debug_assert!(first < CHANNELS_PER_UNIVERSE && !values.is_empty());
    debug_assert!((first & 0xFF) + values.len() <= 255, "un bloc ne franchit pas 255 sur l'octet L");
    out.push(BLOCK_HEADER);
    out.push((first & 0xFF) as u8);
    out.push((first >> 8) as u8);
    out.push(values.len() as u8);
    out.extend_from_slice(values);
}

/// Ajoute à `out` la commande texte `CxxxLyyy` (canal en base 0).
pub fn encode_text(channel: usize, value: u8, out: &mut Vec<u8>) {
    debug_assert!(channel < CHANNELS_PER_UNIVERSE);
    out.extend_from_slice(format!("C{channel:03}L{value:03}").as_bytes());
}

/// Choisit ce qui doit partir : les morceaux qui ont changé, dans la limite du débit.
struct Encoder {
    segments: Vec<Segment>,
    /// Valeurs telles que l'interface les a reçues.
    sent: [u8; CHANNELS_PER_UNIVERSE],
    /// Morceaux à renvoyer même s'ils n'ont pas changé.
    stale: Vec<bool>,
    /// Morceau par lequel reprendre : chacun son tour quand le débit manque.
    cursor: usize,
    credit: f64,
    last: Option<Instant>,
    last_refresh: Option<Instant>,
}

impl Encoder {
    fn new() -> Self {
        let segments = segments();
        let stale = vec![true; segments.len()];
        Self {
            segments,
            sent: [0; CHANNELS_PER_UNIVERSE],
            stale,
            cursor: 0,
            credit: 0.0,
            last: None,
            last_refresh: None,
        }
    }

    /// Tout sera renvoyé (interface rebranchée).
    fn invalidate(&mut self) {
        self.stale.fill(true);
    }

    fn next(&mut self, now: Instant, frame: &[u8; CHANNELS_PER_UNIVERSE], out: &mut Vec<u8>) {
        out.clear();
        let earned = self.last.map_or(MAX_CREDIT, |last| now.duration_since(last).as_secs_f64() * BYTES_PER_SECOND);
        self.last = Some(now);
        self.credit = (self.credit + earned).min(MAX_CREDIT);
        if self.last_refresh.is_none_or(|at| now.duration_since(at) >= REFRESH) {
            self.last_refresh = Some(now);
            self.invalidate();
        }
        let count = self.segments.len();
        for step in 0..count {
            let i = (self.cursor + step) % count;
            let segment = self.segments[i];
            let range = segment.range();
            if !self.stale[i] && self.sent[range.clone()] == frame[range.clone()] {
                continue;
            }
            let start = out.len();
            match segment {
                Segment::Block { first, .. } => encode_block(first, &frame[range.clone()], out),
                Segment::Text { channel } => encode_text(channel, frame[channel], out),
            }
            let cost = (out.len() - start) as f64;
            if cost > self.credit {
                out.truncate(start);
                self.cursor = i;
                return;
            }
            self.credit -= cost;
            self.sent[range.clone()].copy_from_slice(&frame[range]);
            self.stale[i] = false;
        }
    }
}

fn open_port(path: &str) -> Result<Box<dyn SerialPort>, OutputError> {
    Ok(serialport::new(path, BAUD_RATE)
        .data_bits(DataBits::Eight)
        .parity(Parity::None)
        .stop_bits(StopBits::One)
        .flow_control(FlowControl::None)
        .timeout(Duration::from_millis(200))
        .open()?)
}

/// Une interface DMX4ALL ouverte. Débranchée, elle est rouverte toute seule dès qu'elle
/// revient sur le même port.
pub struct Dmx4All {
    port: Option<Box<dyn SerialPort>>,
    path: String,
    name: String,
    encoder: Encoder,
    buf: Vec<u8>,
    retry: Retry,
}

impl Dmx4All {
    pub fn open(path: &str) -> Result<Self, OutputError> {
        Ok(Self {
            port: Some(open_port(path)?),
            path: path.to_string(),
            name: format!("DMX4ALL ({path})"),
            encoder: Encoder::new(),
            buf: Vec::with_capacity(MAX_CREDIT as usize),
            retry: Retry::default(),
        })
    }
}

impl Drop for Dmx4All {
    fn drop(&mut self) {
        // Comme pour l'USB Pro : ne pas attendre à la fermeture un envoi qui ne partira plus.
        if let Some(port) = &self.port {
            let _ = port.clear(serialport::ClearBuffer::All);
        }
    }
}

impl DmxOutput for Dmx4All {
    fn name(&self) -> &str {
        &self.name
    }

    fn send(&mut self, universe: &Universe) -> Result<(), OutputError> {
        let now = Instant::now();
        if self.port.is_none() {
            if !self.retry.due(now) {
                return Ok(());
            }
            match open_port(&self.path) {
                Ok(port) => {
                    log::info!("{} reconnectée", self.name);
                    self.port = Some(port);
                    self.encoder.invalidate();
                }
                Err(_) => return Ok(()),
            }
        }
        self.encoder.next(now, universe.as_slice(), &mut self.buf);
        let port = self.port.as_mut().expect("ouvert juste au-dessus");
        // Les « G » de l'interface : on ne les attend pas, on vide l'entrée.
        let _ = port.clear(serialport::ClearBuffer::Input);
        if self.buf.is_empty() {
            return Ok(());
        }
        if let Err(err) = port.write_all(&self.buf) {
            log::warn!("{} perdue : {err}", self.name);
            self.port = None;
            self.retry.lost(now);
            return Err(OutputError::Disconnected);
        }
        Ok(())
    }

    fn connected(&self) -> bool {
        self.port.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_from_the_dmx4all_documentation() {
        // « To set the channels 10-15 to the value 100,120,140,150,255,10 » : FF 09 00 06 64 78 8C 96 FF 0A
        let mut out = Vec::new();
        encode_block(9, &[100, 120, 140, 150, 255, 10], &mut out);
        assert_eq!(out, [0xFF, 0x09, 0x00, 0x06, 0x64, 0x78, 0x8C, 0x96, 0xFF, 0x0A]);
    }

    #[test]
    fn upper_half_uses_the_high_byte() {
        let mut out = Vec::new();
        encode_block(256 + 32, &[1, 2], &mut out);
        assert_eq!(out, [0xFF, 0x20, 0x01, 0x02, 1, 2]);
    }

    #[test]
    fn text_command() {
        let mut out = Vec::new();
        encode_text(255, 7, &mut out);
        encode_text(511, 255, &mut out);
        assert_eq!(out, b"C255L007C511L255");
    }

    #[test]
    fn segments_cover_each_channel_once_within_the_documented_limits() {
        let mut seen = [0u8; CHANNELS_PER_UNIVERSE];
        for segment in segments() {
            if let Segment::Block { first, len } = segment {
                assert!(len <= 255);
                assert!((first & 0xFF) + len <= 255, "{segment:?}");
                assert_eq!(first / 256, (first + len - 1) / 256, "pas de bloc à cheval");
            }
            for c in segment.range() {
                seen[c] += 1;
            }
        }
        assert!(seen.iter().all(|&n| n == 1));
    }

    /// Décode ce que l'encodeur envoie, comme le ferait l'interface.
    fn apply(bytes: &[u8], state: &mut [u8; CHANNELS_PER_UNIVERSE]) {
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == BLOCK_HEADER {
                let first = bytes[i + 1] as usize | (bytes[i + 2] as usize) << 8;
                let len = bytes[i + 3] as usize;
                state[first..first + len].copy_from_slice(&bytes[i + 4..i + 4 + len]);
                i += 4 + len;
            } else {
                let text = std::str::from_utf8(&bytes[i..i + 8]).unwrap();
                assert!(text.starts_with('C') && &text[4..5] == "L", "{text}");
                state[text[1..4].parse::<usize>().unwrap()] = text[5..8].parse().unwrap();
                i += 8;
            }
        }
    }

    #[test]
    fn the_interface_ends_up_with_the_whole_universe_within_the_link_rate() {
        let mut encoder = Encoder::new();
        let mut frame = [0u8; CHANNELS_PER_UNIVERSE];
        for (i, v) in frame.iter_mut().enumerate() {
            *v = (i * 7 % 251) as u8 + 1;
        }
        let mut state = [0u8; CHANNELS_PER_UNIVERSE];
        let start = Instant::now();
        let mut out = Vec::new();
        let mut total = 0;
        // Le moteur à 44 Hz pendant une seconde.
        for n in 0..44 {
            encoder.next(start + Duration::from_secs_f64(n as f64 / 44.0), &frame, &mut out);
            total += out.len();
            apply(&out, &mut state);
        }
        assert_eq!(state, frame, "tout l'univers est arrivé");
        assert!(total as f64 <= BYTES_PER_SECOND + MAX_CREDIT, "{total} octets en une seconde");
    }

    #[test]
    fn only_changed_blocks_are_sent() {
        let mut encoder = Encoder::new();
        let mut frame = [0u8; CHANNELS_PER_UNIVERSE];
        let start = Instant::now();
        let mut out = Vec::new();
        let mut t = 0.0;
        let mut step = |encoder: &mut Encoder, frame: &[u8; 512], out: &mut Vec<u8>| {
            t += 1.0 / 44.0;
            encoder.next(start + Duration::from_secs_f64(t), frame, out);
        };
        // L'envoi initial complet.
        for _ in 0..30 {
            step(&mut encoder, &frame, &mut out);
        }
        step(&mut encoder, &frame, &mut out);
        assert!(out.is_empty(), "rien n'a changé");
        frame[40] = 99; // canal 41
        step(&mut encoder, &frame, &mut out);
        assert_eq!(&out[..4], &[0xFF, 32, 0, 32], "seul le bloc 33-64");
        assert_eq!(out.len(), 4 + 32);
        frame[255] = 12; // canal 256 : commande texte
        step(&mut encoder, &frame, &mut out);
        assert_eq!(out, b"C255L012");
    }
}
