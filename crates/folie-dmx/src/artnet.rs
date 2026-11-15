//! Sortie Art-Net : chaque trame part en paquet ArtDmx (UDP, port 6454) vers un node,
//! une adresse de diffusion ou un visualiseur. Folie répond aussi aux ArtPoll, pour
//! qu'une console (une grandMA2…) la voie dans sa liste de nodes.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::{CHANNELS_PER_UNIVERSE, DmxOutput, OutputError, Universe};

/// Port UDP de l'Art-Net.
pub const PORT: u16 = 6454;
/// Destination par défaut : tout le réseau local.
pub const BROADCAST: IpAddr = IpAddr::V4(Ipv4Addr::BROADCAST);
/// Plus grande adresse de port Art-Net (15 bits : net, sous-réseau, univers).
pub const MAX_UNIVERSE: u16 = 0x7FFF;

const ID: &[u8; 8] = b"Art-Net\0";
const OP_DMX: u16 = 0x5000;
const OP_POLL: u16 = 0x2000;
const OP_POLL_REPLY: u16 = 0x2100;
const PROTOCOL_VERSION: u16 = 14;

/// Net (0 à 127), sous-réseau (0 à 15) et univers (0 à 15) d'une adresse de port.
pub fn split_universe(port_address: u16) -> (u8, u8, u8) {
    let a = port_address & MAX_UNIVERSE;
    ((a >> 8) as u8, ((a >> 4) & 0x0F) as u8, (a & 0x0F) as u8)
}

/// Paquet ArtDmx : en-tête, numéro de séquence, adresse de port, puis les 512 canaux.
pub fn dmx_packet(universe: &Universe, port_address: u16, sequence: u8) -> Vec<u8> {
    let port_address = port_address & MAX_UNIVERSE;
    let mut packet = Vec::with_capacity(18 + CHANNELS_PER_UNIVERSE);
    packet.extend_from_slice(ID);
    packet.extend_from_slice(&OP_DMX.to_le_bytes());
    packet.extend_from_slice(&PROTOCOL_VERSION.to_be_bytes());
    packet.push(sequence);
    packet.push(0); // port physique : informatif
    packet.push((port_address & 0xFF) as u8); // SubUni : sous-réseau et univers
    packet.push((port_address >> 8) as u8); // Net
    packet.extend_from_slice(&(CHANNELS_PER_UNIVERSE as u16).to_be_bytes());
    packet.extend_from_slice(universe.as_slice());
    packet
}

pub struct ArtNet {
    socket: UdpSocket,
    target: SocketAddr,
    port_address: u16,
    /// 1 à 255 ; 0 voudrait dire « pas de séquence ».
    sequence: u8,
    name: String,
}

impl ArtNet {
    /// Sortie vers `target` (port 6454), sur l'adresse de port Art-Net `port_address`.
    pub fn open(target: IpAddr, port_address: u16) -> Result<Self, OutputError> {
        Self::open_to(SocketAddr::new(target, PORT), port_address)
    }

    /// Comme [`ArtNet::open`], vers un port choisi (tests, visualiseurs).
    pub fn open_to(target: SocketAddr, port_address: u16) -> Result<Self, OutputError> {
        let socket = UdpSocket::bind(("0.0.0.0", 0))?;
        socket.set_broadcast(true)?;
        // Le moteur ne doit jamais attendre le réseau.
        socket.set_nonblocking(true)?;
        let (net, subnet, universe) = split_universe(port_address);
        let name = format!("Art-Net {} ({net}:{subnet}:{universe})", target.ip());
        Ok(Self { socket, target, port_address: port_address & MAX_UNIVERSE, sequence: 0, name })
    }
}

impl DmxOutput for ArtNet {
    fn name(&self) -> &str {
        &self.name
    }

