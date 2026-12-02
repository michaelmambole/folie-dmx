//! Interface uDMX (Anyma) et ses copies. **Non testé sur matériel.**
//!
//! Ce n'est pas un port série : le uDMX est un petit microcontrôleur (V-USB) qui reçoit les
//! valeurs par des requêtes de contrôle USB « constructeur » et produit le signal DMX
//! lui-même. On lui envoie l'univers par la requête `cmd_SetChannelRange` (2) :
//!
//! ```text
//! bmRequestType 0x40 (constructeur, vers l'appareil) | bRequest 2
//! wValue = nombre de canaux | wIndex = premier canal (base 0) | données = valeurs
//! ```
//!
//! Vérifié dans les sources officielles du firmware 1.2 (anyma.ch, `udmx_1_2.tar.gz` :
//! `uDMX_cmds.h`, `firmware/uDMX.c`, `usbconfig.h`) : wValue de 1 à 512 − wIndex, l'univers
//! entier passe donc en une requête ; fabricant « www.anyma.ch », produit « uDMX ». La page
//! d'Anyma dit que ses outils exigent libusb 0.1 : c'est vrai de leurs programmes, écrits pour
//! cette version, pas de l'appareil, qui ne connaît que des requêtes de contrôle.
//!
//! L'accès passe par libusb (crate `rusb`, compilée en statique : rien à installer sur Mac).
//!
//! Limites :
//! - Identifiants USB partagés (0x16C0/0x05DC, ceux de V-USB) : on vérifie aussi que le nom
//!   du produit contient « uDMX ».
//! - Windows : le uDMX n'a pas de pilote standard ; il faut lui associer le pilote WinUSB avec
//!   Zadig (zadig.akeo.ie). L'ancien pilote libusb-win32 des installations d'origine n'est
//!   pas utilisable par libusb 1.0 sans libusbK.dll.
//! - Linux : l'appareil appartient à root ; sans la règle udev de Folie-DMX
//!   (`packaging/linux/60-folie-dmx.rules`), l'ouverture est refusée (`OutputError::Access`).
//! - Un seul uDMX géré : le premier trouvé.
//! - L'appareil est lent (USB basse vitesse, paquets de 8 octets) : l'envoi se fait dans un
//!   thread, seulement quand les valeurs changent, et au moins une fois par seconde.

use std::time::{Duration, Instant};

use crate::worker::{Device, Frame, Worker};
use crate::{CHANNELS_PER_UNIVERSE, DmxOutput, OutputError};

pub const VENDOR_ID: u16 = 0x16C0;
pub const PRODUCT_ID: u16 = 0x05DC;
/// Requête constructeur, destinataire l'appareil, de l'hôte vers l'appareil.
pub const REQUEST_TYPE: u8 = 0x40;
pub const CMD_SET_SINGLE_CHANNEL: u8 = 1;
pub const CMD_SET_CHANNEL_RANGE: u8 = 2;
const TIMEOUT: Duration = Duration::from_millis(500);
/// Un envoi toutes les 25 ms au plus.
const PERIOD: Duration = Duration::from_millis(25);
/// Même sans changement, l'univers est renvoyé à ce rythme (interface rebranchée, remise à zéro…).
const KEEPALIVE: Duration = Duration::from_secs(1);

/// Une requête de contrôle USB sortante.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlWrite<'a> {
    pub request_type: u8,
    pub request: u8,
    pub value: u16,
    pub index: u16,
    pub data: &'a [u8],
}

/// `cmd_SetChannelRange` : `values` à partir du canal `first` (base 0).
pub fn set_channel_range(first: u16, values: &[u8]) -> ControlWrite<'_> {
    debug_assert!(first as usize + values.len() <= CHANNELS_PER_UNIVERSE);
    ControlWrite {
        request_type: REQUEST_TYPE,
        request: CMD_SET_CHANNEL_RANGE,
        value: values.len() as u16,
        index: first,
        data: values,
    }
}

/// Ce que l'on demande à l'USB : de quoi tester sans interface.
pub trait ControlLink: Send + 'static {
    fn control_out(&mut self, request: &ControlWrite) -> Result<(), OutputError>;
}

impl ControlLink for rusb::DeviceHandle<rusb::Context> {
    fn control_out(&mut self, r: &ControlWrite) -> Result<(), OutputError> {
        let written = self.write_control(r.request_type, r.request, r.value, r.index, r.data, TIMEOUT)?;
        if written != r.data.len() {
            return Err(OutputError::Protocol(format!("uDMX : {written} octets pris sur {}", r.data.len())));
        }
        Ok(())
    }
}

impl From<rusb::Error> for OutputError {
    fn from(err: rusb::Error) -> Self {
        match err {
            rusb::Error::NoDevice | rusb::Error::NotFound => OutputError::Disconnected,
            rusb::Error::Access => OutputError::Access("uDMX".into()),
            other => OutputError::Usb(other.to_string()),
        }
    }
}

struct UdmxDevice<L> {
    link: L,
    last: Option<(Frame, Instant)>,
}

impl<L: ControlLink> Device for UdmxDevice<L> {
    fn emit(&mut self, frame: &Frame) -> Result<(), OutputError> {
        if let Some((last, at)) = &self.last
            && last == frame
            && at.elapsed() < KEEPALIVE
        {
            return Ok(());
        }
        self.link.control_out(&set_channel_range(0, frame))?;
        self.last = Some((*frame, Instant::now()));
        Ok(())
    }
}

