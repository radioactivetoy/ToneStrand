# ToneStrand

A desktop editor for Line 6 Helix-family pedals (HX Stomp, HX Stomp XL, HX Effects, Helix Floor / LT / Rack).
Connect over **USB**, or wirelessly through a [**ToneStrand Box**](https://github.com/radioactivetoy/tonestrand-box).
Edit every knob, steer an effect's character on a **Focus** pad, and, if you switch it on, ask an **AI assistant** such as
Claude to build, tweak and level presets with you.

One self-contained program (Rust, [egui](https://github.com/emilk/egui)). No account, no cloud: your presets are not sent
anywhere. It only asks GitHub for a newer version when it starts, and you can turn that off.

![The ToneStrand editor with the sample preset: the signal chain on top, the selected amp's knobs below, snapshots and the DSP meter above the chain; the preset list on the left is empty because no pedal is connected](docs/images/editor.png)

*The editor, here with the built-in sample preset and no pedal. With a pedal connected its preset list fills the left side and every change is heard at once.*

## What you can do

**Edit**
- Change the preset loaded on the pedal and hear it at once; **Save on pedal** keeps it.
- Draw and edit the signal chain: drag blocks, split and merge paths, add effects, FX loops, sends and returns.
- Work on `.hlx` files and the pedal's own presets without a pedal, with undo and redo, then send them to any slot.
- Set footswitches, expression pedals (with a range slider), snapshots, MIDI CC and the whole Command Center.
- Compare two presets or two snapshots.

**Shape the sound**
- **Focus mode**: a pad over an effect's photo that moves several knobs at once between five named tones.
- **Follows the pedal**: what you change on the pedal shows on the screen.
- Try effects and amps one after another, and go back to what was there.

**Keep things in order**
- A library of presets on your computer, in folders, with tags and search.
- IRs and NAM captures: list, upload, download and rename them, and browse **TONE3000**.
- Backups before every write, and a restore with a list of what it holds.

**Ask an assistant** (optional, off until you switch it on): see [below](#the-ai-assistant).

The full list, with pictures: [docs/FEATURES.md](docs/FEATURES.md).

## Focus mode

![The Focus pad over the US Deluxe Nrm amp's photo: five named tones in the corners and the middle, a puck, and the knobs beside it with dots on the ones that moved](docs/images/focus-mode.png)

Press **Focus** in an amp's or effect's header. Its photo becomes a pad with five named tones. Drag on it and several knobs move
together; the pedal follows live. Nothing is written until you click or drag, and Revert goes back. Used on an HX Stomp; the
other units have not been tried. How it works: [docs/FOCUS_MODE.md](docs/FOCUS_MODE.md).

## The library

![The library page: preset cards with their effects and folders, a search box on top, folders on the left](docs/images/library.png)

Presets kept on this computer, in folders you make, searchable by name, effect, snapshot name or tag. It also imports HX Edit
backups and setlists, and converts between units with a report of what does not fit.

## Controllers and the Command Center

![The Command Center tab of the Controllers card: a grid of the pedal's triggers with the selected trigger's command and values below](docs/images/command-center.png)

On an HX Stomp, a grid of the pedal's triggers (instant commands, footswitches, expression pedals) with an editor for every
command type. Values are kept per snapshot and checked by reading them back. More: [docs/COMMAND_CENTER.md](docs/COMMAND_CENTER.md).

## TONE3000 captures

![The TONE3000 page: search and filter chips on top, and NAM captures as picture cards (made-up demo data)](docs/images/tone3000-grid.png)

Under IRs > TONE3000 (sign in with your TONE3000 account) you can search NAM captures, sort and filter them, and download one to
your library with its creator, licence and page beside it. More: [docs/TONE3000.md](docs/TONE3000.md).

## The AI assistant

![Settings, Assistant: the switch, then each ability the assistant may have, every one with Off, Ask each time or Allowed, and the buttons that add ToneStrand to an AI app](docs/images/assistant-settings.png)

Off until you switch it on in **Settings > Assistant**. An AI app such as Claude then looks up effects, builds presets and
variations, and edits the open preset, as a draft copy or live on the pedal. It knows your rig and the unit's limits.

- Each ability beyond reading has its own level: **Off**, **Ask each time** or **Allowed**. New ones start Off.
- Every change is checked first, can be undone, and asks where it matters (a big level raise always asks).
- It saves to a slot only if you turned that on, and the slot is backed up first.

### Listening

With **Let the assistant listen to my pedal** on, the assistant can measure what the pedal sounds like. It gets **numbers**
(loudness, peak, a frequency curve), never the audio. Every listening waits for your click. Things you can ask:

- "Level my snapshots so the solo is a little louder." You play the same phrase on each, or allow the quiet test signal.
- "Check this preset for harshness, noise or clipping." You play a riff and keep quiet for a few seconds.
- "Make the lead brighter, then tell me what changed." It measures before and after.
- "Make it sound more like this recording." You pick the file yourself; the assistant never sees which.

It works over USB (on Windows with Line 6's HX Stomp driver) or through a Box (firmware 1.4.0 or newer). Tried on an HX Stomp only.
Examples, what you do for each, and what always asks: [Listening in docs/ASSISTANT.md](docs/ASSISTANT.md#listening-what-the-assistant-can-do-with-it).
How it works: [docs/EARS.md](docs/EARS.md) and [docs/LLM_BRIDGE.md](docs/LLM_BRIDGE.md).

## Download and start

Get the latest build from the [Releases](https://github.com/radioactivetoy/ToneStrand/releases) page.

| System | File | Notes |
|---|---|---|
| Windows | `ToneStrand-Setup-<version>.exe` | Installs for your user, no administrator rights. Next to it is a `.sha256` checksum (the app's "Update now" checks it). |
| Windows | `ToneStrand-<version>-windows.zip` | Portable: unzip anywhere and run `tonestrand.exe`. |
| Android | `ToneStrand-<version>-android-arm64.apk` | For arm64 **tablets** (phones are not supported yet). Sideloaded, tried on one tablet. Mainly for editing through a Box. |
| Linux | `.deb` or `.tar.gz` (64-bit) | Experimental, not tried with a pedal yet. [Linux notes](docs/GETTING-STARTED.md#linux-experimental). |
| macOS | build from source | CI builds it; nobody has run it. |

The program is not code-signed, so Windows SmartScreen may warn the first time: choose **More info**, then **Run anyway**.
HX Edit is **not** needed; if it is installed and newer than the built-in list (made from HX Edit 3.82), ToneStrand reads effect
names and ranges from its files instead. To build it yourself: [docs/BUILDING.md](docs/BUILDING.md).

From download to the first edit: [docs/GETTING-STARTED.md](docs/GETTING-STARTED.md). If something goes wrong:
[docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md).

## Your presets are backed up

- Every write to a preset slot ("Save on pedal" included), and every IR upload or removal, backs up what was there first, then
  reads the write back. If no backup can be made, nothing is written.
- Backups are in `Pedal backups` in your library folder. ToneStrand keeps the newest 10 of each slot, or those of the last 30
  days (Settings > Pedal). Older ones go to the Recycle Bin on Windows and are deleted for good on Android and macOS.
  Backups you start yourself (the **Backups** menu) are never deleted.
- A backed-up preset is a `.hxpreset` file with a small `.name` file beside it holding the exact name: keep the two together.

## Your settings file

ToneStrand keeps its settings in `%APPDATA%\ToneStrand\settings.json` (on macOS and Linux, in
the system's config folder). When you pair a ToneStrand Box, the secret **pairing token** the box
gives this computer is stored in that file as plain text. Anyone who has a copy can control
that box from the same network, for example to send presets to the pedal.

**Don't share `settings.json`**, in bug reports, screenshots, chat or a public repository.
"Forget" next to a box under Settings removes its token from this computer only; it does not
necessarily make the box reject that token. If a copy may have leaked, also reset the box's
pairings as the box's own documentation describes, then pair again.

## The ToneStrand Box (wireless)

A small box (a Waveshare ESP32-P4-NANO) that you plug the pedal into by USB. It puts the pedal on your Wi-Fi, so ToneStrand edits
it with no cable to the computer. Where there is no Wi-Fi, hold BOOT for a few seconds and the box makes its own network (**direct
mode**). It only passes the pedal's USB traffic along; it never reads or changes your presets. It can also be a Bluetooth MIDI
device for setlist apps, off until you switch it on (Settings, ToneStrand Boxes; needs Box 1.5.0 or newer).

- Firmware, browser flasher (desktop Chrome or Edge), build and setup guides: **[radioactivetoy/tonestrand-box](https://github.com/radioactivetoy/tonestrand-box)**
  (flash it from https://radioactivetoy.github.io/tonestrand-box/).
- In the app, pick the box in the **Connect** menu. The first time, press **Pair**, then press **BOOT** on the box once.
- The box talks plain HTTP: use it on networks you trust, or in direct mode. A paired box that turns up at a new address is not
  followed without asking you first.
- Known issues (an occasional failed connection, a pedal that stops answering after a box restart): [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md#known-issues-with-the-box-150).
- It is a fork of the [Helrig Box](https://github.com/maveric1977/helrig-box) by maveric1977, whose firmware is
  [ToneRelay](https://github.com/maveric1977/ToneRelay) by Mark Peskett and maveric1977. The box repository says what is theirs and what we changed
  (`PROVENANCE.md`). ToneStrand also still works with a Helrig Box.
- Tested on one board with an HX Stomp (Wi-Fi, direct mode and listening). What is and is not verified: the box repository's `docs/status.md`.

## Documentation

| File | For |
|---|---|
| [docs/FEATURES.md](docs/FEATURES.md) | Everything ToneStrand does, with pictures |
| [docs/GETTING-STARTED.md](docs/GETTING-STARTED.md) | From download to the first edit: install, connect over USB or a Box, backups, Gig check |
| [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md) | The messages ToneStrand shows, what they mean and what to do |
| [docs/BUILDING.md](docs/BUILDING.md) | Toolchains, platform requirements, build and test commands |
| [docs/INSPECTION.md](docs/INSPECTION.md) | Test builds that an assistant can see and click through (never in a release) |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | How the program is organised: modules, threads, data flow, UI |
| [docs/PROTOCOL.md](docs/PROTOCOL.md) | The pedal's USB protocol and the box relay (ToneRelay) |
| [docs/FILE_FORMATS.md](docs/FILE_FORMATS.md) | Preset documents, `.hlx`, `.hxb`/`.hls`, IR `.wav`, NAM conversion |
| [docs/COMMAND_CENTER.md](docs/COMMAND_CENTER.md) | Command Center: slots, command types, document layout, live editing |
| [docs/FOCUS_MODE.md](docs/FOCUS_MODE.md) | Focus mode: what it is, how to use it, where the tones come from, how the pack is made |
| [docs/TONE3000.md](docs/TONE3000.md) | The TONE3000 capture browser: sign-in, search, download, what the API gives and what was checked live |
| [docs/ASSISTANT.md](docs/ASSISTANT.md) | The AI assistant in plain words: switching it on, what it can and cannot do, what always asks, listening to the pedal |
| [docs/LLM_BRIDGE.md](docs/LLM_BRIDGE.md) | The AI assistant (MCP): what it can do, the safety rules, how to connect it |
| [docs/EARS.md](docs/EARS.md) | Listening to the pedal: what is recorded, the measurements, drivers per system, what was tried |
| [docs/HXTRA.md](docs/HXTRA.md) | HXtra firmware: how its snapshots 4-6 are stored and what ToneStrand shows |
| [docs/FOLLOWING.md](docs/FOLLOWING.md) | Which changes made on the pedal show on the screen |
| [docs/archive/](docs/archive/README.md) | Historical plans and specs (out of date, kept for reference) |
| [docs/HARDWARE-TEST.md](docs/HARDWARE-TEST.md) | Checklist for testing on a pedal |
| [docs/REVIEW-2026-12.md](docs/REVIEW-2026-12.md) | The December 2026 code review |
| [docs/ANDROID.md](docs/ANDROID.md) | The Android app: building, what has been tried, releasing |
| [AGENTS.md](AGENTS.md) | Working rules and checklists for coding agents (Claude, Antigravity, ...) |

## Status

**Version 1.4.** Built and checked on an HX Stomp. The other units follow their documented layouts and have not been tried on real
hardware, so back up before writing to them. Used daily on an HX Stomp over USB and through a ToneStrand Box. The assistant and
its listening were tried on an HX Stomp on Windows only. Windows, and the Android app on one tablet, are what has been tried; the Linux build is new. What is not yet tried on hardware:
[AGENTS.md](AGENTS.md#known-gaps-and-unverified-areas).

A user reported a Helix LT working over USB (connecting, presets, paths, swapping effects, switching blocks, editing parameters;
not tried by the author). The unit menu showed "Helix Floor" for it: pick Helix LT in the Unit menu.

## Third-party material and trademarks

ToneStrand is a free, non-commercial project. It is not affiliated with, endorsed by or
supported by Line 6, Yamaha Guitar Group, or the makers of the Helrig Box.

### Line 6 material

- **Effect photos and descriptions** (`assets/models/`) are taken from Line 6's firmware
  release notes.
- **Effects lists** (`catalogs/`): effect names, knob names and ranges, and categories, converted
  from HX Edit's resource files into one compressed file per HX Edit version.
- **Focus mode tones** (`focus/`): each effect's five named tones (their names and values) are Line 6's, from Helix Stadium Native's
  `focus-view-xy-defaults`, converted into one compressed file per Helix Stadium Native version and matched to the pedal's effects
  (parameters that are the same in all five tones are left out). They are Stadium's tones played on the pedal's own DSP, so close but not identical.
- **Effect-type icons** (`assets/block Images/`) are Line 6 artwork from HX Edit / Helix Stadium.

This material is © Yamaha Guitar Group, Inc. (Line 6) and remains theirs. It is included free of
charge, only to show which effect is which, and nothing in ToneStrand is sold.

**Removal on request:** if you hold rights to any of this material and want it removed,
please [open an issue](https://github.com/radioactivetoy/ToneStrand/issues) and it will be
taken down promptly.

### Trademarks and model names

- Line 6, Helix, HX Stomp, HX Stomp XL, HX Effects, HX Edit, and the names of Line 6's
  amp, cab and effect models are trademarks of Yamaha Guitar Group, Inc. They are used here
  only to name the devices and effects ToneStrand works with.
- **Real gear names** (an optional setting, e.g. "based on Fender® Deluxe Reverb®") are
  trademarks of their respective owners. Those owners are not associated with Line 6 or with
  ToneStrand and have not endorsed either. The names are used only to describe the sound each
  model is designed to recall, and in this project's own words.
- ASIO® is a registered trademark of Steinberg Media Technologies GmbH. ToneStrand's optional "ears" (the assistant
  listening to the pedal, Windows) call the pedal's multichannel driver through that interface, using Steinberg's ASIO SDK
  under its GPL version 3 option. See [docs/EARS.md](docs/EARS.md).

  <img src="assets/logos/asio-compatible-logo.png" alt="ASIO compatible" width="120">
- Helrig Box is the name of its makers' product and is used only to say ToneStrand works with it.
  See the box's build guide at [box.helrig.com](https://box.helrig.com/), its repository
  [maveric1977/helrig-box](https://github.com/maveric1977/helrig-box), and the open-source
  [ToneRelay](https://github.com/mpeskett88/ToneRelay) Wi-Fi relay by Mark Peskett that its
  firmware is built on.

### Other sources

- The NAM converter follows the published file layout of
  [hx-stomp-nam-lite](https://github.com/nocaseguy/hx-stomp-nam-lite) (GPL-3; layout read, no
  code copied). The Helrig Box relay follows the box's public relay protocol description (MIT); see the
  [helrig-box](https://github.com/maveric1977/helrig-box) and
  [ToneRelay](https://github.com/mpeskett88/ToneRelay) projects.

## License

ToneStrand is free software: you can redistribute it and/or modify it under the terms of the
GNU General Public License as published by the Free Software Foundation, either version 3 of
the License, or (at your option) any later version. See [LICENSE](LICENSE).

The licence covers this project's own code and documentation. It does not cover the Line 6
material listed under "Third-party material and trademarks" (effect icons, photos,
descriptions, effects lists and Focus mode tones), which belongs to Line 6.