    fn send(&mut self, universe: &Universe) -> Result<(), OutputError> {
        self.sequence = self.sequence.checked_add(1).unwrap_or(1);
        let packet = dmx_packet(universe, self.port_address, self.sequence);
        match self.socket.send_to(&packet, self.target) {
            Ok(_) => Ok(()),
            // Tampon d'envoi plein : cette trame est perdue, la suivante repartira.
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
            Err(err) => Err(err.into()),
        }
    }
}

/// Ce que Folie annonce en réponse aux ArtPoll.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PollInfo {
    /// Nom court (17 caractères au plus).
    pub short_name: String,
    /// Nom long (63 caractères au plus).
    pub long_name: String,
    /// Adresses de port où Folie envoie du DMX, une par univers.
    pub port_addresses: Vec<u16>,
}

/// Le paquet est-il un ArtPoll ?
pub fn is_poll(packet: &[u8]) -> bool {
    packet.len() >= 12 && &packet[..8] == ID && u16::from_le_bytes([packet[8], packet[9]]) == OP_POLL
}

fn put_text(field: &mut [u8], text: &str) {
    // Toujours terminé par un zéro.
    let bytes = text.as_bytes();
    let n = bytes.len().min(field.len() - 1);
    field[..n].copy_from_slice(&bytes[..n]);
}

/// Paquet ArtPollReply (Art-Net 4, 239 octets) pour un port : Folie y est une source
/// (« console ») qui envoie du DMX sur `port_address`. `None` : aucun univers envoyé.
/// `bind_index` numérote les réponses d'une même machine, à partir de 1.
pub fn poll_reply(ip: Ipv4Addr, info: &PollInfo, port_address: Option<u16>, bind_index: u8, count: u64) -> Vec<u8> {
    let mut p = vec![0u8; 239];
    p[..8].copy_from_slice(ID);
    p[8..10].copy_from_slice(&OP_POLL_REPLY.to_le_bytes());
    p[10..14].copy_from_slice(&ip.octets());
    p[14..16].copy_from_slice(&PORT.to_le_bytes());
    p[16..18].copy_from_slice(&[0, 4]); // version du micrologiciel : informative
    p[20..22].copy_from_slice(&[0x00, 0xFF]); // OEM inconnu
    p[23] = 0xD0; // voyants normaux, adresses réglées sur place (pas par le réseau)
    put_text(&mut p[26..44], &info.short_name);
    put_text(&mut p[44..108], &info.long_name);
    put_text(&mut p[108..172], &format!("#0001 [{:04}] Folie-DMX en marche", count % 10_000));
    if let Some(address) = port_address {
        let (net, subnet, universe) = split_universe(address);
        p[18] = net;
        p[19] = subnet;
        p[173] = 1; // un port
        p[174] = 0x40; // il envoie du DMX sur le réseau Art-Net
        p[178] = 0x80; // et des données passent
        p[186] = universe; // SwIn
    }
    p[200] = 0x01; // StController : une console, pas un node
    p[207..211].copy_from_slice(&ip.octets());
    p[211] = bind_index;
    p[212] = 0x08; // adresses de port sur 15 bits
    p
}

/// Adresse locale qui joint `peer` : celle à annoncer dans la réponse.
fn local_ip_towards(peer: IpAddr) -> Ipv4Addr {
    let found = UdpSocket::bind(("0.0.0.0", 0))
        .and_then(|s| s.connect((peer, PORT)).and_then(|_| s.local_addr()))
        .map(|a| a.ip());
    match found {
        Ok(IpAddr::V4(ip)) if !ip.is_unspecified() => ip,
        _ => Ipv4Addr::LOCALHOST,
    }
}

/// Dernier ArtPoll reçu : qui, et quand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastPoll {
    pub from: IpAddr,
    pub at: Instant,
}

