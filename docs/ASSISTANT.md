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
**let the assistant listen to my pedal** (see Ears below).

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

## Ears: listening to the pedal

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

**Not tried yet:** the Input source, snapshot and preset coming back by themselves after a test signal or a comparison, stopping in the middle of a round, variations, the loudness reference, other units (Stomp XL, HX Effects, Helix), macOS and Linux listening, the safety limits on a real
sound (the 80% / 30% caps are from knob ranges, not measured), the Antigravity and OpenAI buttons, the noise gate
settings, comparing with MP3 or other non-WAV recordings (only generated WAV files were tried), whether the pedal's volume knob changes the recorded loudness,
and long sessions through the Box. Use "Make drafts" first, keep your presets backed up, and report what you see with
Activity > Problem report.
