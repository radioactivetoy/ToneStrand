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
| `src/audio.rs` | The sound card with `cpal`: finds the pedal by name (Helix, HX, Line 6, POD Go), records channels 1/2, plays the sweep on channels 5/6, and refuses the sweep when fewer than 6 channels are offered (Windows' normal path offers 2). |
| `core/src/ears/drivers.rs` | Which registered ASIO driver belongs to the connected pedal (by the audio device's name: "ASIO HX Stomp" for a Line 6 HX Stomp) and which channels it uses. Other Line 6 products' drivers (POD Express, THR II) and other makers' are never opened; another unit's driver is never used as a fallback (different channel map). |
| `src/asio.rs` | Windows only: the pedal's multichannel driver, called through COM in plain Rust (no C compiler). Records USB 1/2 (processed) and 5/6 (dry guitar) together, and plays the sweep into USB 5/6. |
| `src/window/llm.rs` | The settings check, the card and the background run. |

## Build

`src/audio.rs` is built on Windows and macOS always. On Linux it needs the ALSA development package, so it is a
feature there: `sudo apt install libasound2-dev`, then `cargo build --features linux-audio`. The default Linux build,
CI and the .deb/AppImage do not include it (listening then answers "this build cannot listen").

## When a run is trusted

A run that can't be trusted gives **no level figures** and says why, instead of a wrong number with a warning.
- **Sweep:** played twice. Each recording must contain the sweep clearly (the correlation peak must stand at least 12 times
  above the correlation's own spread; noise alone stays under about 6) at a believable delay (up to 0.3 s), and the two
  level changes must agree within 1.5 dB. Otherwise the answer says to check the Input block (USB 5/6), gates and
  modulation (tremolo...) in the preset.
- **Played with the dry guitar:** the processed sound must be like the dry one (correlation at least 0.15 within 50 ms),
  else the per-band figures are left out; the loudness comparison against the dry guitar does not need alignment and stays.
- **Bands:** a band or third-octave point is reported only where the input has energy within 30 dB of its strongest band
  (a guitar has little above 3 kHz; the output there is mostly what an amp adds). A distorting preset's gains still
  include the harmonics it adds.
- Not yet checked on a real pedal: the sweep level. It is quiet (default -34 dBFS, cap -24 dBFS) and a preset with a gate
  or an amp that expects a guitar's level may not respond to it as to a guitar.

## The HX Stomp's USB channels

Documented (HX Stomp manual excerpt and the community Helix Help page, https://helixhelp.netlify.app/tips-and-guides/universal/usb-audio):
USB out 1/2 is the processed stereo signal, 5/6 the dry guitar (DI), 7/8 the unprocessed Aux; the re-amp input is USB 5/6
with the preset's **Input block set to "USB 5/6"**; inputs 1/2 and 3/4 only play back and skip the preset. The pedal's
USB descriptor (UAC 2.0, 8 channels each way, 48 kHz, 24 bit in 4-byte slots) was read on a real HX Stomp.
Windows' normal audio path shows only 1 recording and 2 playback channels, so the dry channel and the re-amp input
are out of reach there; the pedal's multichannel driver is the way.

## Licence and trademark

<img src="../assets/logos/asio-compatible-logo.png" alt="ASIO compatible" width="120">

ASIO® is a registered trademark of Steinberg Media Technologies GmbH.

`src/asio.rs` is written from the interface definition in Steinberg's ASIO SDK (version 2.3.4 or newer), which Steinberg
offers under the GPL version 3 or a proprietary agreement; ToneStrand uses the GPL option and compiles none of the SDK's
files. ASIO is a registered trademark of Steinberg Media Technologies GmbH. The word is kept out of the app's screens;
Steinberg's usage guidelines (logo next to the term, this attribution in credits and documentation) apply to the places
that do say it, like this page and the README's credits.

## Open points (need the pedal)

- `src/asio.rs` has never run against a real driver: finding it in the registry, the COM calls, the buffer formats and
  the channel order (channel i = USB i+1) are untested. The answer names the channels it used (`recorded_from`).
- Other units (Helix Floor/LT/Rack) have other channel maps (re-amp in is USB 3/4 there); only the HX Stomp's is built in.
- Switching the preset's Input block to USB (edit buffer only, put back after, also after an error or a lost
  connection) is built and tested with fakes (`InputRoute`), but not hooked to the pedal: for now the player sets the
  Input block, and the card says so.
- Not covered: sound over the Box's Wi-Fi (the Box firmware does not carry audio; see the evaluation in the project thread).

## Failures stay out of the window

Listening runs in a helper process (`tonestrand --ears-helper test_signal|played <seconds>`, started by the window, stopped
after 60 s). The helper prints one line of JSON. If the pedal's driver or the audio path crashes, only the helper ends and the
assistant is told in plain words; the window and its unsaved drafts are not touched. The driver callback itself (`src/asio.rs`)
catches panics, and its buffer logic is plain code in `core/src/ears/capture.rs`, tested including a second take and a late block
(the first version emptied its channel list after the first take and the second take panicked inside the callback, which ended
the whole program).

## Input block check (read only)

Before a test sweep the window asks the pedal for the loaded preset (`Cmd::ReadInput`) and reads the first path's Input block
source (`ears::input`). If it is not the unit's re-amp input (USB 5/6 on a Stomp, USB 3/4 on a Helix) the sweep does not start
and the assistant is told which source it has and which to set. If the source cannot be read, has a number the program has no
name for, or the pedal does not answer in 8 s, the sweep runs and the answer says "not checked"; the match check still refuses
a run that did not come through the preset. Nothing is written to the pedal. Switching the source from ToneStrand is not built:
the code path (op 42, key 51, the editor's Source dropdown) has not been checked on a pedal.
