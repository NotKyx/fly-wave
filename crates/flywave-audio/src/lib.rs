//! Plays the DJ's voice, and brings the equalizer to what Soloist plays.

pub mod decode;
pub mod eq;
pub mod playback;
mod resample;
pub mod route;
mod spectrum;
pub use spectrum::Spectrum;

pub use eq::{EqShared, EQ_BANDS, EQ_MAX_DB};
pub use decode::{decode, DecodedAudio};
pub use playback::Player;
