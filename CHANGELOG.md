# Changelog

## Unreleased

### Changed

- **TONE3000 needs your own key.** ToneStrand no longer ships a TONE3000 client ID. Make a free key at tone3000.com/settings and paste the publishable client ID (`t3k_pub_...`) in Settings > Libraries > TONE3000. A sign-in made with the old built-in key is dropped on first start; sign in again after adding your key.

## 1.4.3 - 2026-12-29

A download for Apple silicon Macs. Nothing else in the app changes.

### What you will notice

- **ToneStrand for Mac (Apple silicon).** Releases now carry `ToneStrand-1.4.3-macos-arm64.zip`: a `ToneStrand.app` for Macs with an M1 chip or newer (macOS 11 or newer). There is no Intel Mac version. It is **untested on a Mac**: the pedal over USB, a ToneStrand Box, listening, and the TONE3000 sign-in have not been tried there. The app is not signed with a paid Apple account, so the first start needs your OK: open it, choose Done on the warning, then System Settings > Privacy & Security > Open Anyway. macOS also asks for Local Network (to find a Box) and Microphone (for listening); allow them. The steps are in [docs/MACOS.md](https://github.com/radioactivetoy/ToneStrand/blob/main/docs/MACOS.md), and a test list is in [docs/MACOS-TEST.md](https://github.com/radioactivetoy/ToneStrand/blob/main/docs/MACOS-TEST.md). "Update now" still works on Windows only; on a Mac the update notice opens the download page.

### Checked

- On GitHub's build machines (not a pedal): the app builds for Apple silicon, starts, draws its window to a picture, and the zip unpacks to an app whose signature verifies (`codesign --verify --deep --strict`, ad-hoc).

### For developers

- **The release builds the Mac app in separate jobs.** `macos` (an Apple-silicon runner, which also starts the app) and `macos-cross` (an Intel runner that cross-compiles the same program) run at the same time, and the first to succeed is used. Neither holds the other files back: a job `publish-mac` adds the zip and a note to the release afterwards, and does nothing if both failed. GitHub's Mac runners are often short, so if the Mac file is missing, "Re-run failed jobs" on the release run adds it later. See `docs/MACOS.md` and `packaging/macos/`.
- **The automatic Mac check in CI runs on `macos-15-intel`**, which gets a machine more often than the Apple-silicon runners.

## 1.4.2 - 2026-12-28

Small fixes around pairing a Box, the Gig check and the library tags, a safer release process, and an updated Box network library.

### What you will notice

- **Pairing a Box keeps the pedal menu open.** Pair and Pair again used to close the menu, so the countdown for the BOOT button, the result and any error showed only in the Activity log. The menu now stays open and shows them. The countdown has a Cancel button, and the Box's details say how the last pairing ended (paired, not pressed in time, closed, failed or cancelled). The menu closes on a click outside it, or when you pick Connect, Disconnect, Refresh, Gig check, Level meter or Update.
- **The stuck-pedal advice says to wait 5 seconds.** A USB cable plugged back in within about 2.5 seconds leaves the pedal's editing channel silent; 3.6 seconds or more resets it. The handshake error, the Gig check line and the troubleshooting and listening guides now say to leave the cable out for at least 5 seconds.
- **Gig check counts cable drops right.** One unplug and replug used to count as two drops. With a Box that reports the exact number (Box 1.6.1) the line says "once", "2 times" and so on. With an older Box it says "at least N times" and says nothing for one or two arrivals, which are normal at start-up. The line ends with "Ignore this if you unplugged it on purpose."
- **The new-tag box in a preset's Tags menu can be clicked again.** The menu closed on any click inside it, so a new tag could not be typed (only ticking an existing tag worked). It now closes on a click outside, or when a tag is chosen.
- **Each preset has its own tags.** Tags used to belong to a file name, so two presets called `Lead.hlx` in different folders shared their tags. They are now kept per file (by its place in the library, in `.tonestrand-tags-v2.json`). Nobody loses tags: the first time, every file that shared a name keeps those tags, and from the first change on they are separate. Tags follow a preset that ToneStrand moves, and a folder it renames; deleting a preset in ToneStrand deletes its tags. A file moved by hand in the file manager keeps its tags when it is clear (one file gone and one new file with that name); otherwise nothing is guessed and nothing is thrown away, so tags of files that are only missing (an unplugged drive) come back with them. The old `.tonestrand-tags.json` is left as it was: an older ToneStrand keeps working with it, but tags changed in the new version do not show there and the other way round.

### Checked on an HX Stomp

Tried on an HX Stomp through a ToneStrand Box, with one app build holding these changes. On a Box running 1.6.0: connecting (12 rounds in a row), writing a preset and reading it back, pairing again with the window that stays open, and a Gig check without drops. On the Box build that became 1.6.1: three cable pulls with the exact count in the Gig check, a backup of all 126 presets, and listening (a full 10-second recording with sensible levels and no clipping).

### Not confirmed on a pedal

- Pairing again with the menu that stays open worked on a real Box. The countdown and its Cancel button were not looked at in detail; the failure path was looked at offline, and a test covers a pairing that runs out of time.
- The tag moves made by hand outside ToneStrand, and the damaged-tags-file path, are covered by tests only.

### For developers

- **The Box network library (tungstenite) is updated from 0.24 to 0.30.** Nothing changes in how a Box is used. On the Windows GNU toolchain `.cargo/config.toml` selects a random-number backend that builds without `dlltool` (MSVC builds are not affected).
- **The TOML library (toml_edit) is updated from 0.22 to 0.25.** ToneStrand only uses it to write the assistant's entry into Codex's `config.toml` when you add ToneStrand there; nothing else reads or writes TOML.
- **The release workflow is split.** The Windows, Linux and Android jobs build with a read-only token and hand their files on as run artifacts; only a final `publish` job, which runs no project or dependency code, can write to the repository. It checks the installer against its `.sha256` and creates the release as a draft before making it visible. Third-party actions are pinned by commit. A run by hand builds Windows and Linux and lists what a tag would publish. See `docs/BUILDING.md`.

## 1.4.1 - 2026-12-28

Fixes from a review of the whole app, and a new README and listening guide. Nothing here adds a pedal feature; it makes what is there safer and clearer.

### What you will notice

- **An edit by the assistant on the loaded preset now counts as unsaved**, as an edit in the window does. Switching to another preset or trying a draft on the pedal refuses and tells you, instead of dropping the assistant's edit. Undoing everything the assistant changed, saving, or reloading clears the mark.
- **ToneStrand asks before it drops unsaved changes on the pedal's loaded preset.** Loading another preset from the list (Load, double-click, the right-click menu), or writing, clearing or moving over the loaded slot, now asks when the preset is marked as changed: save it first (the normal save, with its backup), go on without saving, or cancel. It is a setting, **on by default** (Settings > Ask before: "Loading another preset, or writing over the loaded one, when the loaded preset has unsaved changes"), also for existing settings files. Changes made on the pedal itself are not recognised.
- **A new preset from the assistant starts without the open preset's Command Center commands.** It used to be a copy of the open preset with its blocks cleared, so it kept that preset's MIDI, preset and snapshot commands and would send them when loaded. They are cleared now, and the assistant's plan says so. Editing a draft that is a copy of a preset, and copying a preset, keep the commands.
- **"Forget all pairings" asks first.**
- **The self-test never preselects a slot that holds a preset.** It offers the last empty slot that is not loaded; with no empty slot you must pick one yourself.
- **A `.hlx` the assistant saves never replaces a file.** The free file name was chosen when the card appeared; a file made while the card was open could be replaced when you clicked. The name is now checked again at the click.
- **The assistant log says what happened.** A slot write or slot change is logged as "approved" at your click and as written, or "not confirmed", when the pedal's list answers. A card nobody answered in time is logged as such.
- **Command Center:** the two explaining lines under the page are now a tooltip on the snapshot badge, the marker above each trigger is drawn (it showed as an empty box), the arrow on the assistant's review card no longer shows as an empty box either, and the wait is limited to 0 to 20 everywhere (the pedal holds a larger wait to 20 anyway).
- **An importing note:** a block's on/off assigned to an expression pedal in a `.hlx` was dropped without a word; the import now says so.
- **New documentation:** the README is shorter and starts from what you can do, the full feature list and the pictures are in `docs/FEATURES.md`, and `docs/ASSISTANT.md` has a plain-words guide to what the assistant can do with listening, with example requests. The README pictures show the current look.

### Checked on an HX Stomp

Tried on an HX Stomp through a ToneStrand Box: connecting twice in a row, the self-test offering no slot when every slot holds a preset, an assistant write to a slot with its backup and log lines, a card nobody answered, a saved `.hlx` getting a number instead of replacing a file, the unsaved mark after an assistant edit (and the assistant refusing to load another preset until it is saved or undone), the Command Center tiles, tooltip and wait limit, the question before unsaved changes are dropped (Load, double-click and the right-click menu, its three answers, "save it first" with its backup, and the setting switched off), the unsaved mark after a knob, on/off, add, remove, replace and move edit, and a new assistant preset without Command Center commands. "Forget all pairings" was tried in the window without a Box.

### Not confirmed on a pedal

- The idle-connection limit on the assistant's channel, the checks on IR slot numbers, folder names and the Box's recording length, the Box hello limit, and the `.hlx` import note are covered by tests only.

### Fixed (internal)

- The assistant's local channel closes a connection that sends nothing for 60 s (16 idle connections used to keep every real call out until the program was restarted); the assistant's edits and their undo run on a copy that replaces the tab's preset only when all of it applied; undo records and draft entries of closed tabs are dropped (each held two copies of the preset).
- Reading, renaming and deleting an IR slot refuse a slot number the pedal does not have; renaming a library folder to nothing or dots is refused; a Box recording length far past what was asked is refused; the Box link's hello wait has an overall limit (10 s); the TONE3000 sign-in file is created private (0600 on Unix).
- The tests no longer append to the real assistant log of whoever runs them, and a made-up preset now runs the `.hlx` round trip in CI.

## 1.4.0 - 2026-12-27

The assistant can do more with controllers and preset slots, the editor and library get small conveniences, the window library moves to a new version, and opening a connection to the Box and writing over a damaged slot are more robust.

### Not confirmed on a pedal

- Writing over a slot that holds a cut-short preset, and the automatic second try when the pedal does not confirm a channel while a connection opens, are tested against a simulated pedal only.
- The range slider for expression pedals and the closable preset list were not tried on a touch screen.

### Assistant

- **A delay's or reverb's Trails (and a cab's Mic) are kept when a preset is converted, and the Trails switch works.** The pedal stores these as one value after the knobs HX Edit lists, and only once it has been set. Converting a pedal preset to `.hlx` left them out, converting a `.hlx` to the pedal never set them (Trails came back Off on every delay and reverb), and the live Trails switch changed nothing when the pedal's copy did not have the value yet. All three are fixed; the test that compares real presets through `.hlx` now also checks how many values each block has. A `.hlx` file that ToneStrand made from a pedal preset before this has no Trails or Mic in it and can't get them back; backups and pedal presets are not affected. Found and fixed by Brock Henry in a fork (https://github.com/entropical/ToneStrand), whose change this takes.
- **The assistant sees what each controller moves.** `get_loaded_preset` (and `read_saved_preset`) now lists the preset's expression pedals, footswitch knobs and MIDI CCs: the source, the effect and knob, and the range they sweep as shown and as stored, instead of only how many assignments are used. After an `assign_exp`, reading the preset back now shows the range the pedal actually holds. Read only. The idea is taken from the same change by Brock Henry in https://github.com/entropical/ToneStrand (commit 4049e2a) that lists controllers in its preset summaries; the code is ours.
- **The assistant can use MIDI CCs.** It can put a block's on/off on a CC (`on_off_cc`), and put a knob on a CC with a range, change a CC's number and range, or take a knob off it (`assign_cc`, `unassign_cc`). The setting is Settings > Assistant, "Switch blocks on and off from MIDI": **Off** until you choose, or Ask each time. Changes on the loaded preset go to the pedal's edit buffer, never to a slot, and are read back. In the window, Controllers > MIDI CC > "+ Add" lists "On/off" first for each block, and a block on a CC shows its number with a remove button. Checked on an HX Stomp. The assignment's record is taken from a change by Brock Henry in https://github.com/entropical/ToneStrand (commit 5b8c11a).
- The assistant can rename, copy, move and swap preset slots (`change_slots`). It has its own switch in Settings > Assistant (Off by default). Every call shows a card naming each slot involved, what it holds now and what it will hold, and waits for your click. Each slot that is replaced or emptied is backed up first, every written slot is read back, and the preset loaded on the pedal is never replaced or emptied.

### Changed

- **The preset list on the left of the editor can be hidden.** Drag its edge in past the narrowest width (or press the arrow at its top) and it slides shut, leaving a slim strip; drag that strip's edge out or click it to bring the list back. Whether it is open, and how wide it is, is kept for next time. On a touch screen the edge is wider to catch.
- **Interface library upgrade:** the window library (eframe and egui) moves from 0.31 to 0.38. The look and the behaviour are meant to stay as they are; the file dialog library (`rfd`) moves to 0.18 with it.
- **Linux: no screen reader link for now.** The Linux build no longer includes the accessibility link to screen readers, because the library behind it (`zbus` 5) has a security notice (RUSTSEC-2026-0724) and no published version of it uses the fixed `zbus` 6.9 or newer. Windows and macOS keep their screen reader support. It is switched back on for Linux when that library uses `zbus` 6.9 or newer (see `Cargo.toml`). This also removes the `zbus` entries from the 1.3.0 known issue below.
- **Windows (GNU toolchain) builds need no `dlltool` or assembler:** a patched copy of `windows-link` is used there (`vendor/windows-link`); other targets are unchanged.
- **Expression pedal and MIDI CC ranges have a slider.** In the Controllers panel one slider between the "from" and "to" boxes sets both ends; the boxes stay for exact values. A **Flip** switch keeps a reversed sweep possible (heel above toe). Knobs with whole steps snap to their step; the slider is larger on a touch screen.
- **Opening a connection to the Box is more robust.** In long tests on a real Box, a connection rarely failed with "lost the box" or a WebSocket framing error, or with "the pedal did not confirm the channel". The Box link no longer uses socket timeouts (a reader thread waits instead), and each opening step waits for the answer on its own channel. If the pedal answers the hello but does not confirm a channel, ToneStrand tries once more on a new link. A run of 100 test rounds on a real Box with both changes was clean; the second try was never needed in it.
- **A slot holding a cut-short preset can be written over.** A write that broke off half way (for example a dropped connection) could leave a truncated preset in a slot, which then failed every read, including the backup that comes before a write. ToneStrand now keeps those bytes as a `.damaged` file in the backup folder, says there is no ordinary backup, and goes on with the write; if that file cannot be saved, nothing is written. Copy and move may land on such a slot, a swap with one is refused. A silent pedal or bytes that are not a preset still stop the write.

### Added

- **Suggestions while typing in the Library and IRs searches.** Under the box a short list offers preset, folder, effect, snapshot and tag names (and IR and capture names) that match what is typed; the arrow keys move through it, Enter or Tab picks one, Escape closes it. The list is built when the box is clicked into, so large libraries stay quick.

### For developers

- **Test builds an assistant can click through (not in releases):** a build made with `--features inspect` lets a program such as `egui_mcp` read the window and click, type, scroll and drag in it, on this computer's loopback address only. By default it runs without any pedal or Box connection and without saving settings. See [docs/INSPECTION.md](docs/INSPECTION.md).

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
- **Level meter.** A paired ToneStrand Box now has a "Level meter" button next to "Gig check". It opens a window with live bars: the pedal's output (left and right) and the guitar before the pedal, as the Box hears them over USB, with an average over the last 0.4 s, a two-second peak hold and a "too loud" warning near full scale. The Box measures in 100 ms blocks; nothing is recorded and the editing connection is not used. It needs Box firmware with audio revision 3 (a Box without it says so). The meter stops when its window closes, and when the assistant starts to listen. Over USB (no Box) there is no meter yet. Tried on one Box with an HX Stomp on 26 Dec 2026.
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
- **Gig check.** In the connection menu (the pedal button in the top bar), a paired ToneStrand Box now has a "Gig check" button. It asks the Box whether it is ready to play through: the pedal answers, the Wi-Fi signal and drops, the Box's memory, and whether it restarted by itself since the last check (with a Box that has the new health report, also why). It works with every Box that can record (1.4.0 and newer), but only a newer one tells why it restarted. The pedal test is the same short handshake the Box does after every session and leaves no session open. Tried on one Box with an HX Stomp on 26 Dec 2026.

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

Older versions (the 1.0.0 betas and 0.3.0) are in [CHANGELOG-beta.md](CHANGELOG-beta.md).
