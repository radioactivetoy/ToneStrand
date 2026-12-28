# Ears: listening to the pedal

The assistant cannot hear audio. ToneStrand listens for it and gives it **numbers** (text), never the recording:
loudness (LUFS), peak, brightness and a third-octave frequency curve from 100 Hz to 12.5 kHz. Nothing is saved.
Switched on under Settings > Assistant ("Let the assistant listen to my pedal"); every listening waits for a click.

Tried on one HX Stomp on Windows (December 2026), and through a ToneStrand Box. macOS, Linux and other units are not tried. The automatic tests cover the measuring, with made-up signals. What you can ask the assistant to do with it, in plain words: [ASSISTANT.md](ASSISTANT.md#listening-what-the-assistant-can-do-with-it).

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
- The Input switch is on for the HX Stomp only; other units still have it by hand (see below). Switching back to the original source was not separately checked on a pedal.
- Sound over the Box's Wi-Fi is covered by the Box firmware's audio API, see "Through the ToneStrand Box" below.

## Failures stay out of the window

Listening runs in a helper process (`tonestrand --ears-helper test_signal|played <seconds>`, started by the window, stopped
after 60 s). The helper prints one line of JSON. If the pedal's driver or the audio path crashes, only the helper ends and the
assistant is told in plain words; the window and its unsaved drafts are not touched. The driver callback itself (`src/asio.rs`)
catches panics, and its buffer logic is plain code in `core/src/ears/capture.rs`, tested including a second take and a late block
(the first version emptied its channel list after the first take and the second take panicked inside the callback, which ended
the whole program).

## Input block: check, switch and put back

Before a test sweep the window reads the pedal's loaded preset (`Cmd::ReadInput`) and finds the first path's Input block
(`ears::input`). What happens next is decided in `ears::switch` (all steps and failures are tested there):

- **HX Stomp** (the only unit the command was checked on, 2026-12-24: the Input source was changed from ToneStrand's live
  preset and the pedal followed): the current source is noted, the Input block is set to USB 5/6 (op 42, key 51, edit buffer
  only, never saved), read back, the sweep runs, and the original source is set again and read back. The put-back happens after
  a failure, a timeout (90 s), a dead helper, or the assistant being switched off. If the pedal does not take the switch, the
  sweep does not run. If the original cannot be read, nothing is switched and the player is asked to set it by hand. If it
  cannot be put back (or the pedal disconnects), the answer carries a plain warning naming the source to set.
- **Other units**: read only. The sweep does not start when the Input block is not on the re-amp input (USB 5/6 on a Stomp-like
  unit, USB 3/4 on a Helix), and the answer says which to set. If the source cannot be read or has a number the program has no
  name for, the sweep runs and the answer says "not checked"; the match check still refuses a run that did not come through
  the preset.

The approval card says the guitar is silent during the test. "Allow for 5 minutes" on that card lets later test signals
(same fixed quiet level, with the same switch and put-back each time) go without a click; the strip shows the time left and a
"Stop allowing" button, and it ends by itself when the time is up, the pedal disconnects, another preset is loaded or the
assistant is switched off. Saving, preset edits and recording the player's playing keep their own rules.

## Tone match (a recording to sound like)

Tool `match_reference`. The player first plays through the pedal (`listen_to_pedal how=played`); ToneStrand keeps that
measurement's frequency curve in memory. The assistant then calls `match_reference`, which opens a card; the **player picks the
audio file** (WAV, FLAC, MP3, OGG, M4A) in a normal file dialog. The assistant never chooses, sees or names a file, and gets no
audio, file name or folder: only numbers. The file is read in `src/refaudio.rs` (symphonia, pure Rust), mixed to mono, and
measured like the pedal (`ears::tonematch`). Only the numbers are kept for the session, so after the assistant changes the
preset and the player plays again, a repeat call needs no new file (`new_file=true` asks for another one).

How the notes played are kept from misleading the match:
- Quiet stretches (more than 40 dB under the loudest 100 ms) are left out, and at most 120 s are measured.
- The overall level is left out: both curves are lined up on their average over 200 Hz to 4 kHz.
- Only **broad** differences are reported as tone: 3 dB or more (after a 1-2-1 smoothing) over two or more neighbouring
  third-octave bands. A single band 5 dB or more out, with quiet neighbours, is listed as "probably the notes".
- Bands more than 45 dB under the loudest in either curve are ignored.
- Short takes (reference under 8 s of playing, or the pedal under 4 s) carry a warning that the curve follows the notes.

A **full mix** is detected by its spectrum only: a lot of energy below 60 Hz (over -22 dB against 200 Hz to 1.5 kHz) or above
10 kHz (over -32 dB). Then the answer says it may be a full mix or a guitar without a speaker simulation and that the result is a
rough hint. A guitar alone with a very bright or bassy sound can be flagged too.

What it cannot match, and the answer says so: the character of the distortion, how the amp reacts to picking, dynamics,
reverb and delay, stereo width, and whether the two players played similar notes.

**Untested**: the file dialog and decoding with real MP3/FLAC/M4A files (tests use generated WAV files and signals), the
thresholds on real recordings (they come from generated signals and typical guitar spectra, not measured data), and how an
assistant uses the answer.

## Through the ToneStrand Box

The Box must be **ToneStrand Box 1.4.0 or newer**. It reports no firmware version, so the app reads the audio capability in `GET /api/relay`: `audio.version` 1 and `audio.revision` 2 or more. Revision 2 has correct sample bytes in every fetch (live pieces and whole clip alike, quiet clips too), the sweep, live fetching and 24000-frame pieces. A Box with no `audio`, or with audio but no revision (the test builds), counts as too old: the assistant is told to ask the player to update the Box to 1.4.0 or newer, or to use USB.

When the pedal is connected through a Box (the app's link is a Box), `listen_to_pedal how=played` asks the Box to record
instead of the computer's sound card. Protocol: `firmware/docs/audio-capture-protocol.md` in the tonestrand-box repository
(version 1, in the Box firmware since 1.4.0). `core/src/ears/boxaudio.rs`: `GET /api/relay` says whether the firmware can record (`audio` present);
`POST /api/audio/record?seconds=N` (at most 10), poll `/api/audio/status` until `ready`, fetch pair 1/2 (processed) and the dry
pair (5/6 on a Stomp, 7/8 on a Helix), then `POST /api/audio/discard`. The fetch keeps one HTTP connection open and asks for half a
second (24000 frames) per request with a 30 s timeout: the processed sound as pair `12` (stereo) and the dry guitar as its own
channel (`pair=5`, mono, 3 bytes a frame). Each piece is repeated up to 3 times at the same offset; firmware that refuses long
pieces or single channels gets 4096-frame pieces and the stereo pair instead. Fetching the whole clip is limited to 90 s.

On firmware that says `audio.live_fetch` in `GET /api/relay`, the pieces are fetched while the Box is still recording: each time
the status shows another half second, the app asks for it (`pair=12` and the dry channel; a sweep only `pair=12`); the Box answers
409 `not_yet` for anything beyond what is recorded. The panel keeps saying "Recording" until the Box is done. Two failed live
pieces end the live fetching for that clip; what was fetched stays and the rest comes after the recording, as without the flag
(this is also what happens when the transfer is slower than the recording). Without the flag nothing changes.

**Damaged clips.** After fetching, a clip is checked: the processed sound or the dry guitar is loud (RMS -30 dBFS or more) and as rough as
white noise (mean difference between neighbouring samples over RMS above 0.6; processed music is about 0.04, a dry guitar 0.15, the test sweep
0.23, a damaged Box clip 1.1 to 1.2). Neither alone is damage: a quiet room is rough but at -63 dBFS, and a clip decoded far too loud keeps its
roughness. Such a clip is fetched again in full after the recording (live fetching off) before it is discarded, and the second fetch is the one
measured. If that is still damaged, the answer is a plain error and no measurements (the Box's dropout count is not a trigger; the existing
limit of 50 ms of lost audio still applies).
The samples (24-bit, stereo) are mixed to mono and measured exactly as over USB, including the dry comparison. A clip with more
than 50 ms of lost audio is refused ("try again"); smaller losses are reported in `box_recording` as `lost_audio_ms` and `lost_audio_matters` (true from 10 ms). The Box's own dropout count is left out: it is over a hundred per clip when fetching while recording, for a few milliseconds, and made the assistant warn about nothing. The card says the Box
records and that it sends the clip over Wi-Fi.

### Faster listening and the level meter (Box audio revision 3)

If `GET /api/relay` lists `audio.channel_select` and `audio.levels_optional`, `POST /api/audio/record` also gets `channels=125&levels=0`
(`channels=12` for a sweep): the Box keeps only the processed pair and one dry channel (half the memory) and skips its own whole-clip level
measurement, which the app never read. The pieces fetched are the same bytes as before. `box_recording` in the answer then has `ready_after_s`
(request until the clip was ready; about the clip length plus this) and `box_ms` (the Box's `setup`, `stop` and `levels` phases) for finding what is slow.
Without the flags (revision 2) the request is unchanged.

`audio.meter` lists the live level meter (`core/src/ears/meter.rs`, window `src/window/meter_window.rs`, protocol in the Box repository's
`firmware/docs/audio-capture-protocol.md`): `POST /api/audio/meter?channels=125`, then `GET /api/audio/meter?id=N&since=S` about every 120 ms; the
Box answers finished 100 ms blocks (peak and RMS in dBFS per channel). The window shows the average over four blocks (energy mean, not LUFS: the
Box does not K-weight), a two-second peak hold and "too loud" for 3 s after a peak within 0.5 dB of full scale. The meter ends with
`POST /api/audio/stop`, and the Box ends it by itself after 6 s without a request. Listening and the meter exclude each other (the Box answers `busy`);
the app stops the meter when the assistant starts to listen.

### The test signal through the Box

`listen_to_pedal how=test_signal` works through a Box whose capability lists the `sweep` signal. The same approval card
(with "Allow for 5 minutes"), the same quiet level and -24 dBFS cap, the same two sweeps that must agree and the same Input
block switch and put-back (the editing connection runs through the Box as before). Per sweep: `POST /api/audio/record?seconds=7&signal=sweep&level_db=-34.0`;
the Box plays ToneStrand's exact sweep (1 s silence, 4 s log sweep 60 to 14000 Hz with 0.25 s fades, silence; formula in the
protocol and in `core/src/ears/signal.rs`) into the pedal's USB 5/6 and records 1/2; ToneStrand fetches it and aligns it by
cross-correlation. The status must report `signal.played` and a level at or under -24 dBFS and the level asked, else no figures.
The Box also keeps its own -24 dBFS limit, mutes if it hears nothing from the app for 6 s, and ends the signal with the
recording; `POST /api/audio/stop` ends it at once (sent when the assistant is switched off). It plays on USB 5/6 only, so a Helix
(re-amp on 3/4) is not supported through the Box yet.

**If the connection drops mid-test** (the Box's Wi-Fi, the USB cable): the assistant is told at once, with the source the
Input block may still be on. ToneStrand keeps the original source and, when the pedal can be reached again, reads the Input
block: if it still reads the re-amp input and the same preset is loaded, it sets the original back and reads it again, and says
so in the activity log; if another preset was loaded (which already drops the edit buffer) or the source changed, it leaves it
alone. After 10 minutes it gives up and tells the player which source to set by hand.

A Box whose firmware cannot record, or cannot play the test signal, answers in plain words that the pedal has to be plugged into
the computer by USB for that.

## More measurements (`extras`) and the change since the last take

`core/src/ears/extras.rs`, from the same samples: `dynamics` (crest and level spread of 100 ms levels while playing; against the dry
guitar when recorded), `noise` (quietest tenth of the 100 ms blocks; a real figure only when the take has a pause 25 dB under the
playing, `silence_found`, with hiss / hum / mixed), and `distortion` (share of the processed energy in third-octave bands where the
dry guitar was 20 dB under its strongest, plus the crest change; needs the dry channel; no scale from number to words yet).
`core/src/ears/compare.rs`: the answer for a second `played` take carries `change_since_previous_take` (loudness against dry,
brightness, curve shape changes of 1.5 dB or more, dynamics, distortion, noise when both had a pause, and whether preset, slot and
snapshot were the same). The previous take is kept in memory for the session. Not tuned on real riffs: thresholds are guesses.

## What the answer says about the pedal

Every listening answer has a `pedal` entry: the preset name, slot and snapshot that were active when it started (as ToneStrand
knows them from the pedal link), `changed_during_listening`, and the state at the end plus a warning if it changed. Without a
connected pedal it says it does not know. For playing, the response figures (gain per band) need the dry and processed sound
to be alike (correlation of at least 0.3) and leave out bands where the dry guitar is more than 20 dB under its strongest band.

`listen_to_pedal how=test_signal` takes an optional `level_dbfs` (peak of the sweep, default -34); the app clamps it to -24 and the
helper process gets it as a fourth argument. Through the Box it is sent as `level_db` with one decimal.

## The listening panel

While anything listens (USB or Box), the ToneStrand window shows a panel at the top until it ends, with a Cancel button:

- after the click on a recording of the player: "Get ready: recording starts in 3", so there is time to pick up the guitar;
- "Recording: play now" with the seconds left, only while the Box (its status `frames`) or the audio driver (frames delivered
  by its callbacks) really reports recording, never from a timer; a test sweep says "Playing the test sweep 1 of 2: you don't
  need to play" instead;
- "You can stop playing" as soon as the recording has ended, with the progress of the fetch over Wi-Fi, then "Measuring";
- "Done", or the error in plain words (it stays up 10 s).

The panel is in the middle of the window with a coloured frame (amber while getting ready or playing a sweep, red while the player must play, green once they can stop, orange for a problem); a finished panel has a Close button. For pictures, `TONESTRAND_LISTEN_DEMO=countdown|starting|recording|sweep|fetching|measuring|done|error|cancelled` shows it in one state.

Cancel stops at any point: the Box is told to stop and its clip is discarded, the helper process is stopped, and a sweep puts
the Input block back. A listening that is not over after 150 s is cancelled with an error. The helper prints its progress as
JSON lines (`{"progress":{...}}`) before its answer; `core/src/ears/progress.rs` holds the sink and the cancel flag.

**Tried** (HX Stomp, Windows, ToneStrand Box 1.4.0): a played riff, a quiet test sweep (-40 dBFS) and a before-and-after comparison through the Box, with live fetching; Wi-Fi stayed up. The unit tests use a fake Box that follows the protocol.

**Known issue (Box firmware):** after a Box restart that leaves the pedal powered, the pedal's editing channel can stop answering (ToneStrand: "did not answer the opening handshake"). Switch the Box's power off and on, or unplug the pedal's USB cable, wait at least 5 seconds and plug it back in. Listening itself is not affected.
