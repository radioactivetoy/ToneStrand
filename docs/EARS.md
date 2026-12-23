# Ears: listening to the pedal

The assistant cannot hear audio. ToneStrand listens for it and gives it **numbers** (text), never the recording:
loudness (LUFS), peak, brightness and a third-octave frequency curve from 100 Hz to 12.5 kHz. Nothing is saved.
Switched on under Settings > Assistant ("Let the assistant listen to my pedal"); every listening waits for a click.

Not tried on a real pedal yet. What the tests cover is the measuring, with made-up signals.

## Two ways to measure (tool `listen_to_pedal`)

- **played**: ToneStrand records 2 to 15 seconds from the pedal's USB audio while the player plays. The curve is
  relative to its loudest band (a guitar's own spectrum is not flat), LUFS compares between calls.
- **test_signal**: ToneStrand plays a quiet logarithmic sweep (60 Hz to 14 kHz, 4 s, default -34 dBFS, never above
  -24 dBFS) into the pedal and records what comes back. It compares the two: delay, level change and gain per
  third-octave band, so the curve is the preset's own response. The sweep comes out of whatever the pedal is
  connected to, so the card says so, it starts quiet (fades in) and plays only after the click.

## Code

| Where | What |
|---|---|
| `core/src/ears/` | `report.rs` (peak, RMS, brightness, 7 bands, third-octave curve), `loudness.rs` (BS.1770 mono), `fft.rs`, `signal.rs` (sweep, level cap), `response.rs` (delay by cross-correlation, gain per band), `session.rs` (`AudioIo` and `InputRoute` traits, `listen_played`, `listen_signal`; a guard puts the input back whatever happens). No sound card in core. |
| `src/audio.rs` | The sound card with `cpal`: finds the pedal by name (Helix, HX, Line 6, POD Go), records channels 1/2, plays the sweep on channels 3/4 (if the unit has four or more). |
| `src/window/llm.rs` | The settings check, the card and the background run. |

## Build

`src/audio.rs` is built on Windows and macOS always. On Linux it needs the ALSA development package, so it is a
feature there: `sudo apt install libasound2-dev`, then `cargo build --features linux-audio`. The default Linux build,
CI and the .deb/AppImage do not include it (listening then answers "this build cannot listen").

## Open points (need the pedal)

- The channels (record 1/2, play 3/4) and whether the unit takes a re-amp return over USB are **assumptions**; the
  pedal's USB audio description decides. Windows needs the Line 6 driver to show the audio device.
- Switching the preset's Input block to USB (edit buffer only, put back after, also after an error or a lost
  connection) is built and tested with fakes (`InputRoute`), but not hooked to the pedal: for now the player sets the
  Input block, and the card says so.
- Not covered: sound over the Box's Wi-Fi (the Box firmware does not carry audio; see the evaluation in the project thread).
