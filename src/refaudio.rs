//! Reads an audio file the player picked (WAV, FLAC, MP3, OGG, M4A/AAC) into mono samples for the tone match.
//! The file is only read here, on this computer; nothing of it is kept after the numbers are made.

use std::path::Path;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Mono samples (channels averaged) and the sample rate. Stops after `max_seconds`.
pub fn read_mono(path: &Path, max_seconds: f64) -> Result<(Vec<f32>, u32), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("could not open the file: {e}"))?;
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|_| "this does not look like an audio file ToneStrand can read (WAV, FLAC, MP3, OGG and M4A work)".to_owned())?;
    let mut format = probed.format;
    let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).ok_or("the file has no audio in it")?.clone();
    let rate = track.codec_params.sample_rate.ok_or("the file does not say its sample rate")?;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| "ToneStrand cannot decode this kind of audio".to_owned())?;
    let limit = (max_seconds * rate as f64) as usize;
    let mut out: Vec<f32> = Vec::new();
    while out.len() < limit {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(format!("could not read the file: {e}")),
        };
        if packet.track_id() != track.id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = *buf.spec();
                let ch = spec.channels.count().max(1);
                let mut s = SampleBuffer::<f32>::new(buf.capacity() as u64, spec);
                s.copy_interleaved_ref(buf);
                out.extend(s.samples().chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32));
            }
            Err(Error::DecodeError(_)) => continue, // a damaged packet is skipped
            Err(e) => return Err(format!("could not decode the file: {e}")),
        }
    }
    if out.is_empty() {
        return Err("no audio could be read from the file".into());
    }
    Ok((out, rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(rate: u32, channels: u16, samples: &[i16]) -> Vec<u8> {
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut v = Vec::new();
        v.extend(b"RIFF");
        v.extend((36 + data.len() as u32).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(channels.to_le_bytes());
        v.extend(rate.to_le_bytes());
        v.extend((rate * channels as u32 * 2).to_le_bytes());
        v.extend((channels * 2).to_le_bytes());
        v.extend(16u16.to_le_bytes());
        v.extend(b"data");
        v.extend((data.len() as u32).to_le_bytes());
        v.extend(data);
        v
    }

    fn temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("tonestrand-refaudio-{}-{name}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn a_stereo_wav_becomes_mono_at_its_rate() {
        let frames: Vec<i16> = (0..4800).flat_map(|i| [(i % 100) as i16 * 100, -((i % 100) as i16) * 100]).collect();
        let p = temp("stereo.wav", &wav(48_000, 2, &frames));
        let (s, rate) = read_mono(&p, 10.0).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!((rate, s.len()), (48_000, 4800));
        assert!(s.iter().all(|v| v.abs() < 1e-4), "left and right cancel to silence");
    }

    #[test]
    fn something_that_is_not_audio_is_refused_in_plain_words() {
        let p = temp("notes.txt", b"this is not audio at all, just some text to read");
        let e = read_mono(&p, 10.0).unwrap_err();
        let _ = std::fs::remove_file(&p);
        assert!(e.contains("does not look like an audio file"), "{e}");
        assert!(read_mono(Path::new("/nonexistent/x.wav"), 10.0).unwrap_err().contains("could not open"));
    }

    #[test]
    fn a_long_file_is_read_only_up_to_the_limit() {
        let p = temp("long.wav", &wav(8000, 1, &vec![1000i16; 8000 * 5]));
        let (s, _) = read_mono(&p, 2.0).unwrap();
        let _ = std::fs::remove_file(&p);
        assert!(s.len() >= 16_000 && s.len() < 8000 * 5, "{}", s.len());
    }
}
