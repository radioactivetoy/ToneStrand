# Getting started

From download to the first change you hear on the pedal. If something does not work, go to
[TROUBLESHOOTING.md](TROUBLESHOOTING.md). Everything here was checked against the code of
ToneStrand 1.2.1 and the ToneStrand Box 1.4.2. Things marked **(next release)** are on the main branch but not in a download yet.

## What you need

- A Helix-family pedal. The HX Stomp is the one this has been used on daily; the other units follow their documented layouts and have not been tried, so back up before you write to them.
- A way to connect it: its **USB cable** to your computer, or a **ToneStrand Box** (a small box the pedal plugs into, which puts it on Wi-Fi).
- HX Edit is **not** needed. If it is installed and newer than the built-in list, ToneStrand reads effect names and ranges from it.

## 1. Install

Download from the [Releases](https://github.com/radioactivetoy/ToneStrand/releases) page.

- **Windows:** `ToneStrand-Setup-<version>.exe` (installs for your user, no administrator rights) or the portable `.zip`. The program is not code-signed, so SmartScreen may warn the first time: choose **More info**, then **Run anyway**.
- **Linux (experimental):** the `.deb` or the tarball. Over the USB cable Linux needs a one-line udev rule; the `.deb` installs it, the tarball has `install-udev.sh`. See [Linux in the README](../README.md#linux).
- **Android:** the `.apk` (sideload; tried on one tablet, mainly for editing through a Box).
- **macOS:** build from source ([BUILDING.md](BUILDING.md)); nobody has run it yet.

ToneStrand looks for a newer version when it starts (Settings > About; you can turn it off). "Update now" works on Windows only.

## 2. Connect the pedal

Open the connection menu (the pedal button in the top bar).

### Over the USB cable

1. Plug the pedal into the computer and switch it on.
2. Close other editors that use the pedal (HX Edit). Only one program can talk to it.
3. Pick the pedal in the menu. ToneStrand reads the preset list; the first time a unit connects, a notice says what has been tried on it.

If the menu shows the wrong unit name (a Helix LT is listed as "Helix Floor"), pick the right one in the Unit menu.

### Through a ToneStrand Box

The Box is set up once, then it just shows up in the menu. The steps for the Box itself (flash, Wi-Fi, direct mode) are in its [setup guide](https://github.com/radioactivetoy/tonestrand-box/blob/main/docs/setup.md).

1. Plug the pedal into the Box's USB-A port and power the Box.
2. In ToneStrand, pick the Box in the connection menu. It is found by itself, which can take a few seconds.
3. The first time it says **Needs pairing**. Press **Pair**, then within 30 seconds press the **BOOT** button on the board once (a short press, don't hold it). You pair each computer or tablet once.
4. With no Wi-Fi (a stage, a rehearsal room), hold BOOT for 2 to 4 seconds: the Box makes its own network, `ToneStrand Box` plus six characters. Join it from the computer; the Box is at `192.168.4.1`. The connection menu says "Direct: the box's own network, no router".

Use the Box on a network you trust: it talks plain HTTP, and pairing proves who may connect but does not encrypt. Don't share your `settings.json` (it holds the pairing token; see [Your settings file](../README.md#your-settings-file)).

## 3. Edit

- Click a preset in the list on the left to load it. Every knob, switch, swap and move is heard at once.
- **Save on pedal** keeps the change in the slot. Until then it lives only in the pedal's edit buffer.
- Before ToneStrand writes to a slot or replaces an IR it makes a backup of what was there, in `Pedal backups` inside your preset library folder. Automatic copies are trimmed (Settings > Pedal: the newest 10 of each slot, or those of a number of days you choose); backups you start yourself from the **Backups** menu are never deleted.
- **(next release)** **Backups > Restore a backed-up preset...** (the window is titled "Restore from a backup") starts with an overview (how many presets and IRs are kept, their size, oldest and newest). **Tidy up...** lists what the rule in Settings > Pedal would remove, with the size, before anything is touched; only copies ToneStrand made by itself before a write are ever removed, each slot's newest always stays, and on Windows they go to the Recycle Bin. Writing a preset into a slot now says first what is replaced and where the old one is kept.
- Ctrl+Z / Ctrl+Y undo and redo, F1 lists every shortcut.

## 4. Optional extras

| What | Where | Needs |
|---|---|---|
| **Focus mode**, a pad that moves several knobs between five named tones | the Focus button in a block's header | nothing: [FOCUS_MODE.md](FOCUS_MODE.md) |
| **TONE3000 captures** | IRs > TONE3000 | a free TONE3000 account: [TONE3000.md](TONE3000.md) |
| **AI assistant** | Settings > Assistant | off until you switch it on, then add it to your AI app: [ASSISTANT.md](ASSISTANT.md) |
| **Assistant log** (**next release**) | Settings > Assistant > Assistant log | what the assistant asked and what you answered, kept between sessions; "Undo all" asks first if you changed the preset after the assistant did |
| **Listening** (the assistant hears loudness and a frequency curve as numbers) | Settings > Assistant > Let the assistant listen | USB: the pedal's driver on Windows. Box: Box firmware 1.4.0 or newer. See [EARS.md](EARS.md) |

## 5. Before a gig

With a Box connected, the connection menu has a **Gig check** button. It asks the Box whether it is ready to play through: does the pedal answer, how strong is the Wi-Fi, has it dropped, is its memory healthy, and did it restart by itself since the last check. Run it once at the venue, and again after anything odd. A Box with the newer health report (the release after 1.4.2) can also say why it restarted.

**(next release)** Beside it are **Level meter**, live bars for the pedal's output and your guitar as the Box hears them over USB (nothing is recorded; it needs a Box with audio revision 3, newer than 1.4.2), and **Update the Box**, which downloads the newest Box release, checks it and installs it over Wi-Fi. The update needs a Box that already has the update feature (planned for Box 1.5.0); a Box on 1.4.x is updated once by cable first. Disconnect from the pedal before updating.

**(next release)** Bluetooth MIDI on the Box is now **off by default**. To use a setlist app, switch it on in Settings > Pedal, in the line for your Box (the Box restarts). While it is on, anyone within Bluetooth range can pair with it.

Then check the basics: a backup of the whole pedal (**Backups** > Back up the whole pedal), the Box's power, and which connection you will use (Wi-Fi at the venue, or direct mode).

## When something is wrong

[TROUBLESHOOTING.md](TROUBLESHOOTING.md) lists the messages ToneStrand shows, what they mean, and what to do. The Activity menu (bottom right) has **Problem report**, which saves a folder in Downloads with the log, version and unit; nothing is sent anywhere.
