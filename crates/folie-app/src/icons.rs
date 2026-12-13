//! Icônes de Folie : un sous-ensemble de Tabler Icons (licence MIT), dans
//! assets/fonts/TablerIcons-Folie.ttf. Fichier produit par scripts/icons.py : ne pas
//! le modifier à la main.

/// Tabler « player-play ».
pub const PLAY: &str = "\u{ed46}";
/// Tabler « player-pause ».
pub const PAUSE: &str = "\u{ed45}";
/// Tabler « player-track-prev ».
pub const BACK: &str = "\u{ed4c}";
/// Tabler « player-stop ».
pub const STOP: &str = "\u{ed4a}";
/// Tabler « brightness-half ».
pub const DIMMER: &str = "\u{ee1a}";
/// Tabler « crosshair ».
pub const POSITION: &str = "\u{ec3e}";
/// Tabler « aperture ».
pub const GOBO: &str = "\u{eb58}";
/// Tabler « palette ».
pub const COLOR: &str = "\u{eb01}";
/// Tabler « cone ».
pub const BEAM: &str = "\u{efdd}";
/// Tabler « focus-2 ».
pub const FOCUS: &str = "\u{ebd3}";
/// Tabler « adjustments ».
pub const CONTROL: &str = "\u{ea03}";
/// Tabler « archive ».
pub const ARCHIVE: &str = "\u{ea0b}";
/// Tabler « square ».
pub const SQUARE: &str = "\u{eb2c}";
/// Tabler « hand-finger ».
pub const TAP: &str = "\u{ee94}";
/// Tabler « eraser ».
pub const ERASER: &str = "\u{eb8b}";
/// Tabler « player-play ».
pub const TRY: &str = "\u{ed46}";
/// Tabler « sun-high ».
pub const FULL: &str = "\u{f236}";
/// Tabler « minus ».
pub const REMOVE: &str = "\u{eaf2}";
/// Tabler « arrow-back-up ».
pub const RELEASE: &str = "\u{eb77}";
/// Tabler « lock ».
pub const PARK: &str = "\u{eae2}";
/// Tabler « clock-play ».
pub const PROG_TIME: &str = "\u{f549}";
/// Tabler « circle-dot ».
pub const STORE: &str = "\u{efb1}";
/// Tabler « eraser ».
pub const CLEAR: &str = "\u{eb8b}";
/// Tabler « eye-off ».
pub const BLIND: &str = "\u{ecf0}";
/// Tabler « bulb ».
pub const HIGHLIGHT: &str = "\u{ea51}";
/// Tabler « moon ».
pub const BLACKOUT: &str = "\u{eaf8}";
/// Tabler « plug-connected ».
pub const DMX: &str = "\u{f00a}";
/// Tabler « device-mobile ».
pub const REMOTE: &str = "\u{ea8a}";
/// Tabler « broadcast ».
pub const NETWORK: &str = "\u{f1e9}";

/// Toutes les icônes, pour vérifier qu'aucune ne manque à la police.
#[cfg(test)]
pub const ALL: [&str; 29] = [PLAY, PAUSE, BACK, STOP, DIMMER, POSITION, GOBO, COLOR, BEAM, FOCUS, CONTROL, ARCHIVE, SQUARE, TAP, ERASER, TRY, FULL, REMOVE, RELEASE, PARK, PROG_TIME, STORE, CLEAR, BLIND, HIGHLIGHT, BLACKOUT, DMX, REMOTE, NETWORK];