/// Écoute le port Art-Net et répond aux ArtPoll, dans son propre fil.
/// S'arrête quand on le lâche.
pub struct PollResponder {
    local: SocketAddr,
    info: Arc<Mutex<PollInfo>>,
    last: Arc<Mutex<Option<LastPoll>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PollResponder {
    /// Écoute le port 6454 de toutes les interfaces, partagé avec les autres logiciels
    /// Art-Net de la machine quand le système le permet.
    pub fn start(info: PollInfo) -> Result<Self, OutputError> {
        Self::start_on(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), PORT), PORT, info)
    }

    /// Comme [`PollResponder::start`], sur une adresse choisie, en répondant vers
    /// `reply_port` (6454 sur un vrai réseau ; autre chose dans les tests).
    pub fn start_on(bind: SocketAddr, reply_port: u16, info: PollInfo) -> Result<Self, OutputError> {
        use socket2::{Domain, Protocol, Socket, Type};
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        socket.set_reuse_address(true)?;
        #[cfg(unix)]
        socket.set_reuse_port(true)?;
        socket.set_broadcast(true)?;
        socket.bind(&bind.into())?;
        let socket: UdpSocket = socket.into();
        let local = socket.local_addr()?;
        // Pour vérifier régulièrement s'il faut s'arrêter.
        socket.set_read_timeout(Some(Duration::from_millis(200)))?;
        let info = Arc::new(Mutex::new(info));
        let last = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (info, last, stop) = (info.clone(), last.clone(), stop.clone());
            std::thread::Builder::new()
                .name("folie-artpoll".into())
                .spawn(move || listen(socket, reply_port, &info, &last, &stop))?
        };
        Ok(Self { local, info, last, stop, thread: Some(thread) })
    }

    /// Adresse d'écoute.
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }

    pub fn set_info(&self, info: PollInfo) {
        *self.info.lock().unwrap() = info;
    }

    /// Dernière console qui a interrogé le réseau.
    pub fn last_poll(&self) -> Option<LastPoll> {
        *self.last.lock().unwrap()
    }
}

