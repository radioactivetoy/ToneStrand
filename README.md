# ToneStrand

A desktop preset editor for Line 6 Helix-family pedals (HX Stomp, HX Stomp XL, HX Effects,
Helix Floor / LT / Rack), connected over **USB** or wirelessly through a [**ToneStrand Box**](https://github.com/radioactivetoy/tonestrand-box).
Besides editing every knob, you can steer an effect's character on a **Focus** pad, and, if you switch it on, ask an
**AI assistant** such as Claude to build and tweak presets with you (see below).

Written in Rust with [egui](https://github.com/emilk/egui) / eframe. One self-contained
program; no account, no cloud, and your presets are not sent to any online service. It does ask GitHub for a newer
version when it starts (you can turn that off).

> **HX Edit is optional.** If Line 6's [HX Edit](https://line6.com/software/) is installed on
> the same computer and newer than the built-in list, ToneStrand reads the effect names, knob
> names and ranges, and categories from HX Edit's own files. If not, it uses the list built
> into the program, made from HX Edit 3.82 (see "Third-party material and trademarks").

## Focus mode: change the character, not just the knobs

![The Focus pad over the US Deluxe Nrm amp's photo: five named tones in the corners and the middle, a puck, and the knobs beside it with dots on the ones that moved](docs/images/focus-mode.png)

*Focus on a US Deluxe Nrm amp (block panel maximized): the effect's photo behind the pad, its five named tones, the puck, and the knobs
Focus moves listed first, with a dot on each one that has changed since the first move.*

Every amp and effect that has Focus tones gets a **Focus** button in its block's header. Press it and the effect's photo
becomes a pad with five named tones (a centre and four corners; the names come from Line 6's Helix Stadium). Drag or tap on
the pad and several parameters move together, blended between the tones; the knobs beside it turn with the puck and the pedal
follows live. Nothing is written until you click or drag, a gesture is one undo step, and Revert goes back to how the effect
was before. On a preset with snapshots it changes only the current one: the knobs it moves are put on snapshots. It has been used on an HX Stomp (the other Helix-family pedals share the effects but have not been tried), and it is something HX Edit does not have.
Read [docs/FOCUS_MODE.md](docs/FOCUS_MODE.md) for how to use it and where the tones come from.

![Settings, Assistant: the switch, then each ability the assistant may have, every one with Off, Ask each time or Allowed, and the buttons that add ToneStrand to an AI app](docs/images/assistant-settings.png)

*Settings > Assistant. It is off until you switch it on. Each ability beyond reading has its own level (new ones start Off); below are drafts or live editing, the buttons that connect your AI app, and the optional extras.*

![The ToneStrand editor with the sample preset: the signal chain on top, the selected amp's knobs below, snapshots and the DSP meter above the chain; the preset list on the left is empty because no pedal is connected](docs/images/editor.png)

*The editor (here with the built-in sample preset and no pedal): the signal chain on top, the selected effect's knobs
below, snapshots and the DSP meter above the chain. With a pedal connected its preset list fills the left side and every
change is heard at once. Drag the list's edge in, or press the arrow at its top, to hide it; click the strip to bring it back.*

![The editor with the preset list closed to a slim strip at the left edge](docs/images/editor-list-closed.png)

The **IRs** page lists the pedal's User IRs: which of the 128 slots are in use, with download, rename, remove and
"Send IRs or NAM captures" (the slot is backed up first).

![The Command Center tab of the Controllers card: a grid of the pedal's triggers (six instant commands, five footswitches, two expression pedals) with the selected trigger's command and values below](docs/images/command-center.png)

*The Command Center of an HX Stomp preset: what each instant command, footswitch and expression pedal does,
with the command's own fields, a Momentary switch where the command has one, and values kept per snapshot.*

![An expression pedal's range: a slider between the from and to boxes, and a Flip switch for a reversed sweep](docs/images/expression-range.png)

*An expression pedal's (or MIDI CC's) range has a slider between its "from" and "to" boxes; Flip keeps a reversed sweep.*

![The input block's panel: a jack picture, the source, the guitar input impedance and pad, and the noise gate](docs/images/input-panel.png)

*The input and output blocks have the same layout as an effect: a picture on the left, the settings on the right.
The guitar input impedance and pad are settings of the preset and sit here.*

![The library page: preset cards with their effects and folders, a search box on top, folders on the left](docs/images/library.png)

*The library: presets kept on this computer, in folders you make, searchable by name, effect, snapshot name or
tag (right-click a preset to tag it). While you type, a short list suggests names; the arrow keys and Enter pick one.*

![The library search box with a list of suggested names under it](docs/images/library-search.png)

![The TONE3000 page: search, sort and filter chips on top, and NAM captures as picture cards with their gear, NAM and Lite pills, creator and age](docs/images/tone3000-grid.png)

*TONE3000 captures (IRs > TONE3000): search NAM captures as picture cards or a list, sort and filter them, and see which of
the ones you downloaded have a newer version. The picture shows made-up demo data.*

![A capture's detail panel on the TONE3000 page: its pictures, creator, license, counts and models, with a Download button](docs/images/tone3000-detail.png)

*Click a card for its details and models. A download goes to your IR and NAM library with its creator, license and TONE3000
page beside it, and is checked for the NAM A2 Lite block.*

![Settings, Libraries: the preset library, the IR and NAM library and the TONE3000 card showing that you are signed in](docs/images/settings-tone3000.png)

*Settings > Libraries holds the library folders and the TONE3000 sign-in (the card in this picture).*

The effect pictures and names come from Line 6; see "Third-party material" below.

## What it does

- **Focus mode**: a pad over the effect's photo that moves several parameters at once between five named tones, with the knobs following ([docs/FOCUS_MODE.md](docs/FOCUS_MODE.md)).
- **Follows the unit**: footswitches, knobs, effect changes, moves, snapshots, tempo and preset changes made on
  the pedal show on the screen ([docs/FOLLOWING.md](docs/FOLLOWING.md)).
- **Live editing** of the preset loaded on the pedal: every knob, switch, effect swap, move,
  split/merge and snapshot change is heard at once; "Save on pedal" keeps it. A new name is the exception: Enter renames the preset on the pedal at once.
- **Try effects and amps one after another**: pin the effects list beside the editor, click or step
  with Up and Down, and "Back to ..." returns what was there, with its knobs and assignments.
- **Offline editing** of `.hlx` files (the JSON format Helix editors export) and of the pedal's
  own documents (`.hxpreset`), with undo/redo, and sending them to any slot (the slot is backed
  up first). A pedal preset can be made into a `.hlx` ("Make .hlx"), also fitted to another unit (a Stomp preset for a Helix gets its second path to fill).
- **Signal chain** drawn as a diagram: drag to move, click the line between effects to split
  there or add an effect / FX loop / send / return, right-click menus, keyboard shortcuts
  (Space on/off, Enter change, Delete remove, arrows to select); Ctrl+O / N / W, Ctrl+Tab for
  presets, F2 to rename, Ctrl+S to save, Ctrl+Z / Y for undo and redo; F1 lists them all.
- **Pedal presets**: drag one preset onto another slot to copy, swap or move it (the slot it
  replaces is backed up first and the write is read back).
- **Snapshots**: recall, rename, copy (on the live preset too, with the pedal's own copy and paste), duplicate, delete; per-snapshot knob values.
- **Controllers**: footswitches, expression pedals, snapshots and MIDI CC, on files and live on the pedal. An expression pedal's or MIDI CC's range has a slider between its "from" and "to" boxes, with a **Flip** switch for a reversed sweep.
- **Command Center**: all of it in `.hlx` files; on the pedal (HX Stomp), a trigger grid with an editor for every
  command type, a Momentary switch where the command has one, values per snapshot, in a file or live on the loaded
  preset (the pedal's own requests, checked by reading back). A `.hlx` sent to the pedal carries its Command Center.
  The other units' layouts come from the documentation and are marked as not checked.
- **Compare two presets** (files, open tabs or a slot's preset) or **two snapshots of one preset**, and **restore** a backed-up preset or a
  whole-pedal backup, after a list of what it holds.
- **Backups**: the **Backups** menu of the pedal's preset list has "Back up this setlist..." and "Back up the whole
  pedal..." (every setlist and all User IRs). Writing to a preset slot ("Save on pedal" included) or replacing or
  removing an IR backs up what was there first. Of those automatic copies, ToneStrand keeps the newest 10 of each slot
  or those of the last 30 days (Settings, Pedal); older ones go to the Recycle Bin on Windows and are deleted for good
  on Android and macOS. Backups you start yourself are never deleted.
  A backed-up preset is a `.hxpreset` file with a small `X.hxpreset.name` beside it that holds the exact preset name:
  keep the two together when you copy them.
- **Updates** (Windows): when a newer version is out, "Update now" downloads and installs it. To stop the check at start,
  untick "Look for a newer version when ToneStrand starts" in Settings, About ("Check now" is there too).
- **The preset list** on the left of the editor can be dragged shut (or hidden with the arrow at its top) and brought back with a click on the slim strip; it remembers its width.
- **Preset library** on disk (real folders) with tags and search (names, effects, snapshot names, tags; the search box suggests names while you type), import of HX Edit backups (`.hxb`) and setlists
  (`.hls`), conversion between units with a report of what doesn't fit.
- **IR slots in use**: "Where used..." on the IRs page lists which presets and blocks point at each User IR slot, and can point a moved slot at again (backed up, written and read back).
- **Mic placement pad** on cabs that model a microphone: drag across for Position and down for Distance, over the cab's photo.
- **User IRs**: list, upload (any `.wav`, resampled to the pedal's format), download, rename,
  remove; IRs and NAM captures are told apart.
- **NAM A2 Lite** (optional community firmware for HX Stomp / XL / HX Effects): the block's
  knobs and capture picker, and a converter from `.nam` captures to the `.wav` the block loads.
- **TONE3000 captures** (IRs > TONE3000; sign in with your TONE3000 account): search NAM captures as big picture cards or a list,
  sort by trending, popular, newest, oldest or most liked, filter by gear, make, tag, creator, verified creators and calibrated, see
  pictures and details, like captures, and download one to your library on request. Each download keeps its creator, license and
  TONE3000 page beside it, is checked for the A2 Lite block, and can be checked later for a newer version. Powered by TONE3000
  ([docs/TONE3000.md](docs/TONE3000.md)).
- **AI assistant** (optional, off until you switch it on): an AI app such as Claude looks up effects, builds presets and variations
  of a sound, and edits the open preset, as a draft copy or live on the pedal. It knows your rig (guitars, pickups, tuning) and the
  unit's limits. Every change is checked as a whole first, asks where it matters (a big level, gain, mix or feedback raise always
  asks), can be undone, and it saves to a slot only if you turned that ability on, with a backup first ([docs/ASSISTANT.md](docs/ASSISTANT.md), [docs/LLM_BRIDGE.md](docs/LLM_BRIDGE.md)).
- **Ears** (optional, part of the assistant, off until you switch it on): the assistant can record you playing or play a quiet test
  signal through the pedal, over USB or through a ToneStrand Box (firmware 1.4.0 or newer), and gets loudness, a frequency curve,
  dynamics, noise and distortion as numbers, never the audio. It is used to level snapshots and presets, compare two takes, check a
  preset for muddy or harsh sound, and match a tone to a recording. Every recording waits for your click, and a panel shows what is
  happening. What you can ask for, with examples ("level my snapshots", "check this preset for harshness or noise", "make it sound like this recording"), what you do for each, and what asks first: [Listening in docs/ASSISTANT.md](docs/ASSISTANT.md#listening-what-the-assistant-can-do-with-it). It has been tried on an HX Stomp on Windows, over USB and through a Box ([docs/EARS.md](docs/EARS.md)).
- **HXtra** (optional community firmware for HX Stomp): its snapshots 4-6 shown read only ([docs/HXTRA.md](docs/HXTRA.md)).
- Effect photos and descriptions, real-gear names (optional), effect-type icons, DSP estimate
  per path, a dark or light look (or follow the computer), and a choice of accent colour in Settings.
- **Problem report** (Activity menu): a folder in Downloads with the log, version, unit and what has been checked on it,
  and optionally the open preset; nothing is sent anywhere. The first time a unit connects, a notice says what has
  been tried on it (only the HX Stomp so far).
- A hidden **self-test** page (Ctrl+Shift+T) that exercises every pedal operation on one slot
  and one IR slot, with backups and automatic restore.

## Requirements

- **HX Edit** is optional. ToneStrand has a built-in effects list (from HX Edit 3.82). If HX Edit is
  installed and newer, ToneStrand reads effect names, knob names and ranges from its resource files
  at start-up (`Helix.sym`, `*.models`, `HelixControls.json`, ...) instead. If HX Edit is in an
  unusual place, set its folder in Settings.
- A Helix-family pedal on USB, or a paired ToneStrand Box with the pedal plugged into it.
- To build: Rust (stable). See [docs/BUILDING.md](docs/BUILDING.md).

## Download

Get the latest build (a beta is marked as a pre-release) from the [Releases](https://github.com/radioactivetoy/ToneStrand/releases)
page. For Windows, in either form:

- **`ToneStrand-Setup-<version>.exe`**: the installer. It installs for your user by default (no
  administrator rights needed), adds a Start menu entry and an uninstaller. Beside it is
  `ToneStrand-Setup-<version>.exe.sha256`, its SHA-256 checksum (the app's "Update now" checks it for you).
- **`ToneStrand-<version>-windows.zip`**: portable. Unzip anywhere and run `tonestrand.exe`.
- **`ToneStrand-<version>-android-arm64.apk`**: the Android app, a work in progress for arm64 **tablets** (phones are not supported yet: some pages are cut off, and the app says so). The
  author has tried it on one tablet only; its main use is editing through the ToneStrand Box. It is not on the Play
  Store: sideload it (allow installing unknown apps for your browser or file manager, then open the file). Google Play
  Protect may warn because the app comes from outside the Play Store. If you have a debug test build installed,
  uninstall it first.
- **`ToneStrand-<version>-linux-x86_64.tar.gz`** and **`tonestrand_<version>_amd64.deb`**: Linux (64-bit, experimental).
  See [Linux](#linux) below.

HX Edit is not needed (see above). The program isn't
code-signed, so Windows SmartScreen may warn the first time: choose **More info**, then
**Run anyway**. Windows, and the Android app on one tablet, are what has been tried. On a Mac you can build from source (CI builds it; nobody has run it). The Linux build is new and has not yet been tried with a pedal.

## Linux

The Linux build is **experimental**: it builds and passes its tests on Linux, but it has not been tried with a pedal yet.
Please report what happens. It is 64-bit (x86_64) and needs a desktop with X11 or Wayland and OpenGL, and glibc 2.35 or newer
(Ubuntu 22.04, Debian 12, Fedora 36 or later). It has no other requirements.

- **.deb (Debian, Ubuntu, Mint, Pop!_OS):** `sudo apt install ./tonestrand_<version>_amd64.deb`. This installs the program, a menu
  entry and the udev rule below, so there is nothing more to do. Plug the pedal in (or unplug it and plug it in again) after installing.
- **Tarball (any distribution):** unpack it, run `./tonestrand`, and install the udev rule once with `sudo ./install-udev.sh`
  (`sudo ./install-udev.sh remove` takes it out again).

**Why a udev rule?** Linux does not let an ordinary user open a USB device. Without the rule ToneStrand says it "could not open
the pedal". The rule is one line, and it gives access to whoever is logged in at the computer, for Line 6 devices only
(vendor id `0e41`):

```
SUBSYSTEM=="usb", ATTR{idVendor}=="0e41", TAG+="uaccess"
```

To add it by hand, save that line as `/etc/udev/rules.d/70-tonestrand.rules`, then run
`sudo udevadm control --reload-rules && sudo udevadm trigger` and replug the pedal.

The rule is **only for the USB cable**. A ToneStrand Box over Wi-Fi (a network connection) needs no rule and no special rights.
"Update now" in the program works on Windows only. On Linux the program still tells you when a newer version is out, with a button that opens the .deb (or the tarball, if you did not install from the .deb) in your browser; install it yourself.

## Quick start (build from source)

```sh
cargo run --release
```

The release binary is `target/release/tonestrand(.exe)`.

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

A small box (a Waveshare ESP32-P4-NANO) that you plug the pedal into by USB. It puts the pedal on your Wi-Fi, so ToneStrand edits it
with no cable to the computer. Where there is no Wi-Fi, hold BOOT on the box for a few seconds and it makes its own network
(**direct mode**) that the computer joins instead. For editing, the box only passes the pedal's USB traffic along; it never reads or
changes your presets. It can also be a Bluetooth MIDI device for setlist apps: that is off until you switch it on (Settings, ToneStrand Boxes; needs Box 1.5.0 or newer).

- Firmware, browser flasher (desktop Chrome or Edge), build and setup guides: **[radioactivetoy/tonestrand-box](https://github.com/radioactivetoy/tonestrand-box)**
  (flash it from https://radioactivetoy.github.io/tonestrand-box/).
- In the app: pick the box in the **Connect** menu; it is found automatically. The first time, press **Pair** and then press **BOOT** on the box once.
- It is a fork: it starts from the [Helrig Box](https://github.com/maveric1977/helrig-box) by maveric1977, whose firmware is
  [ToneRelay](https://github.com/maveric1977/ToneRelay) by Mark Peskett and maveric1977. The box repository says what is theirs and what we changed
  (`PROVENANCE.md`). ToneStrand also still works with a Helrig Box.
- A box that appears at a **new address** is not followed by itself once it is paired: the app asks ("Box ... is now at ... Use this address?")
  before it sends that address the saved pairing token. The box talks plain HTTP, so use it on **trusted networks only** (home, studio).
  Anywhere else, use the direct connection: the box's own network (hold BOOT for 2 to 4 seconds), address 192.168.4.1.
- **Known issues:** now and then a new connection to the box fails (trying again usually helps), and after a restart of the box during or right after a connection (a RESET press, a crash, an update) the pedal can stop answering ToneStrand ("did not answer the opening handshake") until the box's power is switched off and on, or the pedal's USB cable is replugged. See [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md#known-issues-with-the-box-150).
- Tested so far on one board with an HX Stomp (Wi-Fi, direct mode and listening). See the box repository's `docs/status.md` for what is and is not verified.

## Documentation

| File | For |
|---|---|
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

**Version 1.4.** Built and checked on an HX Stomp; the other units are supported from their documented layouts
and have not been tried on real hardware, so back up before writing to them.

Used daily on an HX Stomp, over USB and through a ToneStrand Box (live editing, IR upload and
preset writes have been exercised with the self-test). The AI assistant and its ears were tried on an HX Stomp on Windows only. Things not yet tried on real hardware
are listed in [AGENTS.md](AGENTS.md#known-gaps-and-unverified-areas).

**Helix LT (a user report, not tried by the author):** a user reported a Helix LT working over USB: connecting, presets,
paths, swapping effects, switching blocks on and off and editing parameters. The unit menu showed "Helix Floor" for it
(ToneStrand names the unit from the USB product name); pick Helix LT in the Unit menu.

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
