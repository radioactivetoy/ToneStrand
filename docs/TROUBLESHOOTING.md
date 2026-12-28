# Troubleshooting

Find the message ToneStrand shows (or what you see), then follow the steps. New to ToneStrand? Start with
[GETTING-STARTED.md](GETTING-STARTED.md). Box problems that start on the Box itself (flashing, the setup network) are also in the
Box's [troubleshooting page](https://github.com/radioactivetoy/tonestrand-box/blob/main/docs/troubleshooting.md).

If none of this helps, save a **Problem report** (Activity menu, bottom right). It makes a folder in Downloads with the log, the
version, the unit and what has been checked on it. Nothing is sent anywhere; attach the folder to an
[issue](https://github.com/radioactivetoy/ToneStrand/issues). Do not attach `settings.json`: it holds your Box's pairing token.

## The pedal over USB

| You see | What it means and what to do |
|---|---|
| The pedal is not in the connection menu | Check the cable (a data cable), switch the pedal on, try another USB port. Close HX Edit or any other editor that uses the pedal. |
| "could not open the pedal (...); is another editor running?" | Another program holds the pedal. Close HX Edit, a second ToneStrand window, or a leftover `tonestrand.exe` (Task Manager), then connect again. On Linux this is usually the missing udev rule: see below. |
| "the pedal did not answer the opening handshake. Unplug its USB cable, wait 5 seconds, and plug it back in" | The pedal's editing channel is stuck, often because a program left without closing its session. Unplug the pedal's USB cable, **wait at least 5 seconds**, and plug it in again (or switch the pedal off and on), then connect. A cable that is out for only a second or two does not reset it. |
| "the pedal did not confirm the channel" while connecting | It is the rare failure of the opening steps seen in long tests with a Box. ToneStrand already tries once more on a new link; if the message still comes, connect again. Nothing was written. |
| "the pedal did not answer in time" | The pedal stopped replying mid-job. Nothing is written half way on purpose; connect again and check the preset before saving. |
| The menu names the wrong unit (Helix LT shown as "Helix Floor") | ToneStrand names the unit from the USB product name. Pick the right one in the Unit menu. |

**Linux:** without the udev rule ToneStrand cannot open the pedal. The `.deb` installs it (unplug and replug the pedal after
installing); with the tarball run `sudo ./install-udev.sh`. By hand: [Linux in the getting-started guide](GETTING-STARTED.md#linux-experimental). Linux has not been
tried with a pedal yet; please report what happens.

**Windows SmartScreen** warns about the first start because the program is not code-signed: **More info**, then **Run anyway**.

## Through a ToneStrand Box

| You see | What it means and what to do |
|---|---|
| The Box is not in the menu | The computer and the Box must be on the same Wi-Fi (or the computer on the Box's own network). Discovery can take several seconds. If it stays missing, add the Box by its address (shown on its setup page). If the Box moved to another network, join the same one. |
| "Needs pairing" or "Pair with this box first" | Press **Pair**, then within 30 seconds press the **BOOT** button on the board once, briefly. Holding BOOT for 5 seconds is a factory reset. |
| "the box did not accept this computer's pairing; pair again" | The Box forgot this computer (it was factory reset) or the token here is old. Choose **Pair again** and press BOOT. |
| "another computer is using the pedal through this box" | A second ToneStrand (a tablet, another PC) is connected. Disconnect it first; the Box serves one editor at a time. |
| "the box lost USB contact with the pedal" | Check the pedal's USB cable in the Box's USB-A port and the pedal's power, then reconnect. Gig check shows how often the pedal dropped off the port. |
| "the box at ... did not answer" | The Box is off, out of range or on another network. Power it, move closer to the router, or use direct mode. |
| "Box ... is now at ... Use this address?" | A paired Box showed up at a new address. Say yes only if you changed networks or the router gave it a new address: ToneStrand asks before it sends that address the saved pairing token. |
| It disconnects when you start editing | Weak Wi-Fi. Run **Gig check** (connection menu): a signal weaker than -75 dBm or repeated drops means moving the Box or the router closer, or using direct mode. |
| No Wi-Fi at all | Hold BOOT on the Box for 2 to 4 seconds (it has no light, count). Join the Box's own network and use `192.168.4.1`. |

### "did not answer the opening handshake" with a Box

This is the known stuck-pedal case. Since Box 1.4.2 the Box closes the editing session after every ToneStrand session, so quitting
ToneStrand, updating, and restarts the Box makes itself no longer cause it. It can still happen after a **RESET press or a crash
while ToneStrand is connected**. Then:

1. Unplug the pedal's USB cable from the Box, wait at least 5 seconds (a shorter pause does not reset it), and plug it in again, or
2. take all power off the Box (its USB port loses power too), wait about 10 seconds and power it on.

After updating a Box that runs 1.4.1 or older, power-cycle it once. Details and status: the Box's
[status page](https://github.com/radioactivetoy/tonestrand-box/blob/main/docs/status.md).

### Known issues with the Box (1.5.0)

- **A new connection to the Box now and then fails.** Try again; it usually works the second time.
- **The pedal can stop answering after the Box restarts** during or right after a connection (a RESET press, a crash, an update). Switch the Box off and on, or replug the pedal's USB cable. One test on one Box saw it after five quick restarts in a row; whether it is new in 1.5.0 is not known, and a fix is being tested. Quitting ToneStrand before a restart avoids it.
- A client that connects right after another has left now waits up to 4 seconds for the Box to close the previous session, so connecting again at once can take a moment.

### Gig check

The **Gig check** button (connection menu, when a Box is connected) reads what the Box knows about itself. Its lines mean:

- **Pedal:** the pedal answered the editing handshake. If it says unplug the cable, follow the steps above.
- **Wi-Fi signal and drops:** strong, fair or weak signal, and how often the Box lost its network since it started.
- **Restarts:** whether the Box restarted by itself since the last check. A restart after a crash, watchdog or power dip means check the power source and cable before playing.
- **Memory:** the lowest free memory since start. Low means restart the Box before the gig.

The reason a Box restarted needs Box 1.5.0 or newer; older firmware tells that it restarted, not why.

### Level meter, Box updates and Bluetooth

| You see | What to do |
|---|---|
| Level meter says the Box cannot do it | It needs Box 1.5.0 or newer (audio revision 3). Update the Box. |
| "Update the Box" says the Box can only be updated with the USB cable | A Box on 1.4.x has no over-Wi-Fi update and a different flash layout. Install 1.5.0 once by cable (the [web installer](https://radioactivetoy.github.io/tonestrand-box/) or `scripts/flash.sh`; Wi-Fi, token and pairings stay, the catalog is erased). After that updates go over Wi-Fi. |
| "Disconnect from the pedal first" | Device menu > Disconnect, then open the update window again. |
| The update says the Box went back to its old version | Either the new version really did not stay up, or the chip restarted by itself on its first start (a rare start-up fault; the window says which and offers **Send the update again**). After two start-up faults in a row it stops: switch the Box off and on, wait a minute, try later. Nothing is lost. |
| The Box does not answer after the update | Wait a minute, look for it in the Device menu; if it stays away, switch it off and on. If ToneStrand then says the pedal did not answer, switch the Box off and on once more. |
| The Box refuses an update | It checks the pairing, that the file is genuine and not older than what it runs, and that it fits. Pair again if needed, and disconnect from the pedal first. If a new version does not start, the Box goes back to the old one by itself. |
| A setlist app no longer sees the Box over Bluetooth | Bluetooth MIDI is off by default in newer firmware, also after an update. Switch it on in Settings > Pedal, ToneStrand Boxes, in your Box's line. |

### A slot that cannot be read ("not a preset document")

A write that broke off half way (for example the connection dropped) can leave a cut-short preset in a slot, which cannot be read as a preset. ToneStrand still lets you write over it: it keeps the bytes as a `.damaged` file in `Pedal backups` (there is no ordinary backup of that slot, and it says so) and then writes. Copy and move may land on such a slot; a swap with it is refused. If the `.damaged` file cannot be saved, nothing is written.

## Listening and the AI assistant

| You see | What to do |
|---|---|
| The assistant does not appear in your AI app | Settings > Assistant must be on, ToneStrand must be **open** (the AI app talks to the open window), and the AI app must be restarted after pressing its "Add to ..." button. |
| Something the assistant did and you want to see again | Settings > Assistant > Assistant log keeps what it asked and what you answered, between sessions; "Show log file" opens its folder. |
| The assistant says it cannot do something (rename or move a slot, put a knob on a MIDI CC, write a slot) | Each ability beyond reading has its own level in Settings > Assistant and starts **Off**: switch it to Ask each time (or Allowed). |
| A change card never goes away | Cards are declined after 2.5 minutes without an answer; ask again. |
| Listening says the pedal's audio is missing or has too few channels (USB, Windows) | Install Line 6's **HX Stomp driver**. Without it Windows offers one channel and the test signal is refused. See [ASSISTANT.md](ASSISTANT.md#ears-what-to-set-up-for-listening). |
| "the driver did not start" or "another program may be using it" | Close your DAW or other audio program that holds the pedal's driver, and make sure the pedal is connected and on. |
| "the pedal's audio did not answer in time, so listening was stopped" | Only listening stopped; ToneStrand and the pedal are fine. Try again. |
| Through a Box: "ask the player to update the Box" | Listening through a Box needs Box 1.4.0 or newer. |
| Through a Box: "a piece of the recording could not be fetched" | Wi-Fi was too slow or dropped. Move closer to the router and try again; run Gig check. |
| The test signal was refused | On macOS, fewer than 6 channels; on other units than the HX Stomp it only checks and tells you what to set by hand. Turn the pedal's VOLUME knob down before a test signal. |

## Library, backups and settings

- **Where are my backups?** In the `Pedal backups` folder inside your preset library folder (Settings > Libraries shows the folder). Automatic copies are trimmed (Settings > Pedal: the newest N per slot, or by days); on Windows removed copies go to the Recycle Bin. A backed-up preset is a `.hxpreset` with a small `.hxpreset.name` file beside it: keep the two together.
- **Your settings file and the pairing token.** ToneStrand keeps its settings in `%APPDATA%\ToneStrand\settings.json` (on macOS and Linux, in the system's config folder). When you pair a ToneStrand Box, the secret **pairing token** the box gives this computer is stored in that file as plain text. Anyone who has a copy can control that box from the same network, for example to send presets to the pedal. **Don't share `settings.json`**, in bug reports, screenshots, chat or a public repository. "Forget" next to a box under Settings removes its token from this computer only; it does not necessarily make the box reject that token. If a copy may have leaked, also reset the box's pairings as the box's own documentation describes, then pair again.
- **Reset ToneStrand's settings.** Close the program and rename `%APPDATA%\ToneStrand\settings.json` (macOS and Linux: the system config folder). Pairings are lost with it; pair the Box again.
- **Update now does nothing on Linux or Android.** It works on Windows only. Install the new `.deb`, tarball or `.apk` yourself.
- **TONE3000 will not sign in.** The sign-in opens your browser; finish it there and return to ToneStrand. Search needs sign-in; the trending list does not.
