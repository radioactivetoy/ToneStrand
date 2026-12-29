//! The pedal's USB audio, for the assistant's "ears": record from it, or play the test signal into it and record.
//!
//! Only built where `cpal` is: Windows and macOS always, Linux with `--features linux-audio` (needs libasound2-dev).
//! The pedal shows up to the computer as an ordinary audio device next to the editing connection ToneStrand already
//! uses, so nothing here touches the editing link. Nothing was tried on a real pedal when this was written.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SampleFormat, SizedSample, Stream, StreamConfig};
use tonestrand_core::ears::progress::{self, Update};
use tonestrand_core::ears::session::{AudioIo, Recording};

/// Names the pedals show up under in the sound settings (lower case).
const NAMES: [&str; 4] = ["helix", "hx ", "line 6", "pod go"];
/// Which output channels (from 0) take the test signal: USB 5/6, the re-amp input of the HX Stomp (the one that goes
/// through the preset; USB 1/2 and 3/4 only play back to the outputs and skip it). Documented for the HX Stomp,
/// not checked for other units.
const PLAY_CHANNELS: [usize; 2] = [4, 5];
/// Which input channels (from 0) are the pedal's main output: USB 1/2.
const HEAR_CHANNELS: [usize; 2] = [0, 1];

static SWEEPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub struct PedalAudio {
    input: Device,
    output: Option<Device>,
    rate: u32,
    pub name: String,
    /// What a listening was recorded from, in words, for the assistant.
    pub description: String,
}

fn is_pedal(d: &Device) -> Option<String> {
    let n = d.description().ok()?.name().to_owned();
    let low = n.to_lowercase();
    NAMES.iter().any(|k| low.contains(k)).then_some(n)
}

/// Finds the pedal among the sound devices, or says what was found instead.
pub fn find() -> Result<PedalAudio, String> {
    let host = cpal::default_host();
    let inputs: Vec<Device> = host.input_devices().map_err(|e| format!("could not list sound devices: {e}"))?.collect();
    let seen: Vec<String> = inputs.iter().filter_map(|d| d.description().ok().map(|d| d.name().to_owned())).collect();
    let Some((input, name)) = inputs.into_iter().find_map(|d| is_pedal(&d).map(|n| (d, n))) else {
        return Err(format!(
            "no pedal found among the computer's sound inputs (seen: {}). Is the pedal plugged in over USB and its driver installed?",
            if seen.is_empty() { "none".to_owned() } else { seen.join(", ") }
        ));
    };
    let cfg = input.default_input_config().map_err(|e| format!("the pedal's audio input: {e}"))?;
    let rate = cfg.sample_rate();
    let channels = cfg.channels();
    let used = if channels >= 2 { "channels 1 and 2 averaged" } else { "its only channel" };
    let description = format!("{name} through Windows' or the system's normal audio, {channels} channel(s) offered, {used}; which of the pedal's signals that is, is not certain");
    let output = host.output_devices().ok().and_then(|mut o| o.find(|d| is_pedal(d).is_some()));
    Ok(PedalAudio { input, output, rate, name, description })
}

/// Runs `build` for the stream's sample type.
macro_rules! by_format {
    ($fmt:expr, $f:ident, $($arg:expr),*) => {
        match $fmt {
            SampleFormat::F32 => $f::<f32>($($arg),*),
            SampleFormat::I16 => $f::<i16>($($arg),*),
            SampleFormat::I32 => $f::<i32>($($arg),*),
            SampleFormat::U16 => $f::<u16>($($arg),*),
            other => Err(format!("the pedal's audio uses a sample format ToneStrand does not read ({other:?})")),
        }
    };
}

/// What the input callback fills. The sample count is an atomic so the waiting thread can read progress without
/// taking the lock the audio thread holds, and the buffer is sized before the stream starts so a push never allocates.
struct Sink {
    samples: Mutex<Vec<f32>>,
    count: AtomicUsize,
}

fn input_stream<T: SizedSample + 'static>(dev: &Device, cfg: &StreamConfig, sink: Arc<Sink>) -> Result<Stream, String>
where
    f32: FromSample<T>,
{
    let ch = cfg.channels as usize;
    dev.build_input_stream(
        *cfg,
        move |data: &[T], _| {
            // Nobody else holds the lock while recording; if it is ever poisoned, keep recording anyway.
            let mut s = sink.samples.lock().unwrap_or_else(|e| e.into_inner());
            for frame in data.chunks(ch) {
                let (mut sum, mut n) = (0.0f32, 0u32);
                for &c in &HEAR_CHANNELS {
                    if let Some(v) = frame.get(c) {
                        sum += f32::from_sample(*v);
                        n += 1;
                    }
                }
                s.push(sum / n.max(1) as f32);
            }
            sink.count.store(s.len(), Ordering::Relaxed);
        },
        |e| eprintln!("pedal audio input: {e}"),
        None,
    )
    .map_err(|e| format!("could not open the pedal's audio input: {e}"))
}

