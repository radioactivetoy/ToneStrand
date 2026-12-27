# Changelog

## Unreleased

### Added

- **Test builds an assistant can click through (not in releases):** a build made with `--features inspect` lets a program such as `egui_mcp` read the window and click, type, scroll and drag in it, on this computer's loopback address only. By default it runs without any pedal or Box connection and without saving settings. See [docs/INSPECTION.md](docs/INSPECTION.md).

### Changed

- **Interface library upgrade:** the window library (eframe and egui) moves from 0.31 to 0.38. The look and the behaviour are meant to stay as they are; the file dialog library (`rfd`) moves to 0.18 with it.
- **Linux: no screen reader link for now.** The Linux build no longer includes the accessibility link to screen readers, because the library behind it (`zbus` 5) has a security notice (RUSTSEC-2026-0724) and no published version of it uses the fixed `zbus` 6.9 or newer. Windows and macOS keep their screen reader support. It is switched back on for Linux when that library uses `zbus` 6.9 or newer (see `Cargo.toml`). This also removes the `zbus` entries from the 1.3.0 known issue below.
- **Windows (GNU toolchain) builds need no `dlltool` or assembler:** a patched copy of `windows-link` is used there (`vendor/windows-link`); other targets are unchanged.

## 1.3.0 - 2026-12-27

The assistant gets an access level per ability and more it can do. The Box can be updated over Wi-Fi, and the editor and library are tidier. Presets with snapshot values the pedal cannot recall right are found and can be put in order.

### Not confirmed on a pedal

These are covered by tests (against a fake pedal) but were not seen on a real pedal:

- The assistant's `.hlx` conversions with real HX Edit files, a snapshot's own settings on the loaded preset, and trying a draft on the pedal.
- The Box features (the Wi-Fi update window, level meter, faster listening, Bluetooth MIDI switch) need ToneStrand Box firmware 1.5.0 or newer; the Wi-Fi update window works only with it.

### Known issue

- Linux only: the file dialog and the accessibility support use `zbus` 4.4.0 and 5.19.0, which a security notice from 2026-12-26 (RUSTSEC-2026-0724) covers; the fix is in `zbus` 6.9 and newer and comes with a later library upgrade. The Windows and Android builds do not contain it, and 1.2.1 has the same versions.

### Changed

