//! "Ears": measuring a short recording of the pedal's sound.
//!
//! This is the measuring half only. It takes samples (mono, any sample rate) and returns numbers that
//! describe the sound: peak, loudness, and how the energy is spread over the spectrum. It never touches
//! the pedal, the sound card or the disk, so it is easy to test with made-up signals. Recording from the
//! pedal's USB audio, and giving the numbers to the assistant, are separate steps built on top of this.

pub mod boxaudio;
pub mod capture;
pub mod compare;
pub mod drivers;
pub mod extras;
mod fft;
pub mod input;
mod loudness;
pub mod meter;
pub mod progress;
mod report;
pub mod response;
pub mod samples;
pub mod session;
pub mod signal;
pub mod switch;
pub mod tonematch;

pub use report::{analyse, Band, CurvePoint, EarsError, EarsReport, BANDS, THIRD_OCTAVES};