fn output_stream<T: SizedSample + FromSample<f32> + 'static>(
    dev: &Device,
    cfg: &StreamConfig,
    signal: Arc<Vec<f32>>,
) -> Result<Stream, String> {
    let ch = cfg.channels as usize;
    let mut at = 0usize;
    let targets: Vec<usize> = PLAY_CHANNELS.to_vec();
    dev.build_output_stream(
        *cfg,
        move |data: &mut [T], _| {
            for frame in data.chunks_mut(ch) {
                let v = signal.get(at).copied().unwrap_or(0.0);
                at += 1;
                for (c, out) in frame.iter_mut().enumerate() {
                    *out = T::from_sample(if targets.contains(&c) { v } else { 0.0 });
                }
            }
        },
        |e| eprintln!("pedal audio output: {e}"),
        None,
    )
    .map_err(|e| format!("could not open the pedal's audio output: {e}"))
}

impl PedalAudio {
    fn capture(&self, seconds: f64, play: Option<&[f32]>) -> Result<Recording, String> {
        let icfg = self.input.default_input_config().map_err(|e| e.to_string())?;
        let cfg: StreamConfig = icfg.into();
        // Room for the whole take (and a second of slack) before the stream starts, so the callback never grows it.
        let room = ((seconds + 1.0) * self.rate as f64) as usize * cfg.channels.max(1) as usize;
        let sink = Arc::new(Sink { samples: Mutex::new(Vec::with_capacity(room)), count: AtomicUsize::new(0) });
        let istream = by_format!(icfg.sample_format(), input_stream, &self.input, &cfg, sink.clone())?;
        istream.play().map_err(|e| format!("could not start recording: {e}"))?;
        let _ostream = match play {
            Some(signal) => {
                let out = self.output.as_ref().ok_or("the pedal has no audio output on this computer")?;
                let range = out
                    .supported_output_configs()
                    .map_err(|e| e.to_string())?
                    .find(|r| r.min_sample_rate() <= self.rate && self.rate <= r.max_sample_rate())
                    .ok_or("the pedal's audio output does not run at the same rate as its input")?
                    .with_sample_rate(self.rate);
                if (range.channels() as usize) <= PLAY_CHANNELS[1] {
                    return Err(format!(
                        "this audio path offers only {} output channels for the pedal, which play to its outputs and skip the preset. The test sweep needs USB 5/6 (the pedal's multichannel driver on Windows, or macOS).",
                        range.channels()
                    ));
                }
                let ocfg: StreamConfig = range.into();
                let s = by_format!(range.sample_format(), output_stream, out, &ocfg, Arc::new(signal.to_vec()))?;
                s.play().map_err(|e| format!("could not start playing: {e}"))?;
                Some(s)
            }
            None => None,
        };
        // Which test sweep this is (the helper plays two, one after the other).
        let run = if play.is_some() { SWEEPS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 } else { 0 };
        progress::report(Update::Starting);
        let start = Instant::now();
        let (per_second, mut said) = (self.rate as f64 * cfg.channels.max(1) as f64, -1.0);
        while start.elapsed() < Duration::from_secs_f64(seconds) {
            std::thread::sleep(Duration::from_millis(20));
            if progress::cancelled() {
                return Err(progress::CANCELLED.into());
            }
            // What the device has really delivered, not the clock: shown as recording once samples arrive.
            let got = sink.count.load(Ordering::Relaxed) as f64 / per_second;
            let left = ((seconds - got).max(0.0) * 5.0).round() / 5.0;
            if got > 0.0 && (left - said).abs() > 0.01 {
                said = left;
                progress::report(Update::Recording { seconds, left, run, runs: if play.is_some() { 2 } else { 0 } });
            }
        }
        drop(_ostream);
        drop(istream);
        progress::report(Update::Measuring);
        let samples = std::mem::take(&mut *sink.samples.lock().unwrap_or_else(|e| e.into_inner()));
        Ok(Recording {
            samples,
            sample_rate: self.rate,
            from: self.description.clone(),
            to: if play.is_some() { self.name.clone() } else { String::new() },
        })
    }
}

impl AudioIo for PedalAudio {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn record(&mut self, seconds: f64) -> Result<Recording, String> {
        self.capture(seconds, None)
    }
    fn play_and_record(&mut self, signal: &[f32]) -> Result<Recording, String> {
        let secs = signal.len() as f64 / self.rate as f64 + 0.5;
        self.capture(secs, Some(signal))
    }
}
