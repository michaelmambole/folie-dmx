use thiserror::Error;

use crate::Universe;

#[derive(Debug, Error)]
pub enum OutputError {
    #[error("erreur d'entrée/sortie : {0}")]
    Io(#[from] std::io::Error),
    #[error("erreur du port série : {0}")]
    Serial(serialport::Error),
    /// Le système refuse d'ouvrir l'interface (droits, ou port déjà pris sous Windows).
    #[error("accès refusé à l'interface ({0}). {ACCESS_HINT}")]
    Access(String),
    #[error("erreur USB : {0}")]
    Usb(String),
    #[error("réponse inattendue de l'interface : {0}")]
    Protocol(String),
    #[error("interface débranchée")]
    Disconnected,
}

/// Que faire quand l'accès à une interface est refusé, selon le système.
pub const ACCESS_HINT: &str = if cfg!(target_os = "linux") {
    "Sous Linux, votre compte doit avoir le droit d'utiliser les interfaces USB : \
     ajoutez-le au groupe dialout (sudo usermod -aG dialout $USER, puis fermez la session) \
     ou installez la règle udev de Folie-DMX (voir le manuel, chapitre Installation)."
} else if cfg!(windows) {
    "Une autre application utilise peut-être déjà ce port : fermez-la, puis réessayez."
} else {
    "Une autre application utilise peut-être déjà cette interface : fermez-la, puis réessayez."
};

impl From<serialport::Error> for OutputError {
    fn from(err: serialport::Error) -> Self {
        match err.kind() {
            serialport::ErrorKind::Io(std::io::ErrorKind::PermissionDenied) => OutputError::Access(err.description),
            _ => OutputError::Serial(err),
        }
    }
}

/// Une destination physique ou réseau pour un univers DMX.
///
/// Appelé depuis le thread du moteur à chaque trame : une implémentation
/// ne doit jamais bloquer longtemps.
pub trait DmxOutput: Send {
    fn name(&self) -> &str;
    fn send(&mut self, universe: &Universe) -> Result<(), OutputError>;

    /// `false` tant qu'une interface débranchée n'est pas revenue (elle est recherchée
    /// à chaque seconde par `send`).
    fn connected(&self) -> bool {
        true
    }
}

/// Rythme des tentatives de reconnexion : une par seconde, pas plus.
#[derive(Debug, Default)]
pub struct Retry {
    next: Option<std::time::Instant>,
}

impl Retry {
    pub const EVERY: std::time::Duration = std::time::Duration::from_secs(1);

    /// La liaison vient d'être perdue : première tentative dans une seconde.
    pub fn lost(&mut self, now: std::time::Instant) {
        self.next = Some(now + Self::EVERY);
    }

    /// Est-ce le moment d'essayer ? Si oui, la tentative suivante est prévue une seconde plus tard.
    pub fn due(&mut self, now: std::time::Instant) -> bool {
        match self.next {
            Some(at) if now < at => false,
            _ => {
                self.next = Some(now + Self::EVERY);
                true
            }
        }
    }
}

/// Sortie qui n'envoie rien : pour développer sans interface branchée.
#[derive(Debug, Default)]
pub struct NullOutput;

impl DmxOutput for NullOutput {
    fn name(&self) -> &str {
        "virtuelle"
    }

    fn send(&mut self, _universe: &Universe) -> Result<(), OutputError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn refused_port_explains_what_to_do() {
        let err: OutputError =
            serialport::Error::new(serialport::ErrorKind::Io(std::io::ErrorKind::PermissionDenied), "Permission denied").into();
        assert!(matches!(err, OutputError::Access(_)));
        let message = err.to_string();
        assert!(message.starts_with("accès refusé à l'interface (Permission denied)."), "{message}");
        if cfg!(target_os = "linux") {
            assert!(message.contains("dialout") && message.contains("udev"), "{message}");
        }
        let other: OutputError = serialport::Error::new(serialport::ErrorKind::NoDevice, "absent").into();
        assert!(matches!(other, OutputError::Serial(_)));
    }

    #[test]
    fn retries_once_per_second() {
        let start = Instant::now();
        let mut retry = Retry::default();
        retry.lost(start);
        assert!(!retry.due(start + Duration::from_millis(500)));
        assert!(retry.due(start + Duration::from_millis(1000)));
        assert!(!retry.due(start + Duration::from_millis(1500)), "pas deux fois dans la seconde");
        assert!(retry.due(start + Duration::from_millis(2001)));
    }
}
