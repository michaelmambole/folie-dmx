//! Les types d'interfaces USB vues comme un port série : un même port peut être une
//! Enttec USB Pro, une Open DMX ou une DMX4ALL (souvent la même puce FTDI), on choisit.

use crate::{DmxOutput, OutputError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SerialInterface {
    /// Enttec DMX USB Pro et compatibles (processeur intégré, protocole à messages).
    UsbPro,
    /// Enttec Open DMX USB, Eurolite USB-DMX512 (non PRO) et clones FTDI simples.
    OpenDmx,
    /// DMX4ALL (NanoDMX, Mini-USB-DMX, USB-DMX STAGE-PROFI…).
    Dmx4All,
}

impl SerialInterface {
    pub const ALL: [Self; 3] = [Self::UsbPro, Self::OpenDmx, Self::Dmx4All];

    /// Identifiant stable, pour les réglages.
    pub fn id(self) -> &'static str {
        match self {
            Self::UsbPro => "usb-pro",
            Self::OpenDmx => "open-dmx",
            Self::Dmx4All => "dmx4all",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Nom court, pour la pastille de sortie.
    pub fn short_name(self) -> &'static str {
        match self {
            Self::UsbPro => "USB Pro",
            Self::OpenDmx => "Open DMX",
            Self::Dmx4All => "DMX4ALL",
        }
    }

    /// Nom complet, avec les modèles concernés.
    pub fn long_name(self) -> &'static str {
        match self {
            Self::UsbPro => "Enttec DMX USB Pro et compatibles",
            Self::OpenDmx => "Enttec Open DMX USB, Eurolite USB-DMX512 et clones FTDI",
            Self::Dmx4All => "DMX4ALL (NanoDMX, Mini-USB-DMX, STAGE-PROFI)",
        }
    }

    /// Essayée sur une vraie interface ?
    pub fn tested_on_hardware(self) -> bool {
        matches!(self, Self::UsbPro)
    }

    pub fn open(self, path: &str) -> Result<Box<dyn DmxOutput>, OutputError> {
        Ok(match self {
            Self::UsbPro => Box::new(crate::enttec::UsbPro::open(path)?),
            Self::OpenDmx => crate::opendmx::open(path)?,
            Self::Dmx4All => Box::new(crate::dmx4all::Dmx4All::open(path)?),
        })
    }
}

/// Mention pour les interfaces jamais essayées.
pub const UNTESTED: &str = "non testée sur matériel";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for kind in SerialInterface::ALL {
            assert_eq!(SerialInterface::from_id(kind.id()), Some(kind));
        }
        assert_eq!(SerialInterface::from_id("?"), None);
    }
}