impl Drop for PollResponder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn listen(socket: UdpSocket, reply_port: u16, info: &Mutex<PollInfo>, last: &Mutex<Option<LastPoll>>, stop: &AtomicBool) {
    let mut buffer = [0u8; 1024];
    let mut count = 0u64;
    while !stop.load(Ordering::Relaxed) {
        let (len, from) = match socket.recv_from(&mut buffer) {
            Ok(received) => received,
            Err(err) if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(err) => {
                log::warn!("Art-Net : écoute interrompue : {err}");
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
        };
        if !is_poll(&buffer[..len]) {
            continue;
        }
        count += 1;
        *last.lock().unwrap() = Some(LastPoll { from: from.ip(), at: Instant::now() });
        let info = info.lock().unwrap().clone();
        let ip = local_ip_towards(from.ip());
        // Une réponse par univers envoyé (Art-Net 4) ; au moins une, pour être vue.
        let ports: Vec<Option<u16>> =
            if info.port_addresses.is_empty() { vec![None] } else { info.port_addresses.iter().copied().map(Some).collect() };
        let target = SocketAddr::new(from.ip(), reply_port);
        for (i, port) in ports.into_iter().enumerate() {
            let reply = poll_reply(ip, &info, port, (i + 1).min(255) as u8, count);
            if let Err(err) = socket.send_to(&reply, target) {
                log::warn!("Art-Net : réponse à {target} impossible : {err}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn packet_layout() {
        let mut universe = Universe::new();
        universe.set(1, 255).unwrap();
        universe.set(512, 7).unwrap();
        let packet = dmx_packet(&universe, 0x0123, 9);
        assert_eq!(&packet[..8], b"Art-Net\0");
        assert_eq!(&packet[8..10], &[0x00, 0x50], "OpDmx, petit-boutiste");
        assert_eq!(&packet[10..12], &[0, 14], "version 14");
        assert_eq!(packet[12], 9, "séquence");
        assert_eq!((packet[14], packet[15]), (0x23, 0x01), "sous-réseau 2, univers 3, net 1");
        assert_eq!(&packet[16..18], &[0x02, 0x00], "512 canaux");
        assert_eq!(packet.len(), 18 + 512);
        assert_eq!((packet[18], packet[18 + 511]), (255, 7));
        assert_eq!(split_universe(0x0123), (1, 2, 3));
    }

    #[test]
    fn frames_reach_a_listener() {
        let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        listener.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut output = ArtNet::open_to(listener.local_addr().unwrap(), 5).unwrap();
        assert_eq!(output.name(), "Art-Net 127.0.0.1 (0:0:5)");
        let mut universe = Universe::new();
        universe.set(3, 128).unwrap();
        output.send(&universe).unwrap();
        output.send(&universe).unwrap();
        let mut buffer = [0u8; 600];
        let (first, _) = listener.recv_from(&mut buffer).unwrap();
        assert_eq!(first, 530);
        assert_eq!((buffer[12], buffer[14], buffer[18 + 2]), (1, 5, 128));
        listener.recv_from(&mut buffer).unwrap();
        assert_eq!(buffer[12], 2, "la séquence avance à chaque trame");
    }

    #[test]
    fn poll_reply_layout() {
        let info = PollInfo { short_name: "Folie-DMX".into(), long_name: "Folie-DMX 0.4".into(), port_addresses: vec![0x0123] };
        let p = poll_reply(Ipv4Addr::new(2, 0, 0, 10), &info, Some(0x0123), 2, 7);
        assert_eq!(p.len(), 239);
        assert_eq!(&p[..8], b"Art-Net\0");
        assert_eq!(&p[8..10], &[0x00, 0x21], "OpPollReply, petit-boutiste");
        assert_eq!(&p[10..14], &[2, 0, 0, 10]);
        assert_eq!(&p[14..16], &[0x36, 0x19], "port 6454");
        assert_eq!((p[18], p[19], p[186]), (1, 2, 3), "net 1, sous-réseau 2, univers 3");
        assert_eq!((p[173], p[174]), (1, 0x40), "un port, qui envoie sur le réseau");
        assert_eq!(&p[26..36], b"Folie-DMX\0");
        assert_eq!(&p[44..58], b"Folie-DMX 0.4\0");
        assert!(p[108..172].starts_with(b"#0001 [0007]"));
        assert_eq!((p[200], p[211], p[212]), (0x01, 2, 0x08), "console, réponse n° 2, adresses 15 bits");
        let none = poll_reply(Ipv4Addr::LOCALHOST, &info, None, 1, 1);
        assert_eq!(none[173], 0, "aucun port");
    }

    #[test]
    fn answers_art_polls() {
        let console = UdpSocket::bind("127.0.0.1:0").unwrap();
        console.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let info = PollInfo { short_name: "Folie".into(), long_name: "Folie-DMX".into(), port_addresses: vec![0, 1] };
        let responder = PollResponder::start_on("127.0.0.1:0".parse().unwrap(), console.local_addr().unwrap().port(), info)
            .unwrap();
        assert_eq!(responder.last_poll(), None);
        // Le port d'écoute réel du répondeur.
        let listening = responder.local_addr();
        // Un ArtDmx est ignoré ; un ArtPoll reçoit une réponse par univers.
        console.send_to(&dmx_packet(&Universe::new(), 0, 1), listening).unwrap();
        let mut poll = Vec::from(&ID[..]);
        poll.extend_from_slice(&OP_POLL.to_le_bytes());
        poll.extend_from_slice(&[0, 14, 0, 0]);
        console.send_to(&poll, listening).unwrap();
        let mut buffer = [0u8; 600];
        let mut universes = Vec::new();
        for _ in 0..2 {
            let (len, _) = console.recv_from(&mut buffer).unwrap();
            assert_eq!(len, 239);
            assert_eq!(&buffer[8..10], &[0x00, 0x21]);
            assert_eq!(&buffer[10..14], &[127, 0, 0, 1], "adresse locale annoncée");
            universes.push((buffer[211], buffer[186]));
        }
        assert_eq!(universes, [(1, 0), (2, 1)]);
        assert_eq!(responder.last_poll().map(|p| p.from), Some(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        drop(responder); // s'arrête sans bloquer
    }
}