- **Assistant: one access level per ability.** Settings > Assistant lists each thing the assistant can do beyond reading, each with Off, Ask each time or Allowed. New abilities start Off. Raising a level past the loudness cap still always asks.
- **Assistant: write presets to slots.** `save_to_slot` writes the loaded preset, a draft, or a saved library or backup preset to a slot. The slot is backed up first, the document is checked against the unit's layout, the write is read back, and the answer says what the pedal's list shows afterwards.
- **Assistant: `.hlx` files.** It can list the `.hlx` files in the library, open one as a draft for the unit in use, and save a draft as a new `.hlx` file in the library's "Assistant presets" folder (it never overwrites).
- **Assistant: expression pedals.** `assign_exp` and `unassign_exp` put a knob on an expression pedal with a low and a high end, on the loaded preset or in a draft.
- **Assistant: one snapshot's own settings on the pedal.** On the loaded preset it can change a block's on/off and a knob's value for the snapshot that is switched on.
- **Assistant: try a draft on the pedal.** `audition_preset` loads a draft into the pedal's edit buffer without writing to a slot.
- **Assistant: move uses the editor's swap.** Moving an effect onto an occupied place now swaps the same way the editor window does.
- **Assistant: restart notice.** If the AI app was started before an update, it is told to be closed and started again, because its tool list comes from the older program.
- **Assistant: writing a saved preset to a slot by name.** A name that is also the name of the preset loaded on the pedal no longer picks the loaded preset (with its unsaved edits) instead of the saved copy; the loaded preset is written only when `from` is left out. Several saved presets can share a name (in different folders, or a library file and a backup): `list_saved_presets` now gives each a unique `from`, and a name that fits several different presets is no longer refused with nothing to go on: the call returns each choice (where it is, when it was saved, snapshots, effects) for the assistant to show the player, and `from` with that value picks exactly one. Copies that are the same preset need no choice. Two tabs with one title are told apart as `Title (tab N)`.
- **A preset whose snapshot values the pedal cannot recall right is found, shown and put in order.** Some stored presets (found in copies of two presets) have a controller table whose records are numbered 0, 1, 2, 5, 6 while the snapshots keep entries for 0 to 6, with a count of 0 or a wrong number of records. The pedal then recalls some knobs on snapshots with the values of the first snapshot after a switch, and a count made true alone makes it refuse every switch. Gaps in the numbers, another order and the pedal's own empty marks are normal and are left alone. "Save on pedal" puts such a table in order on the pedal first (keeping every stored value, the active snapshot and the knobs as they are) and says so; if that can't be done nothing is saved. When such a preset is loaded by hand the log says so and a "Repair table" button next to "Save on pedal" does it at once without saving. Whatever ToneStrand sends to the pedal or saves to a file is laid out again when it is like that; any other preset is written exactly as it was.
- **A preset the assistant builds starts on snapshot 1.** It used to keep the snapshot the open preset was on, so a new preset written to a slot could load on snapshot 3.
- **A quiet moment on the Box link is no longer a lost connection on Windows.** A read that found nothing in time can come back from Windows as "Overlapped I/O operation is in progress" (997) or its own timeout codes; ToneStrand now treats them like any other timeout and keeps the link.
- Presets with a list of 128 entries after the snapshot section (key 12, present in some copies read from the pedal) are written with the end in the offset table where the pedal puts it, at the start of that list, so an unchanged copy is written byte for byte. Presets without it are unchanged.
- **Assistant read-out and tools.** The assistant can add a cab as a block of its own (effect search listed cabs, adding one said there was no such effect). Reading a preset now lists, for a block that is on in some snapshots and off in others, its state in each snapshot (`on_in_snapshots`), and a knob on an expression pedal says which pedal and its heel and toe values (`expression_pedal`). A draft made in live mode now says that get_loaded_preset and edit_preset still act on the pedal's loaded preset, not on the draft.
- **The app keeps answering the pedal while it waits after a write.** After writing, clearing or renaming a preset slot, writing or deleting an IR, and while a preset change is being awaited, ToneStrand used to sleep for the pause (three quarters of a second after a write); it now spends the same time reading and acknowledging what the pedal sends. The waiting time is the same.
- **The command-line tools use the Box's current pairing.** With a Box reached by address, they took an older pairing saved under that address before the one saved under the Box's id, and the Box refused it. The id's pairing now comes first. The app itself was not affected.
- **Small fixes from the review.** The assistant's channel keeps a request that arrives in pieces with a pause in between, allows at most 16 connections at once, drops a half-sent line after 30 s, and the bridge checks that whatever listens on the saved port knows the key before it sends the key (a key file left behind by a crash can no longer hand the key to another program; after an update, close and reopen ToneStrand so both ends match). Renaming a library folder to the name of an existing one is refused on every system, and a folder shown inside a renamed folder stays shown. Changing the unit now has an "Undo" on the card that lists the converted presets, which puts the unit and the presets back. A problem report writes the home folder in file paths as `~` and the card says that Box addresses stay in it.
- **Level meter.** A paired ToneStrand Box now has a "Level meter" button next to "Gig check". It opens a window with live bars: the pedal's output (left and right) and the guitar before the pedal, as the Box hears them over USB, with an average over the last 0.4 s, a two-second peak hold and a "too loud" warning near full scale. The Box measures in 100 ms blocks; nothing is recorded and the editing connection is not used. It needs Box firmware with audio revision 3 (a Box without it says so). The meter stops when its window closes, and when the assistant starts to listen. Over USB (no Box) there is no meter yet. Not tried on a pedal yet.
- **Faster listening through the Box.** With Box firmware with audio revision 3, a recording keeps only the channels ToneStrand measures (the processed pair, and for a riff one dry channel) and skips the Box's own level measurement, which ToneStrand never read. A listening answer now says how long the Box took (`ready_after_s`, and the Box's own setup, stop and levels times in `box_ms`), so the next step can be aimed at what is really slow. With older firmware nothing changes.
- **Update the Box over Wi-Fi.** A paired ToneStrand Box now has an "Update the Box" button next to "Gig check" in the connection menu. It looks up the newest Box release on GitHub, says whether the Box needs it, downloads the file, checks it against the release's checksum, sends it to the Box over Wi-Fi and watches the Box restart. The Box itself decides whether to take the file: it checks the pairing, that the file is genuine (a signature only the maintainer can make), that it is not older, and that it fits, and it goes back to its old version by itself if the new one does not start. It needs a Box with the new firmware (1.5.0 and newer); a Box on 1.4.x is updated once by cable first, which also changes how its flash is laid out. Disconnect from the pedal before updating. Tried on one Box with a good version, with broken versions (the Box went back to its old version by itself) and with refused files. A complete update sent from ToneStrand's own window, and the "Send the update again" case, were not tried on a Box.
- **Box update: a start-up fault is told apart from a failed update.** After an update the Box can go back to its old version because the chip restarted by itself at its first start (an ESP-IDF fault). When the Box reports that, the window says it is a rare start-up fault rather than a problem with the update and offers "Send the update again"; after two start-up faults in a row it stops and says so. A version that really failed is shown as before. Needs a Box firmware that reports the fault; an older Box is treated as an ordinary "went back". Not tried against a Box.
- The hint on the "Update the Box" button now says about two minutes instead of about a minute, which is what an update takes.
- **Draggable divider in the editor.** Drag the bar between the chain and the knobs to give either more room, so the lower knobs are not cut off; ToneStrand remembers where you left it, and a double click goes back to fitting the chain.
- **Tablet.** The chain's OUT block is no longer cut off on a 1280-wide window (blocks can now be a little narrower), and when a chain is still wider than the window its scroll bar is shown. On a phone (a window under 600 wide) the app now says it is made for tablets and computers; phones are not supported yet.
- **Settings** keeps its column in the middle of a wide window, and a block's "based on ..." line gets more room (a "?" carries it when there is little).
- **One look.** Page titles are the same size on every page, the Library's tip is behind a "?", and picked items in lists (Settings categories, library folders and tags) look like the picked page tab.
- **The assistant's loudness limit now uses what the pedal measured.** After a "played" listening (your own playing), a live edit that raises a level is checked against that measurement while it is fresh (10 minutes), for the same preset and snapshot, and counting what the assistant has raised since: it asks when the sound already measures more than 3 dB over your loudest reference (rhythm level plus solo boost, Settings > Assistant) or peaks above -1 dBFS, or when a raise in dB would take it there. With no recent measurement, raising levels by more than 6 dB in one change (knobs that read in dB) asks. This only adds questions: the 80% cap and the 30% step still apply, and saving to a slot always asks. Drafts are not affected (they make no sound). The level knobs are still found by name, so a level knob with an unusual name is still not covered. Not tried on a pedal.
- **Assistant log and a warning before "Undo all".** Settings > Assistant now has an "Assistant log": a scrolling list (not just the last 12 lines) that keeps earlier sessions, also shows your own clicks (approved, declined, undid, heard before/after), and has "Show log file" and "Clear the log". "Undo all" now checks whether you changed the preset after the assistant did; if so it asks first, because undoing puts the preset back to how it was before the assistant and your own changes go with it (Ctrl+Z brings them back in a draft tab, not on the pedal's loaded preset). The check compares effects and settings rounded to 4 places, so the pedal's own rounding does not trigger it. Not tried on a pedal.
- **Backup overview and tidy-up.** "Restore from a backup" starts with how much is kept: presets and IRs, total size, oldest and newest. "Tidy up..." lists what a rule (the newest N of each slot, or the last N days) would remove, with the size, before anything is touched; nothing goes until you press Remove. It only ever removes the copies ToneStrand made by itself before a write (each slot's newest always stays), and on Windows they go to the Recycle Bin. The folder is read on another thread, so a big or OneDrive backup folder no longer freezes the window. Backup times are shown in your computer's own time (file names keep UTC), and with no pedal connected the rows no longer offer an empty "Slot" menu: a note says to connect the pedal to write one back.
- **Preview before writing a preset.** The confirmation for writing a preset into a slot (from the library or from a backup) now says what is replaced, where the old preset is kept first, and how long older copies stay under your setting.
- **Update notice on Linux.** The "newer version" banner already appeared on Linux, but only linked to the releases page. It now offers the matching file: the .deb for a copy installed from one, otherwise the tarball. "Update now" is still Windows only.

- **Big libraries stay smooth.** Opening the Library or rescanning it no longer reads every preset file again: a file that has not changed (same size and date) keeps what was read from it. Importing a backup or a pile of presets now happens in the background (the page says "Importing..."), so the window no longer freezes on a 200 MB backup or a OneDrive folder. TONE3000 pictures that claim an absurd size are refused instead of using hundreds of MB of memory.
- **Gig check.** In the connection menu (the pedal button in the top bar), a paired ToneStrand Box now has a "Gig check" button. It asks the Box whether it is ready to play through: the pedal answers, the Wi-Fi signal and drops, the Box's memory, and whether it restarted by itself since the last check (with a Box that has the new health report, also why). It works with every Box that can record (1.4.0 and newer), but only a newer one tells why it restarted. The pedal test is the same short handshake the Box does after every session and leaves no session open. Not tried on a Box yet.

## 1.2.1 - 2026-12-26

Fixes and a tidier library, from the overnight reviews of the app, the documentation and the look and feel. Nothing here needs a new Box firmware.

### Not confirmed on a pedal

Two of the fixes below are covered by tests (against a fake pedal) but were not seen on a real pedal:

- The message when a move finds no empty place on the path.
- The tab staying marked as changed after a failed "Save on pedal".

The rest of the queue-after-failure change (queued edits dropped after a failed one, swaps refused for places that are not effects) was tried on the pedal.

### Changed

- Visual fixes from the look-and-feel review: check boxes are visible in the light look, whole block names show in the chain, the pedal chip fits at 960 px wide, and ON / OFF read clearly in the light look.
- Library cards are all one height (the folder line is always reserved, effect names stay on one line) and grow to fill the row. Each card shows when its file was last changed.
- On the Library page the Grid and List switch looks like the Sort switch, and the toolbar wraps in a narrow window instead of running out of space.

### Fixed

- The library page notices presets and folders added, deleted or renamed by hand in the library folder (checked every two seconds while the page is open) and reads the folder again; before, it needed a restart or another action in the app.
- Pedal backups no longer appear in "All presets" or as folders of the library. A "Pedal backups..." button on the library page opens the list of backups, where one can be written back. No backup file is moved or deleted.
- "Show library folder" is now the same size as "+ New folder".
- When an edit to the loaded preset on the pedal fails (for example the first of the three moves that swap two effects), the edits that were queued behind it are no longer sent. Before, the next moves still ran, and a move onto a place that was meant to be empty can replace the effect there. The window says how many were not sent and shows what the pedal has.
- Swapping two places refuses a place with itself and any place that is not an effect or an empty one (a split, a merge, an input, an output).
- "Save on pedal" marks the live tab as changed again if the pedal did not take the save.
- An assistant edit of the pedal's loaded preset is now refused unless the preset loaded on the pedal is the one the assistant last read with `get_loaded_preset`, also when the pedal changes preset while the approval card is open. Edits go by slot position, so after a preset change on the pedal an edit meant for one preset (for example a swap of slots 4 and 5) was applied to the other. The assistant is told to read the preset again.
- Opening or comparing a `.hlx` or `.hxpreset` larger than 16 MB now says it is too large instead of freezing the window while the whole file is read.
- "Hear before", "Hear after" and "Undo all" for the assistant's live changes now work only while the preset it changed is still the one loaded on the pedal. Before, after the pedal moved to another preset they ran the stored changes (by slot position) on that other preset's effects.
- On Linux and macOS the settings file (which holds Box pairing tokens) is now readable by its owner only.
- When the assistant is switched off (or asked to go back), the snapshot it had changed is put back only if the pedal is still on the same preset; before, after a preset change on the pedal the old snapshot number was applied to the new preset.
- TONE3000 addresses (pictures, model downloads and their redirects) with a backslash, a space or a control character are refused. The HTTP library reads a backslash as a slash, so `https://other.example\@tone3000.com/` went to other.example while ToneStrand's check read it as tone3000.com (and would have sent the sign-in token there for the API host).
- A `.nam` capture or a backup file larger than 8 MB / 16 MB is now refused with a clear message (library scan, IR upload, NAM conversion, restoring a backup) instead of being read whole into memory.
- The Box audio sample decoding uses `as_chunks`, so the code is clean under newer Rust (clippy 1.100).

## 1.2.0 - 2026-12-26

Listening through the ToneStrand Box, and more for the assistant to hear. Nothing changes for people who leave the assistant off (it is off by default). Listening through the Box needs **ToneStrand Box 1.4.0 or newer** (the Box reports no version, so ToneStrand reads `audio.revision` 2 or more from `GET /api/relay`). With an older Box, including the test builds, ToneStrand tells the assistant "Update the ToneStrand Box to 1.4.0 or newer to listen through it" (or to use USB), and listening by USB works as before.

### Added

- The assistant can ask for a quieter test sweep (`level_dbfs` on `listen_to_pedal`, default -34 dBFS). ToneStrand never goes above its -24 dBFS cap, and the approval card still asks first. A sweep through the Box is no longer fetched while it records, so nothing can hold up the Box's 6-second safety check.
- Through a ToneStrand Box whose firmware allows it, the recording is fetched while it is still being recorded, so the wait after you stop playing is shorter. If that fails, the rest is fetched after the recording as before.
- The test sweep's approval card now suggests unplugging the amp and headphones from the pedal, or turning its VOLUME knob fully down (on the HX Stomp that does not change what is recorded), before the sweep plays; anything on the Send output should be unplugged.
- More measurements for the assistant from the same recording of your playing: dynamics (how squashed the playing is, against your dry guitar too), noise in a pause of the take (hiss or hum), how much sound the preset added where your dry guitar had none (distortion), and what changed since the previous take, with whether the preset and snapshot were the same. Still numbers only.
- The assistant can listen through a ToneStrand Box whose firmware can record: the Box records a short riff of the pedal (the pedal stays connected to it) and ToneStrand fetches it in small pieces over Wi-Fi and measures it like over USB. The test signal works through the Box too (same approval, level limits and Input block switch); if the connection drops during a test, ToneStrand puts the Input block back as soon as the pedal can be reached again, and tells you if it could not.
- A listening panel in the ToneStrand window for every listening (USB or Box): a short countdown before a recording of you, "Recording: play now" with the seconds left (from what the Box or the audio driver really reports), "You can stop playing" at the end, the fetch over Wi-Fi with progress, "Measuring", and the result or the error in plain words. A Cancel button stops it at any point and frees the clip on the Box. A listening that gets stuck now ends with an error after 150 seconds.

### Fixed

- The assistant no longer gets the Box's dropout count (over a hundred per clip is normal with live fetching) and so stops warning about it; it gets the lost milliseconds and whether they matter.
- A recording from the Box that looks damaged (loud white noise) is fetched again in full after the recording before it is thrown away, and if it is still damaged the assistant gets a plain error instead of measurements.
- The assistant's "response to your playing" figures no longer carry the test sweep's "match clarity" (a riff scores low on it even when it matches perfectly, so it was read as unreliable). They carry the similarity of the dry and processed sound instead, with a plain note.
- A recording through the Box that answers "the pedal sent no audio" right after the Box restarted is tried once more before an error is shown.
- Listening to the player no longer gives gain figures for bands where the dry guitar had little energy (a distorting preset fills them, which read as +37 dB), and gives no response figures at all unless the dry and processed sound are clearly alike.
- Every listening answer now says which preset, slot and snapshot were active, and warns when they changed while it was listening.
- Fetching a recording from the Box is much faster: one connection, half-second pieces, and the dry guitar as a single channel (needs the newer Box firmware; older firmware still works, slowly).

### Status

**Known issue (Box firmware):** after a Box restart that leaves the pedal powered, the editing channel may not answer; switching the Box's power off and on, or replugging the pedal's USB cable, fixes it.

Tried on an HX Stomp on Windows with a ToneStrand Box: listening to a played riff through the Box, a quiet test sweep (-40 dBFS) through the Box, and a before-and-after comparison of a Tube Screamer through the Box with live fetching. The effect of the pedal's VOLUME knob and of the Output block's Level on the USB recording was measured too (the knob changes nothing; Level -60 dB silences it), which is why the card asks to turn the amp down or unplug it. **Not yet tried on a pedal or a Box:**
- a played take on the very newest Box firmware (the one that fixes quiet takes being read too loud);
- the damaged-clip check on a really damaged clip (its limits come from measurements on one bad take and one wrongly decoded quiet take);
- the new measurement thresholds (dynamics, noise, distortion, the similarity gate for the response figures) on more than a few takes;
- the test signal's real level at the pedal at other levels than -40 dBFS;
- other units than the HX Stomp, and the pedal-stuck case after a Box restart (a power cycle of the Box is the cure).

## 1.1.1 - 2026-12-25

A bugfix release. It fixes effects being lost when an effect is dragged onto another, or added or moved by the assistant (a problem since 1.1.0). Nothing else changes.

### Fixed

- **Dragging an effect onto another on the pedal could lose one.** The editor sent the pedal a single "move block" onto the other effect, which can replace what it lands on. Two effects now trade places through a spare empty place of the path (three moves, each into an empty place); with no empty place nothing is sent and a note says so.
- **The assistant no longer loses an effect when it adds or moves one.** Two effects that trade places now go through a spare empty place (the pedal's "move block" can replace what it lands on), and an `add` into an occupied slot makes room by moving the effects along instead of being refused. `move` can also slide the effects in between along (`shift`), e.g. a vibe in front of the amp; with every slot full it is refused and the assistant is told to ask you whether it may take the effect out and put it back in its new place (same knobs, on/off and footswitch; `reinsert`). It refuses on its own when the effect has snapshot or expression settings that could not be put back, and it never removes an effect to make room. After a live edit the assistant is told to read the pedal back and check before saying it worked.
- After an edit from the assistant, the live tab no longer falls back to the saved tempo (120 BPM) when the pedal had reported another one.
- When the pedal is connected through a ToneStrand Box, the assistant's listening tools now say that listening needs the pedal plugged into the computer by USB, instead of sending you to check sound drivers.

### Status

Tried on an HX Stomp with a test build: dragging one effect onto another, moves through an empty place, and the refusal with a full chain (the take-out-and-put-back route kept all 8 effects and the amp's snapshot values). **Not yet tried on a pedal:** `add` making room, `move` with `shift`, `reinsert` as one step, and the tempo fix; they are covered by tests on a model pedal.

## 1.1.0 - 2026-12-24

The AI assistant and its ears. Nothing changes for people who leave the assistant off (it is off by default).

### Added

- **AI assistant (off until you switch it on in Settings > Assistant).** An AI app such as Claude can look up effects, build whole presets or variations of one sound, and edit the preset you are working on, through `tonestrand --mcp` and the open window. Its changes go to a draft copy or, if you choose, live to the pedal's edit buffer; it can never save to a slot, delete, or read your files. Every change is checked as a whole first, can be flipped between before and after, undone, or stopped. "Ask me before each change" is on by default; raising a level, gain, mix or feedback past a safe limit always asks. Switching the assistant off, closing ToneStrand or losing the pedal ends its approvals. Guide: [docs/ASSISTANT.md](docs/ASSISTANT.md).
- "Add to Claude Desktop / Google Antigravity / OpenAI Codex" buttons that write the assistant's entry into that app's own settings file (only on your click, with a copy of the old file kept).
- **Your rig** (several guitars, pickups, tuning, what you play through) and the unit's own limits, so presets are built for the guitar in your hands and the pedal you use. Presets for another unit only when you ask.
- Optional extras, each its own switch: read your saved presets (read only), remember short taste notes, search NAM captures on TONE3000 (you pick and download).
- **Ears (off until you switch it on).** The assistant can ask ToneStrand to record you playing, or to play a quiet test signal through the pedal over USB, and gets back loudness and a frequency curve as numbers (never the audio). Every recording waits for your click; the test signal can be allowed for 5 minutes. On Windows it uses the HX Stomp's own ASIO driver to record the processed sound (USB 1/2) and your dry guitar (USB 5/6) together. On an HX Stomp the test signal switches the Input block to USB 5/6 and puts your own source back afterwards (never saved). Listening runs in a helper process, so a failure in the audio driver cannot close the window with your unsaved work. macOS works through the system audio; Linux needs `--features linux-audio` (not in the downloads). See [docs/EARS.md](docs/EARS.md).
- Assistant tools built on the ears: level your snapshots and your presets against a loudness reference (typed, or measured from a preset), a preset check-up (never-heard blocks, clipping, noise, muddy/harsh/boomy/fizzy curves), variations at one loudness, and tone match against a recording you pick (WAV, FLAC, MP3, OGG, M4A; only numbers are kept, only for the session). The assistant can switch snapshots and presets on the pedal and go back (asks once per session; refuses when there are unsaved changes it can see).
- Writing a pedal-format preset to a slot now also checks that it was made for that unit, and refuses with both unit names.
- Preset slot names per unit (01A...; four presets per bank on the Stomp XL and HX Effects, three on the HX Stomp).

### Status

Tried by the author on one HX Stomp on Windows with Claude Desktop: building and editing presets, live edits, recording the processed and dry sound over the Line 6 driver, the test signal with the Input switch, snapshot switching, and a measure-edit-measure round.

**Released without being tried on a pedal:** the Input source, snapshot and preset coming back by themselves after a test signal or a comparison, stopping in the middle of a round, tone match (only generated WAV files), variations, the noise gate edit, the loudness reference, the fixes below, other units, macOS and Linux listening, the Antigravity and OpenAI buttons, and the safety limits (80% of a knob's range, 30% per step) on real sound. Use "Make drafts" first and keep backups; report what you see with Activity > Problem report.

### Fixed in this release

- Closing ToneStrand while the assistant has moved the Input block, snapshot or preset puts them back first.
- The assistant's session approvals (live editing, switching snapshots and presets) end when the pedal disconnects.
- A change card made for drafts is not applied if the Live/Drafts setting changed while it was open.
- The local connection reads at most 1 MiB per message.

## 1.0.1 - 2026-12-23

A maintenance release: fixes from the December review, a hardened TONE3000 browser, and the first release signed with the Android keys kept in a protected GitHub environment.

### Fixed

- **TONE3000:** clicking into the client ID field and away no longer signs you out; only a real edit does. Redirects are followed correctly, default ports are handled, and a download's weights fingerprint is checked.
- Loading a preset survives a pedal that changes its number before it sends the document.
- The local-address check is exact (a host that only starts with "localhost" is no longer trusted), and a crash leaves a log.
- The mic pad now sits over the cab's photo, as in Focus mode (narrow windows keep the old pad beside the knobs).

### Security

- Dependency audit: `serde_json` and `url` updated (RUSTSEC-2026-0592, 0649, 0650, 0659); the `quick-xml` advisories are accepted with reasons written down.
- The release build is tighter (release profile), and the Rust toolchain is pinned to 1.97.0 in CI and releases.
- Android release signing keys are read from a protected `android-signing` environment that only `v*` tags can use.

## 1.0.0 - 2026-12-19

The first full release: ToneStrand leaves beta. It is still built and checked on an HX Stomp; the other units are supported from their documented layouts.

### Added

- **Restore from a backup** has an **IRs** tab: IRs kept before a slot was replaced or removed, and those in a whole-pedal backup, open the usual IR window with the slot filled in. A preset backup names the setlist it came from.
- **Compare two snapshots** of one preset (blocks on or off, snapshot-controlled knobs, Command Center), next to comparing two presets.
- **IR slots in use** (IRs page, "Where used..."): reads a setlist and lists which presets and blocks point at each User IR slot. A slot that moved can be pointed at again for the presets you tick; each is backed up first, written through the checked path and read back, and it stops at the first one that goes wrong.
- **Mic placement pad** on cabs that model a microphone (pedal presets and `.hlx` files), drawn over the cab's photo as Focus is: drag across for Position and down for Distance; the knobs beside it follow and the live preset hears each move.

### Fixed

- **Restoring the whole pedal** no longer sends NAM captures to a pedal that isn't confirmed to have the NAM A2 Lite firmware (a box to tick, as on the IRs page), and two IR files for one slot are no longer both written.
- **A transfer that stops half way** now ends the connection at once: nothing more is sent, not even an acknowledgement, and the commands waiting behind it are dropped.
- **`--put-slot`** backs up the slot first and checks the document fits the pedal's loaded preset; **`--send-hlx`** writes its backup safely and keeps the preset's name beside it.
- **Downloading IRs** never replaces a file already in the library (a numbered copy is made instead).
- **Opening a pedal slot** no longer replaces a preset file you have open (or another setlist's slot), so Ctrl+S can't overwrite it. A name is read from the right setlist.
- **Snapshot values in Controllers** go to the pedal (and the Block tab) when you edit the snapshot it is on; the other snapshots of the live preset are shown but not editable. "Add knob" lists the paired cab's knobs too.
- **Setlists:** the list and its names change together when the pedal answers; a "Copy, swap or move" box doesn't follow you to another setlist; restoring a backup made from another setlist says so.
- Slot writes and preset switches wait while a backup, a whole-pedal restore or the self-test is running.
- Footswitches and expression pedals offered for a `.hlx` or a pedal file are those of its unit (EXP 3 on a Helix, FS 6 and up); pedal files from another unit read by their own unit.
- The BPM box on the live preset is greyed out (the pedal's tempo is not sent from there).
- Sending a preset from the Library uses its saved name.
- A `.hlx` block you drag stays selected, and undo/redo can't leave a block number that no longer exists selected.
- Light palette: the drop-files veil and loop markers follow the palette, and coloured text (warnings, green and red notes, the accent colour) is darkened until it reads on every light surface (it was about 2.5 to 3.5:1, now 4.5:1 or more; a test covers every accent).
- Android: picking many files no longer overflows the JNI reference table or leaves a Java error pending; `.hls` setlists get the larger size limit; a failed save's temporary copy is removed once the old contents are back.
- `--cc-live` refuses a negative slot or snapshot.

### Security

- A crafted `.hxb` can no longer make ToneStrand allocate far more than the file's size (entries are counted by what they copy), and oversized backup and setlist files are refused before they are read.
- Library scans read only a WAV's header to spot NAM captures, files are size-checked before they are read, and a long recording is no longer mixed into memory whole.
- The ToneStrand Box client doesn't follow redirects, and a paired box is not followed to an address on the strength of an answer with no id.
- `--box-proxy` warns when it listens beyond this computer, limits connections, header sizes, channels and saved documents, and times out silent peers (its example now says 127.0.0.1).
- Update checks use https only, redirects included; leftover update download folders are cleared after a day; beta versions with more than one number compare correctly.
- The release workflow only makes the beta series leading to 1.0.0 the latest release, and uses the Inno Setup the runner already has.

### Changed

- Tidying: an empty tracked file, a dead flag and an emoji button label are gone; `Cargo.toml` names the ToneStrand Box; library folder scans skip folder links; the capture checks cache is bounded; a NAM capture with a weight that isn't a usable number is refused.

## 1.0.0-beta.27 - 2026-12-17

### Added

- **A TONE3000 capture browser** (IRs > TONE3000). Sign in with your TONE3000 account (in the browser, or with a code), search NAM captures as cards with pictures or as a list, and download one to your library when you ask. Sort by trending, popular, newest, oldest or most liked (the most liked of the 300 most downloaded: TONE3000 cannot sort by likes), narrow by gear, make or model, tag, creator (click a creator's name), verified creators and calibrated, like captures, and see each capture's pictures, tags, links and models.
- **What a download keeps.** The `.nam` goes to your library with a small note beside it (creator, license, TONE3000 page, model and hash); library rows show the creator and license, and "Open on TONE3000" is in the row's menu. ToneStrand tells you whether the pedal can run the capture (the same check as the converter). "Check my downloads for updates" asks TONE3000 whether a capture changed or was removed; a newer version is saved as a new file and nothing is replaced.
- **Find more captures from the editor.** The NAM capture list has "Find more captures on TONE3000...".
- Settings, Libraries, TONE3000: your own client ID (the app only ever uses the publishable one), sign out.

### Changed

- "Clear selection" in the library and IR views is the same size as the other buttons.

## 1.0.0-beta.26 - 2026-12-10

### Fixed

- **"Add an effect here" adds it there.** With an effect on both sides of the line, the new one used to go to the nearest empty place, often at the end. Now the effects after the line move along to open a place (or the ones before move back, when there is none after), with the split and merge staying with them. Cancelling the effect list leaves the empty place where it was opened.

## 1.0.0-beta.25 - 2026-12-07

### Fixed

- **Snapshots work in presets converted from `.hlx`.** The converted preset kept the other preset's number of knobs on controllers, so the pedal answered every snapshot change with "no such block or setting there" (or did not recall the knobs). The same number is now written when ToneStrand changes which knobs are on controllers. **Presets already converted stay wrong: send the `.hlx` to the slot again.**
- **Loading a preset shows it.** Double-click or Load in the pedal's list now brings the Live tab to the front, even with another tab or page open. Changes made on the pedal itself still leave you where you are.

## 1.0.0-beta.24 - 2026-12-07

### Fixed

- **A cleared slot can be written again.** Since beta.21, writing or restoring into a slot that had been cleared stopped with "the pedal's answer ... was not a preset document"; the pedal's answer for such a slot now counts as empty.
- **"Clear slot" backs up the preset first**, like every other slot write, and leaves the slot alone if the backup can't be made.

## 1.0.0-beta.23 - 2026-12-07

### Added

- **Old backups are cleared out.** Settings, Pedal, "Backups made before a write": keep the newest of each slot (10 unless you change it) or the copies of the last so many days (30). It covers only the "before overwrite" copies of presets and IRs; backups you start yourself are never deleted, and each slot's newest copy always stays. Old ones go to the Recycle Bin, and are left where they are when Windows may not be able to take them there; on Android and macOS, which have no bin here, they are deleted for good. This starts with the default (10 per slot) at the first write after updating.
- **Only the last 3 self-test runs are kept** (Windows): after a self-test with no failures, older run folders that hold nothing but what a run writes go to the Recycle Bin.

### Changed

- **A Helix LT or Rack is recognised by its USB number**, not only its name (an LT calls itself "HELIX" and was taken for a Floor). A Helix with a number not known can be picked while connected. Not tried on an LT or Rack.
- **"Save on pedal" backs up what the slot holds first**, like other writes, and does not save if the backup can't be made.
- **No second identical backup:** when a slot's newest automatic copy already holds the same preset (or IR) under the same name, no new file is made. New preset copies from a setlist other than the first say which one in their name (` sl2`).
- **A new name on the live preset is sent to the pedal when you press Enter** (or leave the field); Escape cancels. Before, it waited for "Save on pedal" and could be lost when the tab was read from the pedal again.

### Fixed

- **Renaming the loaded preset from the pedal list also renames its live tab**, so "Save on pedal" no longer brings the old name back.
- **A "Rename preset" question left open when the pedal disconnects is closed**, so it can't be sent to the next pedal.

## 1.0.0-beta.22 - 2026-12-07

### Fixed

- **Making a `.hlx` from a pedal preset uses the Command Center settings of the preset's own unit**, not the unit the app happens to be set up for.
- **`--send-hlx` converts a `.hlx` made for another unit** to the unit of the slot it is sent to (before, it used the preset as it was), shows what was adjusted, and stops before writing anything if the preset doesn't fit.
- **The app now notices another preset with the same number in another setlist** when it follows the pedal: the setlist is compared as well as the number, so picking preset 5 of another setlist on the unit reads that preset instead of staying on the old one.
- **A long command can no longer pile up the pedal's own messages without end.** The messages that come while a command runs keep only the newest 256, and a flood of the same message is stored once.
- **The self-test tells a lost connection from a refused step by what went wrong**, not by the words in the message. A reply that never comes now stops the self-test like the other signs of a lost connection (it says to check the test slots), and a refusal does not.
- **The self-test stops before changing anything if it can't write the IR backup** (the IR list or the test IR's file); it used to carry on without a backup.
- **A slow reply no longer costs the link to a ToneStrand Box.** While the app waits for the pedal (a flash write can take seconds) it keeps sending the box its "still here" message, as it does when idle; the box dropped a silent client after 6 seconds.
- **A box that stops reading can no longer freeze the app.** Writes to the box give up after 10 seconds and the link is reported lost.
- **The window no longer freezes while the preset library is read.** Looking through the library folder (opening a page, saving, importing, moving, deleting, changing a folder) happens in the background; the page keeps showing the list it had, with "Scanning..." beside the title, and updates when the new list is ready. An answer for an older look (the folder was changed meanwhile) is dropped.
- **The file dialogs (Open, Save as, pick a folder) no longer stop the window.** On Windows and Linux they open on a thread of their own, so the window keeps drawing and answering while a dialog is open.
- **Reading the USB list every few seconds and "Turn relay mode on" for a box no longer block the window**; both run in the background and report when done.
- **Restoring a backup keeps the preset's exact name.** A pedal preset document has no name inside, and a file name loses characters it cannot hold (slashes, quotes, trailing dots, long names), so every backup and every pedal preset saved to a file now has a small `.name` file beside it (`X.hxpreset.name`) with the real name. Restoring, the backups list, the library and Open read it; moving, copying or deleting a preset in the library carries it along. Older backups, and files without one, still take the name from the file name.

### Changed

- **The IR and NAM library no longer stops the window while it reads its folder.** Looking again (opening the page, "Look again", moving, deleting, converting) runs in the background with "Scanning..." beside the title, and the page no longer copies every file's details on each frame.
- **Android: the native library is asked to line up on 16 KB pages** (needed by newer Android devices); checked on the built library.
- **Less work on every frame in the editor.** The copy of the open preset kept for undo is reused while nothing changes (it used to be copied several times each frame), one block's knob values are read without reading the whole chain, and the library page no longer copies every preset card each frame.
- **Capture (.nam) checks are remembered.** The IR and NAM library no longer converts each capture again on every scan to see whether it can be converted; the answer is kept while the file stays the same.

## 1.0.0-beta.21 - 2026-12-07

### Added

- Following the unit on a Helix (issue #9): the tempo (a Helix sends it under another number), the block picked on the unit's screen, and a block added or removed on the unit (the preset is read again). Not yet checked on a Helix.

### Fixed
- **A new HX Stomp .hlx is written the way HX Edit writes one**: the Stomp's own input and output models (`HelixStomp_AppDSPFlow...`), the send output and an empty second path, instead of the bigger Helix's names.
- **"Update now" checks the installer's SHA-256.** Each release now has `ToneStrand-Setup-<version>.exe.sha256` beside the installer; the app downloads it, compares the installer with it and deletes the installer without running it on a mismatch, or when a release has no checksum. The download folder also gets a unique name instead of the process number.
- **Release workflow:** a release becomes the latest one (the one the update check sees) in a last job that no longer depends on the Android build succeeding (the release text says when the Android app is missing); the Android signing secrets are only read on a tag push, so a manual run builds unsigned.
- **The installer starts ToneStrand as the user who ran Setup**, not as administrator, after an all-users install (not tested yet).
- **A paired ToneStrand Box seen at a new address is no longer followed automatically.** The app keeps the old address, sends nothing to the new one, and asks "Use this address?" ("Use it" remembers the address; "Not now" waits until the app restarts), so a rogue device on the network can't get the saved pairing token by advertising a box's id. Boxes are for trusted networks only; elsewhere use the direct connection (the box's own network).
- **Android: saving over an existing file no longer risks emptying it.** The old contents are kept aside and put back if the write fails or comes out the wrong size. The picker now honours the requested file type, and a picked file over 64 MB (256 MB for backups) is refused with a clear message instead of filling the app's storage.
- The pairing code for a ToneStrand Box is escaped before it is sent in the address.
- **The live tab behaves after a reconnect or a close.** Copies of the preset marked "(offline)" from an earlier link are replaced by the new live tab (unless they have unsaved changes) instead of piling up, a live tab you closed and the follow brings back no longer takes the focus, and a failed edit or an unrelated error no longer throws off which copy of the preset is shown.
- **Converting a preset to another unit also carries the knobs on its input, output, split and merge**, and a preset left on a snapshot the new unit doesn't have moves to its last one instead of editing a hidden snapshot. Narrowing a preset to a unit with fewer places can no longer slide lane B left of the split, and a split beyond the unit's last place no longer crashes.
- **A .hlx sent to a pedal keeps its own current snapshot, its tempo in every snapshot and the controllers on an amp's cab**, and the Command Center and routes follow the pedal preset's own unit.
- **Moving a block to another footswitch keeps its LED colour, label and momentary setting.**
- `--send-hlx` reads a .hlx that starts with a byte-order mark.
- **Following the unit is harder to knock off course.** A change on the unit that arrives just after something this app sent is read a moment later instead of being dropped; knob and footswitch messages are held while the chain is about to be read again; picking the same preset again on the unit (to drop edits) is noticed; the live tab takes the pedal's own preset name.
- **A block taken out of a preset leaves its footswitch, knob controllers and snapshot settings behind no more.** In a .hlx the next effect added reused them; on a pedal preset a block moved along the chain left its assignments on the old slot, and a block taken out left them for the next one.
- **"Write back" and "Send to pedal" check the preset before sending it**, and "Write back" no longer marks the tab saved before the pedal has it (cancelling or a failed write used to lose the changes without a warning).
- **The pedal link no longer loses a message that arrives together with a reply**, and the pauses before a write really wait.
- **Following the unit:** a change on the unit that came right after a snapshot pick or one of ToneStrand's own edits is read a moment later instead of being skipped, a footswitch press no longer makes a needless re-read, and a preset that was switched while it was being read is read again.
- **The self-test refuses to start when the pedal doesn't say which preset is loaded**, and never writes over the loaded preset on units that report no setlist.
- **"Update now" is refused while a preset has unsaved changes**, and only installs from this project's releases over https.
- A preset opened from a pedal slot no longer replaces a tab of that slot that has unsaved changes (it opens next to it), a live tab that comes back doesn't pull you off a tab you are editing, and unplugging the pedal clears the confirmations and the self-test that were waiting.
- Typing or reading a value like "Low 3.0" no longer reads it as negative (only "Left" does).
- **Backups and files are never written over a file that is there.** Backing up into a folder again keeps the earlier copies, two setlists whose names come out the same get folders of their own, and converting NAM captures with the same name no longer replaces one with the other. File names can't be `..` or one of Windows' reserved names (CON, NUL ...), and are cut at 100 characters.
- A whole-pedal backup folder with two files for one slot restores the first and says the other was left out; a backup file (.hxb) that claims far more data than a backup holds is refused; a WAV with NaN or infinite samples plays as silence, and one over 64 MB is refused.
- A .hlx converted for another unit asks where to save instead of replacing the original; a library file moved or deleted while open in a tab is followed (or becomes an unsaved copy) instead of coming back on the next save; sending more IR files than free slots no longer puts the extras in slot 1; the self-test can't be started on the slot that has become the loaded preset.
- **A write to a pedal slot refuses to go ahead when the check can't be made.** If the pedal's loaded preset can't be read, or the document can't be read, nothing is written (before, the unit-shape check was skipped). A slot is only treated as empty when the pedal answers with an empty document; any other odd answer stops the write instead of skipping the backup. A failed read in the middle of a transfer now stops it, so no further piece is sent.
- **The effect list can no longer put its pick into another preset.** A pick goes to the tab the list was opened for (or is dropped with a note if that tab is gone), and unplugging the pedal closes the list.
- **A damaged tags file no longer wipes your tags.** It is set aside as `.tonestrand-tags.json.bad` (with a note) before new tags are written, and if that can't be done nothing is written.
- **Dropping a NAM capture on a folder moves its converted .wav only if the capture itself moved**, and a failed move is reported in the folder list.
- **The window notices when the link to the pedal has stopped** ("The link to the pedal stopped") instead of sitting on a dead link, and starts reconnecting if that is on.
- **A knob turned on the unit while you are editing now shows up.** Only the pedal's repeat of a value this window just sent is skipped (the same knob and value); the tempo from the unit is always shown.
- Selecting IR slots on the pedal no longer keeps slots that are gone after the list is read again.
- The command-line tools now exit with status 1 when they fail (the messages are unchanged).
- The ToneStrand Box relay tool (`--box-proxy`) closes a connection that announces an impossible frame size instead of crashing.
- **Two tabs no longer share the Focus pad's memory** (puck, Revert, Undo): each tab keeps its own, so Revert in one tab can't write values into the other.
- **Just selecting a block in a .hlx file is no longer an edit.** Bringing the block's values into range and adding the knobs the file lacked used to add an undo step (and a difference from the saved file) without the tab being marked changed; it is now done quietly, with no undo step.
- **Decimal numbers keep their stored width.** A 64-bit value moved by the Focus pad or typed in a knob cell stays 64-bit (a .hlx no longer shows 0.30000001192092896), and values from the pedal, the pad and the BPM box are stored in the type the pedal document already has (whole numbers stay whole, 32-bit stays 32-bit).
- **"Save as" no longer marks the tab saved if you changed the preset while the save dialog was open.** The file is written as it was when you pressed Save; the tab keeps its path but stays marked as changed.
- **A refused Command Center change leaves the preset untouched** (before, a slot the preset did not fully have could be half changed).
- **EXP 3 on a Helix is read as EXP 3** (the third expression pedal was shown as an unknown controller).
- A NAM capture whose converted values come out as NaN or infinite is refused instead of making a broken IR.
- **Writing, renaming, clearing or saving to a preset slot number the pedal does not have (below 0 or above 127) is refused** before anything is sent.
- A damaged document or backup that announces a huge length is refused cleanly on 32-bit devices; a number above 9.2 quintillion, and the width of an extension value, now come back in the same bytes they were read in.
- Two saves of the same file at once no longer share a temporary file name.

## 1.0.0-beta.20 - 2026-12-06

### Added
- **The live tab follows the pedal** (GitHub issue 9). A footswitch pressed, a knob turned, an effect swapped, added, removed or moved, a snapshot picked, the tempo changed or another preset picked on the unit now shows on the screen. Tested on an HX Stomp; other units are expected to behave the same. What is followed and what is not yet: [docs/FOLLOWING.md](docs/FOLLOWING.md).
- **The preset list and the live tab follow a preset picked on the unit at once** (an HX Stomp announces it; before, it was noticed within 15 seconds).
- **Settings, Pedal: "Write the pedal's own messages to Activity".** To find out what a pedal says when a footswitch is pressed or a knob turned on it (GitHub issue 9: the screen doesn't follow a footswitch on a Helix LT). Off by default.

## 1.0.0-beta.19 - 2026-12-06

### Changed
- **A tidier editor** (GitHub issues 6, 7 and 8). The preset list and the block and controllers panels sit on the page like the effects list, without a card around them. The "?" button is always the last thing in its row. Titles are in sentence case ("Path 1", "Presets"). "LIVE" is no longer shown a second time next to the preset name (the tab says it), and a snapshot still named "SNAPSHOT 3" shows just its number. Maximize sits in line with the first path's title instead of in a row of its own, and the logo is in line with the buttons. The path titles start at the same place and are the size of the other text, and a line separates BPM from the path meters.

### Fixed
- **Converting a preset to another unit also carries the knobs on its input, output, split and merge**, and a preset left on a snapshot the new unit doesn't have moves to its last one instead of editing a hidden snapshot. Narrowing a preset to a unit with fewer places can no longer slide lane B left of the split, and a split beyond the unit's last place no longer crashes.
- **A .hlx sent to a pedal keeps its own current snapshot, its tempo in every snapshot and the controllers on an amp's cab**, and the Command Center and routes follow the pedal preset's own unit.
- **Moving a block to another footswitch keeps its LED colour, label and momentary setting.**
- `--send-hlx` reads a .hlx that starts with a byte-order mark.
- With many or long snapshot names, the snapshot chips and the BPM and DSP readout move to their own row instead of running off the window.
- In a narrow window the top bar's pedal name no longer runs into "Unit", and a block's "based on ..." line no longer runs under its buttons.

## 1.0.0-beta.18 - 2026-12-05

### Added
- **Slightly bigger knobs, and a click on the ring goes there** (with the mouse; a dot shows where). Touch is as before.
- **Long-range knobs go faster the faster you turn them.** On delay and decay times, frequencies and levels in dB, a slow wheel notch is one step, a brisk one 20 and a fast spin 100 (never more than a twentieth of the range); a quick drag covers more than a slow one. Knobs with up to 200 steps are as before.
- **Pin the effects list.** "Pin" in "Change the effect" (or Settings, Editor) keeps the list beside the editor (on a wide window), to try one effect or amp after another: click one, or click in the list and step with Up and Down. It follows the selected block, and "Back to ..." returns the effect that was there first, with its knobs, snapshot values and footswitch and controller assignments. Not on Android.
- The effect picker marks the effect that is in the block now.

### Changed
- **Knobs are easier to see.** A lighter cap with a thin rim, and a brighter empty ring, in both themes.
- **Settings is rearranged**: categories on the left (General, Display, Editor, Libraries, Pedal, Effects, About), and only the chosen one on the right. In a narrow window the categories are a row above. The settings themselves are unchanged.

### Fixed
- **Converting a preset to another unit also carries the knobs on its input, output, split and merge**, and a preset left on a snapshot the new unit doesn't have moves to its last one instead of editing a hidden snapshot. Narrowing a preset to a unit with fewer places can no longer slide lane B left of the split, and a split beyond the unit's last place no longer crashes.
- **A .hlx sent to a pedal keeps its own current snapshot, its tempo in every snapshot and the controllers on an amp's cab**, and the Command Center and routes follow the pedal preset's own unit.
- **Moving a block to another footswitch keeps its LED colour, label and momentary setting.**
- `--send-hlx` reads a .hlx that starts with a byte-order mark.
- **Knobs move in fine steps.** The wheel and the arrows change the shown value by one step (1 ms, 1%, 0.1 dB) instead of a fiftieth of the whole range, which was 160 ms on an 8 s delay time. This is so on every effect. Dragging a long range is slower for the same reason, also on the low and high ends of a controller; Page Up and Down still jump a tenth.
- Adding or changing an effect from the picker can be undone in a preset opened from a file or slot.
- Changing an effect for a different one no longer leaves the old effect's knob assignments on it; its on/off footswitch stays.

## 1.0.0-beta.17 - 2026-12-03

### Added
- **Snapshots in a preset opened from a slot or a file.** Clicking a snapshot there now shows it, with its blocks on or off and its knob values, so it can be edited. Nothing goes to the pedal; on the live preset a click still switches the pedal.

### Changed
- **Focus keeps each snapshot's sound.** On a pedal preset, the knobs the pad moves are put on snapshots, so a click or drag changes the current snapshot only, as in the `.hlx` editor.

### Fixed
- **Converting a preset to another unit also carries the knobs on its input, output, split and merge**, and a preset left on a snapshot the new unit doesn't have moves to its last one instead of editing a hidden snapshot. Narrowing a preset to a unit with fewer places can no longer slide lane B left of the split, and a split beyond the unit's last place no longer crashes.
- **A .hlx sent to a pedal keeps its own current snapshot, its tempo in every snapshot and the controllers on an amp's cab**, and the Command Center and routes follow the pedal preset's own unit.
- **Moving a block to another footswitch keeps its LED colour, label and momentary setting.**
- `--send-hlx` reads a .hlx that starts with a byte-order mark.
- Focus on a pedal preset: the puck, Revert and Undo belong to one snapshot, so they no longer carry one snapshot's values into another.
- A knob that is on snapshots or a footswitch, turned in a pedal preset opened from a file or slot, is kept in the current snapshot.

## 1.0.0-beta.16 - 2026-12-03

### Added
- **Focus in the `.hlx` file editor.** Effects that have Focus tones get the same button and pad as on a pedal preset. Knobs the pad moves are kept in the current snapshot, like knobs turned by hand, and undo (Ctrl+Z) covers each move.

### Fixed (parallel paths)
- **Widening the lower lane no longer rearranges the main lane** (`.hlx` editor). Main-lane blocks were squeezed to the left, which could pull a cab or delay from after the merge into the parallel part and change the sound. A unit like the HX Stomp limits how many blocks a path holds, not which places they use.
- A lower lane can reach all the places, also on the HX Stomp; a split can sit before the last place.
- Opening a file whose lower-lane blocks start before the split slides those blocks right; before, the split moved, and with it what ran in parallel.
- "Remove split" puts the lower lane's effects in series where the lanes merged, in order. Before, they took the first free places, possibly ahead of the amp.
- Changing to a unit with fewer places keeps the order of the effects.
- No more empty box floating after the merge when the path is full.
- Pedal presets: a new effect on the lower lane goes after the ones already there, and moving effects into or out of the lower lane switches the split on or off with them.

## 1.0.0-beta.15 - 2026-12-03

### Added
- **The update notice shows what is new.** "What's new" beside "Update now" lists the changes of the release that is waiting.

### Fixed
- **Converting a preset to another unit also carries the knobs on its input, output, split and merge**, and a preset left on a snapshot the new unit doesn't have moves to its last one instead of editing a hidden snapshot. Narrowing a preset to a unit with fewer places can no longer slide lane B left of the split, and a split beyond the unit's last place no longer crashes.
- **A .hlx sent to a pedal keeps its own current snapshot, its tempo in every snapshot and the controllers on an amp's cab**, and the Command Center and routes follow the pedal preset's own unit.
- **Moving a block to another footswitch keeps its LED colour, label and momentary setting.**
- `--send-hlx` reads a .hlx that starts with a byte-order mark.
- **Opening an HX Stomp `.hlx` no longer moves its blocks.** A preset with one path showed only one or two of its blocks, stacked on each other, and a parallel preset could have a block pulled from after the merge into the parallel part. Saving such a tab would have written the moved positions. Opening a file now changes nothing.
- **Sending a `.hlx` to the pedal keeps the split and merge settings.** The split's type (A/B, Crossover, Dynamic) and the split and merge knobs were dropped; the pedal kept what the target preset had.

## 1.0.0-beta.14 - 2026-12-02

No changes to the program: this release exists to try the in-app update from beta.13.

## 1.0.0-beta.13 - 2026-12-02

### Added (issue #4)
- **The ToneStrand logo is the program's icon** in the Windows taskbar, on shortcuts and in Explorer.
- **Updating from inside the app.** ToneStrand looks for a newer version when it starts (switch it off in Settings, where "Check now" also lives). A bar offers "Update now": it downloads the installer, runs it quietly and reopens the new version. A copy unpacked from the zip gets a link to the download page instead.

## 1.0.0-beta.12 - 2026-12-02

### Fixed (issue #3)
- **"Make .hlx" for a Helix LT no longer refuses a wah on the toe switch.** A pedal preset with a wah on footswitch 13 (the
  expression pedal's toe switch, as HX Edit numbers it) was refused with "the Helix LT has 11". Helix units now accept 13;
  an HX Stomp still does not.

## 1.0.0-beta.11 - 2026-12-01

### Fixed (issue #3)
- **Lane B's OUT can be clicked in a pedal preset.** Where a split doesn't merge again, clicking the lower OUT opens a
  "Lane B output" setting with its destination (it was only possible in a `.hlx`). Changes are saved with the preset; while
  connected to a pedal it is read only, because the pedal has no command for it yet. The way the pedal stores this is now checked
  against a real preset.
- **The line from the split down to lane B no longer bends** when lane B has its own OUT.
- **Make .hlx keeps a split that doesn't merge.** A pedal preset whose lanes end in two outputs became a `.hlx` that merged them
  (a different sound). It now carries the unmerged split and lane B's output with its destination, pan and level, as HX Edit
  writes them, and the way back (`.hlx` to pedal preset) reads them too.
- **An output's Level and Pan were swapped in pedal presets.** The pedal keeps an output's pan before its level; the panel, 
  "Make .hlx" and the way back read them the other way round, so a centred output showed as "+0.5 dB, Left 100". Checked on a
  real Helix LT preset (not yet on an HX Stomp).

## 1.0.0-beta.10 - 2026-12-01

### Fixed (issue #3; thanks to the user who reported it on a Helix LT)
- **A split that doesn't merge again ends in two outputs.** When the merge is dragged past the end in HX Edit, so each lane
  has its own output (panned apart, say, to sound like two guitars), lane B is now drawn running to its own OUT instead of looping
  back to the split. Every OUT shows where it goes ("Multi", "Path 2A", "None"...) under it and in full when you hover; in a `.hlx`,
  clicking lane B's OUT shows its own destination and knobs.
- **Path 1 feeding path 2 is drawn as one signal.** When path 1's output (or either lane's, with no merge) goes to "Path 2A",
  "Path 2B" or "Path 2A+B", a line runs from that OUT down into path 2's IN, which reads "Path 1". Only the drawing changed:
  presets are written as before. Lane B's own output on a pedal preset is read from the merge (worked out from the file formats, not
  yet checked against such a preset).
- **Opening and saving a `.hlx` no longer merges a split that wasn't merged.** Opening a file used to mark every split path as
  merged, so saving a preset whose lanes go to their own outputs changed its sound. Checked against the reporter's own preset.

## 1.0.0-beta.9 - 2026-11-29

### New
- **HXtra snapshots 4-6, read only (issue #2).** For HX Stomps running the community [HXtra](https://github.com/wisemandenny/hxtra)
  firmware, which adds a second bank of snapshots: turn on Settings > HXtra, and a preset that has snapshots 4-6 shows them after
  1-3 in the top bar, greyed (name, tempo and which blocks are on when you hover), and is marked "4-6" in the library. They can't
  be picked or edited yet: switch to them on the pedal. Pedal backups (`.hxpreset`) keep them byte for byte. Built from HXtra's own
  research notes (thanks to its author) and not yet tried on a pedal running HXtra. See `docs/HXTRA.md`.

## 1.0.0-beta.8 - 2026-11-29

### Fixed (issue #1; thanks to the user who reported it on a Helix LT)
- **The DSP estimate matches the pedal.** A path holds 75 of HX Edit's "load" units, not 80: an effect that looked like it fit
  (Poly Sustain over a Glitch Delay on a nearly full path) was refused by the pedal. Percentages now read higher, and the DSP meter
  and the effect picker agree with what the pedal accepts much more closely. It is still an estimate.
- **IR blocks cost what they cost on current firmware** (2.5 units instead of 7 or 13), from HX Edit's own figure for firmware 3.20 and
  later; presets with an IR no longer look fuller than they are.
- **Each effect is listed once in the effect picker.** Older versions HX Edit hides (a second Poly Sustain, Glitch Delay,
  Vintage Digital...) are no longer offered; presets that use them still show their names and knobs.
- **A replacement the pedal refuses no longer empties the place.** The old effect, with its knobs, is put back; if the pedal refuses
  that too, the message says the place is now empty and that loading the preset again brings back the saved version.

### Changed
- **The effect picker warns before you pick.** An effect that would take the path over 100% is greyed out with "not enough DSP"
  (a replacement counts what the old effect frees); one that would bring it to 95-100% is shown in orange with "may not fit". A second
  Poly effect on a path is greyed out with "one Poly effect per path" (the pedal runs one per path).
- **When the pedal refuses a change, you see it.** A red message over the block panel says what was refused and why (for example
  "The pedal refused Poly Sustain on path 1: not enough DSP left. The previous effect was put back."); it goes after 8 seconds or a
  click or tap. The Activity log and the status line still have it.

## 1.0.0-beta.7 - 2026-11-24

### New
- **The Android app is a download (work in progress).** Each release now also carries `ToneStrand-<version>-android-arm64.apk`, a
  signed build for arm64 devices. It is not on the Play Store: sideload it (allow installing unknown apps, then open the file; Google
  Play Protect may warn). The author has tried it on one tablet; its main use is editing through the ToneStrand Box. If you installed
  a debug test build before, uninstall it first (the release is signed with a different key). See `docs/ANDROID.md`.

### Changed
- Release builds of the Android app are called "ToneStrand"; test builds keep "ToneStrand (test)".
- Behind the scenes: lint fixes (no change in behaviour) and the release workflow builds and signs the Android app.

## 1.0.0-beta.6 - 2026-11-23

### New
- **Focus mode.** A **Focus** button in the header of an amp or effect turns its photo into a pad with the model's five named tones
  (a centre and four corners; Line 6's Helix Stadium tones). Drag or tap and several parameters move together while the knobs beside the
  pad turn with the puck; on the loaded preset the pedal follows live. Click near a ring to land exactly on a tone; **Centre**,
  **Revert** and, for the loaded preset, **Undo** and **Redo** buttons; on a file a drag, tap, Centre or Revert is one step of the normal
  undo. Nothing is written until you click or drag. A **ghost ring** shows where the effect's current sound sits on the pad
  ("On the pad: Wall 42%"); a sound set by knobs says "Set by hand: closest tone ...". The knobs Focus moves are listed first, the others
  dimmed under "Not moved by Focus", and a dot marks a knob changed since your first move. Parameters that are the same in all five tones
  are left alone. The choice is remembered per effect, and Settings > Behaviour has "Open effects in Focus mode when available".
  The tones come from Helix Stadium Native 1.4.1 and are bundled for about 595 effect versions (`focus/`, made with
  `tonestrand --export-focus`); cabs, IRs, EQs and the Stadium-only amps have none. On a touch screen the pad, rings and buttons are larger.
  See `docs/FOCUS_MODE.md`. Not in the `.hlx` file editor yet.
- **Maximize the editor.** A Maximize button gives the whole page to the signal chain or to the block panel (Restore goes back; the choice is
  remembered), and a **strip of chips** shows the chain's blocks, per path and lane, with names cut short.
- **Type values in the knob's own units**: ranges of controllers (also the `.hlx` Low / High) and typed values use the units the knob shows
  (ms, %, dB, ...).
- **Android files and storage (work in progress, not tried on a real tablet).** File dialogs go through one asynchronous picker, the library can live
  in a shared ToneStrand folder on Android (missing files are copied across without ever replacing one) and backups are kept in both folders;
  the window keeps clear of the system bars, the on-screen keyboard works, touch scrolls lists and press-and-hold picks a preset up.
- **A built-in effects list.** The effect names, knob names, ranges and categories made from HX Edit 3.82 are kept in `catalogs/`.
  `tonestrand --export-catalog <HX Edit res folder> <catalogs folder> <version>` makes a list for another HX Edit version.
- **Android app (work in progress).** The editor runs on an Android tablet with touch, the on-screen keyboard and the system bars handled. The Android app takes a Wi-Fi multicast lock at start so it can find the ToneStrand Box, and has the ToneStrand launcher icon. CI builds a debug APK (informational). See `docs/ANDROID.md`.

### Changed
- **A single cab's Mic** is shown as the first control and named (it is 16 choices, no longer "Setting 6"), like a cab block and HX Edit.
- **Trails** (a delay's switch, and on any other effect that has one) is named and can be edited. The pedal refuses to change it as a single parameter, so ToneStrand
  changes it by sending the document back and checks what the pedal kept; the Mic is changed the same way.
- **Off / On switches and two-choice controls** are drawn as buttons in both states (the off state no longer looks like loose text), and
  rows of knobs have more room between them.
- **Smoother live editing.** A knob is sent about every 80 ms while it turns and its final value on release; changes waiting for the pedal
  collapse to the newest value of each knob; a Focus drag skips changes smaller than 0.1% of a knob's range.
- **Error messages** for a failed parameter change say which block and parameter.
- The effects list and the pedal and document code are in their own crate (`tonestrand-core`) with no UI dependency, and Settings says why
  the built-in effects list is in use (no HX Edit files, an older HX Edit, or not installed).
- The Getting started card shows the Install HX Edit step only when no effects list is loaded at all; the other steps are renumbered.

## 1.0.0-beta.5 - 2026-11-18

### New
- **The box is the ToneStrand Box.** The Wi-Fi box has its own firmware, flasher and guides now:
  https://github.com/radioactivetoy/tonestrand-box (a fork of the Helrig Box; the repository says so openly). The app calls
  it ToneStrand Box and finds it by `_tonestrandbox` or `tonestrandbox.local` (Helrig Box and ToneRelay builds are still
  found).
- **Direct mode.** Hold BOOT on the box for 2 to 4 seconds and it raises its own Wi-Fi network (set a password for it on its
  setup page first); join it from the computer and edit with no router. The box details say **Direct mode** when it is on.
- **The Connect menu says where the link goes** when you are connected: the cable, or the box with its address and whether it
  is on your Wi-Fi or on its own network.
- **A box that moves is found again.** If a box does not answer (it changed network, or went into direct mode), ToneStrand
  looks for it by name every few seconds and follows it to the new address; Check again does the same at once.

### Changed
- Command Center grid: the expression pedal's slots (toe switch and pedals) line up and sit in one group.
- The block menu no longer has "Edit knobs" (selecting a block already shows its knobs); a right-click selects the block.

## 1.0.0-beta.4 - 2026-11-18

### New
- **Command Center layouts for the other units** (HX Stomp XL, HX Effects, Helix Floor / LT / Rack): the grid, the
  editor and the `.hlx` conversion follow a per-unit slot table, arranged like the unit's panel. These layouts come
  from the documentation and are marked "not checked on a pedal" in the editor and in the conversion notes until
  someone runs them on a unit (see docs/ROADMAP.md for how).
- docs/ROADMAP.md: what is left and in what order. Linux is not supported (no HX Edit files there); CI builds macOS only.
- **Library tags and wider search:** give a preset tags from its right-click menu (kept in a small file in the
  library folder, by file name, so they follow a preset between folders); click a tag to show those presets;
  search also looks in snapshot names and tags (`#tag` is exact).
- **First connection to a unit** shows what has been tried on it (only the HX Stomp so far) and how to report a problem.
- **Problem report** (Activity menu): a folder in Downloads with the log, version, unit and what is checked on it,
  and, if asked, the open preset. Nothing is sent anywhere.
- **The `.hlx` editor's amp and cab panel** is two same-size sections with a photo each, like the pedal editor.
- **Command Center changes on the loaded preset use the pedal's own requests** (op 67/48/33 for a type, 68 for a
  value, 58 for Momentary) instead of rewriting the whole preset, then check what the pedal holds and fall back to
  the whole write if it differs or the edit is for a snapshot the pedal has not selected (which would recall it).
  Checked on an HX Stomp.
  Lab tool: `--cc-live`.
- `--help` separates the read-only tools from the lab tools that write to the pedal; CI also builds on macOS and
  Linux (informational).
- **Keyboard and screen-reader support, first step:** Tab and Shift+Tab move through the controls, with a ring on the
  ones drawn by hand (chain blocks, the IN and OUT ends, Command Center triggers, picker rows, library cards, preset
  rows, tabs, knobs) once you use the keyboard; Enter or Space presses the focused one. **Knobs can be set from the
  keyboard**: arrows (Shift = fine), Page Up and Down, Home and End, Delete for the default. Those controls now also
  tell a screen reader what they are (block name and state, knob name and value). F1 lists these keys. Not done: the
  order Tab visits the panels in follows how the window is built (top bar, status bar, left panel, then the editor),
  and the chain diagram's own arrow-key moves need a click on a block first.
- Problem reports never overwrite an earlier one.
- **Make .hlx: a pedal preset as a `.hlx`, and from there for another unit.** The new "Make .hlx" menu in the top bar
  of a pedal preset opens a `.hlx` copy in a new tab, or one made for the unit set at the top (a Stomp preset for a
  Helix Floor gets its Path 2 to fill, with a list of what had to change). Carried: blocks with their knob values and
  cabs, the split and merge, input and output, names, tempo, each snapshot's block on/offs, footswitch assignments,
  knob controllers with their snapshot values (also on a cab, the input and output), the Command Center with its
  per-snapshot values, and the guitar input settings. A controller on a block's on/off, a global setting or a split
  is reported and left out, as are models with no `.hlx` name. All 126 real Stomp presets tried make the trip pedal
  preset → `.hlx` → pedal preset with the same blocks, values, snapshots, footswitches, controllers and commands, and
  fit a Stomp XL and a Helix Floor. Command line: `--to-hlx`.

### Fixed
- **Converting a preset to another unit also carries the knobs on its input, output, split and merge**, and a preset left on a snapshot the new unit doesn't have moves to its last one instead of editing a hidden snapshot. Narrowing a preset to a unit with fewer places can no longer slide lane B left of the split, and a split beyond the unit's last place no longer crashes.
- **A .hlx sent to a pedal keeps its own current snapshot, its tempo in every snapshot and the controllers on an amp's cab**, and the Command Center and routes follow the pedal preset's own unit.
- **Moving a block to another footswitch keeps its LED colour, label and momentary setting.**
- `--send-hlx` reads a .hlx that starts with a byte-order mark.
- Several edits sent to the pedal in a row could still show an older copy of the preset for a moment; the choice of which copy to
  show is now one small tested piece, and a Command Center write that falls back to the whole preset no longer
  triggers a refresh for differences the pedal keeps by its own rules.

## 1.0.0-beta.3 - 2026-11-18

### New
- **Command Center on the pedal (HX Stomp)**, now complete: a Command Center tab in the Controllers card with a
  trigger grid (Instant 1-6, FS 1-5, EXP 1-2) and an editor per trigger for every command type (MIDI CC,
  CC Toggle, Note On, Bank/Program, MMC, Hotkey, HX Preset, HX Snapshot, HX Looper, pedal MIDI CC). Each snapshot
  keeps its own values (the preset's snapshot bar picks which), CC Toggle and Hotkey have a Momentary switch, and
  the footswitch gets its name from the command. On the loaded preset a change reaches the pedal at once (kept by
  "Save on pedal"). The slot order and every argument layout were checked against another editor's traffic on a pedal.
- **A `.hlx` sent to the pedal carries its Command Center** (waits held to the pedal's limit of 20, Momentary
  flags, each snapshot's own values).
- **Input and output panels** follow the layout of an effect's: icon tile, jack picture, one row of settings.
  Guitar In-Z and Guitar Pad moved from the Controllers tab to the Input block's panel.
- **Block panels have one height**; an amp with a cab is two sections of it, each with its own photo and a
  line between. A model's description is behind a (?) next to its name.
- Tools: `--commands`, `--cc-compare`, `--cc-raw`, `--cc-reload`, `--box-proxy` (log what another editor sends
  the pedal), `--dump-loaded`, `--send-hlx`, `--cc-snap`, `--put-slot` (see docs/BUILDING.md).

### Fixed
- **Converting a preset to another unit also carries the knobs on its input, output, split and merge**, and a preset left on a snapshot the new unit doesn't have moves to its last one instead of editing a hidden snapshot. Narrowing a preset to a unit with fewer places can no longer slide lane B left of the split, and a split beyond the unit's last place no longer crashes.
- **A .hlx sent to a pedal keeps its own current snapshot, its tempo in every snapshot and the controllers on an amp's cab**, and the Command Center and routes follow the pedal preset's own unit.
- **Moving a block to another footswitch keeps its LED colour, label and momentary setting.**
- `--send-hlx` reads a .hlx that starts with a byte-order mark.
- A pedal document's Command Center was read from the first element of each row; the pedal's own rows start with 0
  and keep the type in a separate list, so every command except HX Preset showed as empty. Both are now read and
  written as the pedal does.
- Command Center footswitch labels: the pedal's FS 1 to FS 5 are slots 6 to 10 (FS 4 / FS 5 were wrong).
- Changing a Command Center command on the loaded preset could jump back to "None" or change again: the window
  was refreshed from the pedal after every edit and an older refresh overwrote the next change. It now keeps
  what you set and only reloads if the pedal kept something different. The same race affected the other live
  edits (guitar input, effects, moves, snapshots, controllers, footswitches): when edits are sent in a row, only the
  newest copy of the preset from the pedal is shown.

### Known gaps
- Command Center is read and edited on the HX Stomp only; other units get a note that it wasn't carried over.
- The names and defaults of the Bank/Program and HX Looper switches, and HX Looper's press and release/hold fields,
  are not checked on a pedal.
- The `.hlx` editor's amp and cab panel keeps the older single-column layout.
- Command Center changes use the whole-preset write (op 21), not the pedal's own live commands.

## 1.0.0-beta.2 - 2026-11-17

### New
- **Guitar input card** on a pedal preset's Controllers tab: the guitar input impedance (Auto to 1M) and the
  guitar pad (Global, Off, On). On the loaded preset a change reaches the pedal at once (kept by "Save on
  pedal"); on a file or a slot copy it changes the document. Auto lets the pedal pick the impedance from the
  first effect in the chain; a value set here is the preset's own and wins over the pedal's global setting.
- The file formats notes record how the preset and global input settings interact (checked on an HX Stomp).

## 1.0.0-beta.1 - 2026-11-17

First beta. Checked on an **HX Stomp** (through a Helrig Box for this release); the other units
(HX Stomp XL, HX Effects, Helix Floor / LT / Rack) are supported on a best-effort basis from their
documented layouts and panels and have not been tried on real hardware.

### New
- **Light theme**, or follow the computer (Settings > Display). Text contrast is tested for every
  surface and accent colour.
- **Compare two presets** (Open menu): open tabs or files, `.hlx` or pedal documents; lists blocks
  added, removed or swapped, on/off, knob values, split and merge points, tempo and snapshot names.
- **Restore the whole pedal** from a "Back up the whole pedal" folder, with a list of what it holds first;
  every slot it replaces is backed up and every preset is read back.
- **Command Center on the pedal document**: every command is shown; FS 4 and FS 5 can be set to HX Preset
  or HX Snapshot, in a file or live on the loaded preset (kept by "Save on pedal").
- **Snapshot copy on the live preset** through the pedal's own copy and paste.
- **Auto-reconnect** after a dropped link (USB or Helrig Box): five tries, a little later each time.
- Stereo sends, returns and FX loops show two jacks; jack hints on hover for the Helix Floor, Rack, LT,
  HX Stomp, Stomp XL and HX Effects.
- Input and output choices are listed per unit, and converting a preset between units keeps what the
  routes mean (and renames the input and output models between the Helix and Stomp families).
- Sending a `.hlx` to the pedal carries each path's input and output settings, the guitar input
  impedance and the guitar pad.
- A connect prompt in the empty pedal list; a plainer conversion dialog.

### Fixed
- **Converting a preset to another unit also carries the knobs on its input, output, split and merge**, and a preset left on a snapshot the new unit doesn't have moves to its last one instead of editing a hidden snapshot. Narrowing a preset to a unit with fewer places can no longer slide lane B left of the split, and a split beyond the unit's last place no longer crashes.
- **A .hlx sent to a pedal keeps its own current snapshot, its tempo in every snapshot and the controllers on an amp's cab**, and the Command Center and routes follow the pedal preset's own unit.
- **Moving a block to another footswitch keeps its LED colour, label and momentary setting.**
- `--send-hlx` reads a .hlx that starts with a byte-order mark.
- Removing a split no longer puts parallel-lane effects beyond the unit's last place (or deletes them);
  it refuses with a note when the main lane is full.
- The Send / Return picker follows the unit of the open file, not the connected pedal; a return is only
  placed at or after the clicked line, and "before its send" is checked on both lanes.
- A split or merge imported from a longer path is held to the pedal's columns.
- Converting between units moves blocks past the new unit's last place and drops the leftovers of a
  removed Path 2; the HX Stomp XL no longer offers Ext Amp; the HX Effects has two FX loops, not four.
- A damaged `.hxb` can no longer crash the app; presets taken from backups get the usual `.hlx` wrapper;
  `.hlx` files saved with a byte-order mark open.
- Sending a `.hxpreset` made for another unit is refused; the editor's Send is off for a file of
  another unit; a write into the playing slot refreshes the live tab; a failed IR delete refreshes the list.
- The pedal model is read from its own name, not from a Helrig Box's label.
- A bypassed FX Loop keeps the dry line drawn.

### Known limits
- Only the HX Stomp has been tried on real hardware; slot copy / swap / move by drag, USB (not re-run for this beta), restore of IRs
  and several setlists have not.
- Command Center on the pedal: only FS 4 and FS 5, and only HX Preset and HX Snapshot, can be changed;
  other commands are shown and kept as they are (change them in HX Edit).
- The Helrig Box token is kept in plain text in the settings file, and the Box link is not encrypted.
- Windows only; the installer is not code-signed, so SmartScreen may warn.

## 0.3.0 - 2026-11-16

First tagged release.

### Safer for your presets and files
- Slot writes stop if a backup can't be made; IR imports and deletes back up the IRs they replace.
- Documents go to the pedal only through a checked encoder (no stale offset table, nothing
  unknown after the tone section); a write is read back and compared.
- Closing a tab or the window with unsaved changes asks first.
- Files are written atomically; imports never replace an existing file; a damaged settings file
  is kept as `settings.json.bad` instead of being overwritten.
- Fixes for USB recovery after a failed read or a timed-out write, IPv6 Helrig Box addresses,
  and a crash on damaged preset files.

### Usability
- Slot restore from backups, a full backup (all setlists and IRs), delete to the Recycle Bin.
- Drag and drop, recent files, reopen last session, F2 rename, shortcuts window (F1),
  keyboard shortcuts for tabs, name length counters, library search and sort.
- The window remembers its size and position; a Getting started card; automatic reconnect
  of a USB pedal; a Revert button for the live preset.
- The Classic look was removed; the accent colour is chosen in Settings.
- The playing preset opens in a live tab when you connect.

### Under the hood
- No compiler warnings, clippy clean, formatted with rustfmt, CI on every pull request.
- A fake pedal for testing the protocol layer without hardware.
- Windows installer and zip built by GitHub Actions.

### Notes
- ToneStrand needs Line 6's HX Edit installed on the same computer: it reads the effect names
  and knob ranges from it.
- The program is not code-signed, so Windows SmartScreen may warn on the first run.
