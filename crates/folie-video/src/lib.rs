//! Vidéo : des clips décodés par FFmpeg (un programme à part), calés sur une horloge, pour
//! une sortie plein écran sur un vidéoprojecteur.

mod decoder;
mod player;
pub mod tools;

pub use decoder::{Decoder, Frame, fit, still};
pub use player::{Picture, PlaySettings, VideoPlayer};
pub use tools::{ClipInfo, MISSING, audio, available, probe};
