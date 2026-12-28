# Everything ToneStrand does

The full list of features and the pictures that go with them. The README has the short version. Details of each feature are in
its own guide (linked below); [GETTING-STARTED.md](GETTING-STARTED.md) is the way in.

## The list

- **Focus mode**: a pad over the effect's photo that moves several parameters at once between five named tones, with the knobs following ([docs/FOCUS_MODE.md](FOCUS_MODE.md)).
- **Follows the unit**: footswitches, knobs, effect changes, moves, snapshots, tempo and preset changes made on
  the pedal show on the screen ([docs/FOLLOWING.md](FOLLOWING.md)).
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
  ([docs/TONE3000.md](TONE3000.md)).
- **AI assistant** (optional, off until you switch it on): an AI app such as Claude looks up effects, builds presets and variations
  of a sound, and edits the open preset, as a draft copy or live on the pedal. It knows your rig (guitars, pickups, tuning) and the
  unit's limits. Every change is checked as a whole first, asks where it matters (a big level, gain, mix or feedback raise always
  asks), can be undone, and it saves to a slot only if you turned that ability on, with a backup first ([docs/ASSISTANT.md](ASSISTANT.md), [docs/LLM_BRIDGE.md](LLM_BRIDGE.md)).
- **Ears** (optional, part of the assistant, off until you switch it on): the assistant can record you playing or play a quiet test
  signal through the pedal, over USB or through a ToneStrand Box (firmware 1.4.0 or newer), and gets loudness, a frequency curve,
  dynamics, noise and distortion as numbers, never the audio. It is used to level snapshots and presets, compare two takes, check a
  preset for muddy or harsh sound, and match a tone to a recording. Every recording waits for your click, and a panel shows what is
  happening. What you can ask for, with examples ("level my snapshots", "check this preset for harshness or noise", "make it sound like this recording"), what you do for each, and what asks first: [Listening in docs/ASSISTANT.md](ASSISTANT.md#listening-what-the-assistant-can-do-with-it). It has been tried on an HX Stomp on Windows, over USB and through a Box ([docs/EARS.md](EARS.md)).
- **HXtra** (optional community firmware for HX Stomp): its snapshots 4-6 shown read only ([docs/HXTRA.md](HXTRA.md)).
- Effect photos and descriptions, real-gear names (optional), effect-type icons, DSP estimate
  per path, a dark or light look (or follow the computer), and a choice of accent colour in Settings.
- **Problem report** (Activity menu): a folder in Downloads with the log, version, unit and what has been checked on it,
  and optionally the open preset; nothing is sent anywhere. The first time a unit connects, a notice says what has
  been tried on it (only the HX Stomp so far).
- A hidden **self-test** page (Ctrl+Shift+T) that exercises every pedal operation on one slot
  and one IR slot, with backups and automatic restore.


## Pictures


![The Focus pad over the US Deluxe Nrm amp's photo: five named tones in the corners and the middle, a puck, and the knobs beside it with dots on the ones that moved](images/focus-mode.png)

*Focus on a US Deluxe Nrm amp (block panel maximized): the effect's photo behind the pad, its five named tones, the puck, and the knobs
Focus moves listed first, with a dot on each one that has changed since the first move.*

Every amp and effect that has Focus tones gets a **Focus** button in its block's header. Press it and the effect's photo
becomes a pad with five named tones (a centre and four corners; the names come from Line 6's Helix Stadium). Drag or tap on
the pad and several parameters move together, blended between the tones; the knobs beside it turn with the puck and the pedal
follows live. Nothing is written until you click or drag, a gesture is one undo step, and Revert goes back to how the effect
was before. On a preset with snapshots it changes only the current one: the knobs it moves are put on snapshots. It has been used on an HX Stomp (the other Helix-family pedals share the effects but have not been tried), and it is something HX Edit does not have.
Read [docs/FOCUS_MODE.md](FOCUS_MODE.md) for how to use it and where the tones come from.

![Settings, Assistant: the switch, then each ability the assistant may have, every one with Off, Ask each time or Allowed, and the buttons that add ToneStrand to an AI app](images/assistant-settings.png)

*Settings > Assistant. It is off until you switch it on. Each ability beyond reading has its own level (new ones start Off); below are drafts or live editing, the buttons that connect your AI app, and the optional extras.*

![The ToneStrand editor with the sample preset: the signal chain on top, the selected amp's knobs below, snapshots and the DSP meter above the chain; the preset list on the left is empty because no pedal is connected](images/editor.png)

*The editor (here with the built-in sample preset and no pedal): the signal chain on top, the selected effect's knobs
below, snapshots and the DSP meter above the chain. With a pedal connected its preset list fills the left side and every
change is heard at once. Drag the list's edge in, or press the arrow at its top, to hide it; click the strip to bring it back.*

![The editor with the preset list closed to a slim strip at the left edge](images/editor-list-closed.png)

The **IRs** page lists the pedal's User IRs: which of the 128 slots are in use, with download, rename, remove and
"Send IRs or NAM captures" (the slot is backed up first).

![The Command Center tab of the Controllers card: a grid of the pedal's triggers (six instant commands, five footswitches, two expression pedals) with the selected trigger's command and values below](images/command-center.png)

*The Command Center of an HX Stomp preset: what each instant command, footswitch and expression pedal does,
with the command's own fields, a Momentary switch where the command has one, and values kept per snapshot.*

![An expression pedal's range: a slider between the from and to boxes, and a Flip switch for a reversed sweep](images/expression-range.png)

*An expression pedal's (or MIDI CC's) range has a slider between its "from" and "to" boxes; Flip keeps a reversed sweep.*

![The input block's panel: a jack picture, the source, the guitar input impedance and pad, and the noise gate](images/input-panel.png)

*The input and output blocks have the same layout as an effect: a picture on the left, the settings on the right.
The guitar input impedance and pad are settings of the preset and sit here.*

![The library page: preset cards with their effects and folders, a search box on top, folders on the left](images/library.png)

*The library: presets kept on this computer, in folders you make, searchable by name, effect, snapshot name or
tag (right-click a preset to tag it). While you type, a short list suggests names; the arrow keys and Enter pick one.*

![The library search box with a list of suggested names under it](images/library-search.png)

![The TONE3000 page: search, sort and filter chips on top, and NAM captures as picture cards with their gear, NAM and Lite pills, creator and age](images/tone3000-grid.png)

*TONE3000 captures (IRs > TONE3000): search NAM captures as picture cards or a list, sort and filter them, and see which of
the ones you downloaded have a newer version. The picture shows made-up demo data.*

![A capture's detail panel on the TONE3000 page: its pictures, creator, license, counts and models, with a Download button](images/tone3000-detail.png)

*Click a card for its details and models. A download goes to your IR and NAM library with its creator, license and TONE3000
page beside it, and is checked for the NAM A2 Lite block.*

![Settings, Libraries: the preset library, the IR and NAM library and the TONE3000 card showing that you are signed in](images/settings-tone3000.png)

*Settings > Libraries holds the library folders and the TONE3000 sign-in (the card in this picture).*

The effect pictures and names come from Line 6; see "Third-party material" below.

## Requirements

- **HX Edit** is optional. ToneStrand has a built-in effects list (from HX Edit 3.82). If HX Edit is
  installed and newer, ToneStrand reads effect names, knob names and ranges from its resource files
  at start-up (`Helix.sym`, `*.models`, `HelixControls.json`, ...) instead. If HX Edit is in an
  unusual place, set its folder in Settings.
- A Helix-family pedal on USB, or a paired ToneStrand Box with the pedal plugged into it.
- To build: Rust (stable). See [docs/BUILDING.md](docs/BUILDING.md).