/// Un uDMX branché.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UdmxCandidate {
    pub bus: u8,
    pub address: u8,
    pub serial_number: Option<String>,
}

/// Le produit annoncé est-il un uDMX ? (`None` : nom illisible, sans pilote par exemple.)
fn is_udmx(product: Option<&str>) -> bool {
    product.is_none_or(|p| p.to_ascii_lowercase().contains("udmx"))
}

fn matching_devices() -> Result<Vec<(rusb::Device<rusb::Context>, UdmxCandidate)>, OutputError> {
    let mut found = Vec::new();
    // Contexte propre plutôt que le contexte global de rusb, qui panique si libusb ne
    // s'initialise pas (pas d'accès USB : conteneur, droits manquants).
    use rusb::UsbContext;
    let context = rusb::Context::new()?;
    for device in context.devices()?.iter() {
        let Ok(desc) = device.device_descriptor() else { continue };
        if desc.vendor_id() != VENDOR_ID || desc.product_id() != PRODUCT_ID {
            continue;
        }
        let handle = device.open().ok();
        let product = handle.as_ref().and_then(|h| h.read_product_string_ascii(&desc).ok());
        if !is_udmx(product.as_deref()) {
            continue;
        }
        let serial_number = handle.as_ref().and_then(|h| h.read_serial_number_string_ascii(&desc).ok());
        found.push((device.clone(), UdmxCandidate { bus: device.bus_number(), address: device.address(), serial_number }));
    }
    Ok(found)
}

/// Liste les uDMX branchés. Une erreur de libusb donne une liste vide.
pub fn find() -> Vec<UdmxCandidate> {
    match matching_devices() {
        Ok(found) => found.into_iter().map(|(_, c)| c).collect(),
        Err(err) => {
            log::debug!("recherche des uDMX : {err}");
            Vec::new()
        }
    }
}

fn open_first() -> Result<rusb::DeviceHandle<rusb::Context>, OutputError> {
    let (device, _) = matching_devices()?.into_iter().next().ok_or(OutputError::Disconnected)?;
    Ok(device.open()?)
}

/// Ouvre le premier uDMX trouvé et lance son thread d'envoi.
pub fn open() -> Result<Box<dyn DmxOutput>, OutputError> {
    let handle = open_first().map_err(|err| match err {
        OutputError::Disconnected => OutputError::Protocol("aucun uDMX branché".into()),
        other => other,
    })?;
    Ok(Box::new(spawn("uDMX".into(), handle, open_first)))
}

fn spawn<L, O>(name: String, link: L, mut reopen: O) -> Worker
where
    L: ControlLink,
    O: FnMut() -> Result<L, OutputError> + Send + 'static,
{
    Worker::spawn(name, PERIOD, UdmxDevice { link, last: None }, move || {
        reopen().map(|link| UdmxDevice { link, last: None })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Universe;
    use std::sync::{Arc, Mutex};

    /// Requête reçue : type, requête, wValue, wIndex, données.
    type Sent = (u8, u8, u16, u16, Vec<u8>);

    #[derive(Clone, Default)]
    struct FakeLink(Arc<Mutex<Vec<Sent>>>);

    impl ControlLink for FakeLink {
        fn control_out(&mut self, r: &ControlWrite) -> Result<(), OutputError> {
            self.0.lock().unwrap().push((r.request_type, r.request, r.value, r.index, r.data.to_vec()));
            Ok(())
        }
    }

    #[test]
    fn set_channel_range_request() {
        let values = [1, 2, 3];
        let r = set_channel_range(9, &values);
        assert_eq!((r.request_type, r.request, r.value, r.index), (0x40, 2, 3, 9));
        assert_eq!(r.data, &values);
    }

    #[test]
    fn the_whole_universe_in_one_request_only_when_it_changes() {
        let mut device = UdmxDevice { link: FakeLink::default(), last: None };
        let log = device.link.0.clone();
        let mut frame = [0u8; 512];
        frame[0] = 255;
        frame[511] = 4;
        device.emit(&frame).unwrap();
        device.emit(&frame).unwrap();
        {
            let sent = log.lock().unwrap();
            assert_eq!(sent.len(), 1, "rien à renvoyer tant que rien ne change");
            let (rt, req, value, index, data) = &sent[0];
            assert_eq!((*rt, *req, *value, *index), (0x40, 2, 512, 0));
            assert_eq!((data[0], data[511], data.len()), (255, 4, 512));
        }
        frame[1] = 10;
        device.emit(&frame).unwrap();
        assert_eq!(log.lock().unwrap().len(), 2);
    }

    #[test]
    fn the_thread_sends_to_the_link() {
        let link = FakeLink::default();
        let log = link.0.clone();
        let mut output = spawn("uDMX".into(), link.clone(), move || Ok(link.clone()));
        let mut u = Universe::new();
        u.set(3, 77).unwrap();
        output.send(&u).unwrap();
        std::thread::sleep(PERIOD * 4);
        drop(output);
        let sent = log.lock().unwrap();
        assert_eq!(sent.last().unwrap().4[2], 77);
    }

    #[test]
    fn product_name_check() {
        assert!(is_udmx(Some("uDMX")));
        assert!(is_udmx(None), "nom illisible : on tente");
        assert!(!is_udmx(Some("USBasp")), "autre appareil V-USB aux mêmes identifiants");
    }
}
