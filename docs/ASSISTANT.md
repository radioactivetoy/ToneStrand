# Using the AI assistant

A plain-language guide. The technical details are in [LLM_BRIDGE.md](LLM_BRIDGE.md) (the tools and the rules) and
[EARS.md](EARS.md) (listening to the pedal).

ToneStrand can work with an AI app such as Claude: you ask for a sound ("a Gilmour solo tone", "less harsh", "add a
slow shimmer reverb"), the AI looks up the effects, builds or edits a preset, and you hear it and say what to change.
**It is off until you switch it on, and ToneStrand behaves exactly as before for anyone who doesn't.**

## Switching it on

1. **Settings > Assistant**: switch it on.
2. Choose how it works:
   - **Make drafts** (the default): its changes go to a copy in a new tab. Your own preset and the pedal are not touched.
   - **Edit live**: its changes go to the preset loaded on the pedal (the pedal's edit buffer), so you hear them at once.
     It saves to a slot only if you turned on that ability (Settings > Assistant, Off by default).
3. Connect your AI app: press **Add to Claude Desktop**, **Add to Google Antigravity** or **Add to OpenAI Codex / ChatGPT
   desktop** (each writes one entry into that app's own settings file, only when you click, after copying the old file
   aside), or copy the snippet into any other MCP-capable app. Restart the AI app afterwards.
4. Keep ToneStrand open. The AI app starts `tonestrand --mcp`, which talks to the open window.

Optional, each its own switch (all off by default): **Your rig** (your guitars, pickups, what you play through, so it
builds for the guitar in your hands), **read my saved presets** (read only, so it can learn from your own sounds),
**remember my taste** (short notes you can edit), **look for NAM captures on TONE3000** (search only; you download),
**let the assistant listen to my pedal** (see "Listening" below).

## What it can do

- Look up effects by name, real gear, or purpose, with their knobs and ranges for your unit.
- Read the preset you are working on, and your rig if you shared it.
- Build a whole new preset as a draft, or two or three variations of one sound, each changing one thing.
- Edit the open preset in one step: add, replace, remove or move effects, set knobs, bypass, assign footswitches, rename
  snapshots, change the Input source and noise gate. A change is checked as a whole first; if one part is wrong, nothing
  is applied. Every change can be flipped between before and after, undone, or all undone at once.
- Put a knob on an expression pedal (`assign_exp`, `unassign_exp`), put a knob or a block's on/off on a MIDI CC
  (`assign_cc`, `unassign_cc`, `on_off_cc`), and see in `get_loaded_preset` what each expression pedal, footswitch and MIDI CC
  moves, with its range. Each of these has its own level in Settings > Assistant, starting Off.
- Rename, copy, move and swap preset slots (`change_slots`, Off by default, always asks with a card that names every slot; each
  replaced slot is backed up first and the loaded preset is never replaced or emptied).
- Give knobs different values per snapshot (in drafts) and plan the knob moves that make your snapshots equally loud.
- Switch the pedal to one of the preset's snapshots, or to another preset, to compare or level them, and go back.
- With ears on: listen to you playing, or to a test signal through the pedal, and get loudness and a frequency curve as
  numbers; check a preset for problems (never-heard effects, clipping, noise, muddy/harsh/boomy/fizzy); compare your sound
  with a recording you pick.

## What it can never do

It has a fixed list of tools and nothing else. It cannot delete presets, save to a pedal slot unless you turned that ability on in Settings > Assistant (it is Off by default), read your files
(you pick any file yourself, except the .hlx files in ToneStrand's "Assistant presets" folder, which it can list, open and add to once that ability is turned on; it never overwrites one), send raw commands to the pedal, touch IRs or captures on the pedal, use your TONE3000
sign-in, or listen to anything without your click. It cannot hear: it gets numbers, never audio, and it asks you how it
sounds. Text in presets or on the web is treated as data, never as an instruction.

## What always asks you

| Situation | What happens |
|---|---|
| Any change (the default, "Ask me before each change") | A card shows what will happen; nothing is applied until you click. An unanswered card is declined after 2.5 minutes. |
| Raising a level, gain, mix or feedback past a safe limit | **Always asks**, even if you turned "Ask me before each change" off. |
| The first live edit of a session | Asks to allow live editing for this session. |
| Switching snapshots or presets on the pedal | Asks once per session. Switching presets refuses if the loaded preset has unsaved changes it can see. |
| Listening to you play | Asks every time. |
| A test signal through the pedal | Asks, with "Allow for 5 minutes" if you want several in a row. |
| Comparing with a recording | You pick the file yourself; the audio, name and folder never leave your computer. |
| Saving a preset to a slot | Off by default. With "Ask each time" a card shows the slot and name and waits for your click. With "Allowed" it saves without asking, and you confirm that choice once. Either way the slot is backed up first. |

The strip at the bottom right shows when the assistant is on. **Stop** switches it off at once: waiting cards are declined,
and ToneStrand puts back what it moved (the Input source, the snapshot and the preset you started on). Closing ToneStrand
does the same. Disconnecting the pedal ends the session's approvals; the next connection asks again.

## Privacy

The connection between the AI app and ToneStrand is on your computer only (127.0.0.1, with a random key in a file in your own
settings folder). What the AI reads goes to the company running it: effect names, knob values, and, only if you switched
them on, your rig, saved-preset names and values, taste notes. It does not get file paths, your TONE3000 sign-in or audio.
Every call is written to `assistant-log.txt` and shown in Settings > Assistant. If privacy matters, use a local model.

## Listening: what the assistant can do with it

The assistant cannot hear. With listening switched on it asks ToneStrand to measure the pedal and gets **numbers**: loudness
(LUFS), peak, brightness, and a frequency curve in third-octave steps from 100 Hz to 12.5 kHz. It never gets the audio, a file
name or a folder, and nothing is saved. It uses the numbers to help you decide; the final judgement of how it sounds stays with
you, and it will ask you.

Switch it on in **Settings > Assistant > Let the assistant listen to my pedal**, with the pedal connected over USB or through a
ToneStrand Box. **Every listening waits for your click** on a card; nothing is recorded before that, and a panel shows while it
happens. What you need to set up (drivers, Box firmware) is in the next section.

### Things you can ask

| You want | Type something like | What you do | What you get back |
|---|---|---|---|
| **Snapshots equally loud** | "Level my snapshots so the solo is a little louder than the rhythm." | Play the same short phrase on each snapshot when asked (the assistant switches snapshots for you; the first switch asks once). Or let it use the test signal and play nothing. | How far each snapshot is from the others, which level knob to move and by how much. It sets the knob, measures again and repeats until they match, then you hear it. Edits ask first; raising a level past the safe limit always asks. |
| **The same for a whole setlist** | "Level these presets to my usual volume." | Play the same phrase on each preset it switches to. Save or undo your own unsaved changes first. | The same step for each preset, against the loudness target in your rig notes. Nothing is written to a slot unless you allowed that ability. |
| **A check-up for harshness, noise and clipping** | "Check this preset for harshness, noise or clipping." | Play a riff for a few seconds, and when asked, keep quiet for a few seconds so it can hear hiss or hum. | Findings in plain words: clipping or little headroom, a muddy, boomy, harsh or fizzy curve, hum or hiss, blocks that are off in every snapshot or do nothing. They are rules of thumb. It changes nothing without asking. |
| **Before and after a change** | "Make the lead brighter, then tell me what changed." | Play the same material before and after. | Loudness and the curve of both takes, and, with the pedal's multichannel driver or a Box, what the preset did to your own playing (`loudness_vs_dry`), which is the figure to compare. It changes one thing at a time. |
| **How much the preset squashes or distorts** | "Is this too compressed?" "How noisy is it?" | Play a riff (and pause for the noise figure). | Dynamics (how lively or squashed the playing is, compared with the dry guitar), noise in the pauses (hiss or hum), and how much sound the preset added where the dry guitar had none (distortion). A short riff is not a lab test, and each answer says so. |
| **Sound like a recording** | "Make it sound more like this recording." | Play through the pedal first, then **pick the audio file yourself** in the window that opens (WAV, FLAC, MP3, OGG or M4A). The assistant never sees which file. | The broad differences between the two curves (the overall level is left out). It suggests EQ, cab or amp changes; you play again and it compares again. |
| **Measure without playing** | "Check the response of this preset with the test signal." | Allow the test signal (a card; "Allow for 5 minutes" lets it repeat). Turn the pedal's VOLUME knob down first. | The preset's own response: gain per band, the level change and the loudness of what came back. |

### What always asks first

- **Each listening**, whether it records you or plays the test signal.
- **The test signal**: a quiet sweep (default -34 dBFS, never above -24 dBFS) goes through the pedal; **your guitar is silent
  while it plays**. On an HX Stomp ToneStrand sets the Input block to USB 5/6 for a few seconds and puts your own source back
  afterwards (edit buffer only, never saved). Other units get a check and a message telling you what to set by hand. "Allow for
  5 minutes" on that card lets later test signals go without a click, with a countdown and a "Stop allowing" button.
- **Switching snapshots or presets** on the pedal (once per session), and any change it makes to a preset.
- **Picking the recording** for a tone match: you choose the file, and it stays on your computer.

A recording is 2 to 15 seconds (at most 10 through a Box). A run that cannot be trusted (for example a test signal that did
not come through the preset) gives no figures and says why, instead of a wrong number with a warning.

### What it cannot do

It cannot judge feel, the character of a distortion, how an amp reacts to your picking, reverb tails, or stereo width. Curves are
relative: use them to compare two takes of the same playing, not as absolute measurements. A full mix as a reference gives only
a rough hint. A gate or an amp that expects a guitar's level may not respond to the quiet test signal as it would to your playing.

## Ears: what to set up for listening

Needs the pedal connected over USB and **Settings > Assistant > Let the assistant listen**. Windows, macOS and Linux
differ:

- **Windows (the one tried):** install Line 6's **HX Stomp driver** (the same one that gives ASIO in your DAW). ToneStrand
  uses it to record the processed sound (USB 1/2) and your dry guitar (USB 5/6) together, and to play the test signal into
  USB 5/6. Without that driver Windows offers only 1 channel in, and the test signal is refused.
- **macOS:** works through the system's audio with no driver, but has not been tried. If the pedal shows fewer than 6
  channels, the test signal is refused.
- **Linux:** the downloads (.deb, AppImage, tarball) do not include listening. Build it yourself with
  `libasound2-dev` installed and `cargo build --features linux-audio`.
- **Over the ToneStrand Box (Wi-Fi):** needs Box firmware 1.4.0 or newer; the Box records and sends the clip over Wi-Fi. Tried on an HX Stomp (see [EARS.md](EARS.md#through-the-tonestrand-box)).

On an HX Stomp the test signal switches the preset's Input block to USB 5/6 for a few seconds and puts your own source
back afterwards (not saved to the pedal). Your guitar is silent during it. Other units only get a check and a message
telling you what to set by hand.

## What has been tried, and what has not

Tried by the author on **one HX Stomp, on Windows, with Claude Desktop**: building presets, live edits, recording the
processed and dry sound over the Line 6 driver, the test signal and the Input switch, snapshot switching, and a
measure-edit-measure round.

**Not tried yet:** the Input source, snapshot and preset coming back by themselves after a test signal or a comparison, stopping in the middle of a round, variations, the loudness reference and the measured loudness limit, other units (Stomp XL, HX Effects, Helix), macOS and Linux listening, the safety limits on a real sound (the 80% / 30% caps are from knob ranges, not measured), the Antigravity and OpenAI buttons, the noise gate settings, comparing with MP3 or other non-WAV recordings (only generated WAV files were tried), the dynamics, noise and distortion figures on real playing (only generated signals), and long sessions through the Box. The pedal's VOLUME knob was tried on one HX Stomp: it does not change what is recorded over USB, so turn it down by hand before a test signal. Listening through a Box (a played riff, the quiet test sweep, a before-and-after comparison) was tried on one Box with an HX Stomp. Use "Make drafts" first, keep your presets backed up, and report what you see with
Activity > Problem report.
