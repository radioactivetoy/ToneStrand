# The AI assistant (MCP)

ToneStrand can work with an AI app such as Claude through MCP: the AI looks up effects, builds presets and edits the
preset you are working on, and you stay in charge. It is **off until you switch it on** (Settings > Assistant).

![Settings > Assistant](images/assistant-settings.png)

## Using it

1. Settings > Assistant: switch it on. Under **What the assistant may do**, each ability has its own level: **Off**, **Ask each
   time** or **Allowed** (abilities that cannot honour all three offer fewer). With "Edit the preset loaded on the pedal" Off
   the assistant makes drafts (copies in a new tab that never reach the pedal); Ask each time or Allowed changes the pedal's
   loaded preset, its edit buffer. Stronger abilities (saving to slots, `.hlx` files, controllers) are added one at a time,
   each starting Off, so an update never lets your assistant do more than you chose. The assistant cannot see or change
   these choices.
2. Copy the snippet into your AI app's MCP settings. It runs `tonestrand --mcp`, which passes calls to the open window
   over a local connection (this computer only).
3. Optional: fill in **Your rig**: your guitars (name, pickups, tuning; mark the one you are playing now), what you play
   through and your taste, and tick "Tell the assistant about my rig". The assistant builds for the guitar you are
   playing and can say when another of your guitars would suit a song better. You can switch the guitar from the strip
   while it works. The same preset sounds very different through headphones and a guitar amp.
4. Ask: "add an ambient math-rock reverb", "make a David Gilmour Comfortably Numb preset", "add pick attack".

The AI does its own research on the web (gear, songs, articles, forums). ToneStrand never goes online for it.

## What it can do

| Tool | Does |
|---|---|
| `get_rig`, `get_tone_guide` | Your rig (if shared); block order, typical settings, fixes for "muddy" or "harsh", pick attack, ambient and math-rock textures. |
| `search_effects`, `describe_effect` | The unit's effects by name, real gear (from the effects list), category or purpose; description, notable players, DSP cost, every knob with its range, default and choices. |
| `get_loaded_preset` | The preset being edited: slots, effects, knobs, footswitches, snapshots, DSP per path, limits, and `signal_flow_per_path`: the order of the blocks and, on a split path, which blocks are before the split, on the upper and lower lane and after the merge (so it can tell whether an amp on the parallel lane reaches a cab). An edit that places, removes or moves a block on a split path repeats this in its notes. Names and numbers only: no file paths or notes. |
| `edit_preset` | One whole change: add, replace, remove, set a knob, bypass, move (swap), footswitch, rename a snapshot; in drafts also per-snapshot on/off and knob values. All steps are checked together; if one is wrong nothing is applied. Optional `sources` say which settings come from an article or forum and which are guesses. |
| `add_block`, `replace_block`, `remove_block`, `set_param`, `set_bypass` | Shortcuts for a one-step edit. |
| `create_draft` | A whole new preset in a new tab (footswitches, snapshot names, per-snapshot settings). |

There is no tool for raw pedal access, files, deleting presets, IR or NAM blocks, sends and returns, the
looper, or TONE3000 (and so none for its sign-in).

## Safety

- **Your presets.** In drafts mode the first edit copies the open preset to a new tab; your own preset is never changed.
  Live edits go to the edit buffer only. Live editing alone never saves to a slot. Writing to a slot is a separate ability (`save_to_slot`, below), off until you allow it, which makes the
  usual backup first.
- **Your ears and gear.** Lowering is free. Raising a level-like knob (level, master, volume, gain, drive, mix, feedback,
  output, boost) past 80% of its range, or by more than 30% of its range at once, needs your click, **even with "Ask me
  before each change" off**. These caps are placeholders from the knob ranges, not measured on a pedal. On top of them, live raises are checked against the last loudness measured (`listen_to_pedal` played, same preset and snapshot, under 10 minutes old, plus what the assistant has raised since): a raise asks when the sound is already more than 3 dB over the player's loudest reference or peaks above -1 dBFS, or a raise in dB would take it there; with no recent measurement, more than 6 dB in one change asks. A measurement only ever adds asks (`llmbridge/limits.rs`). Every effect and
  value is checked against the effects list and the unit (ranges, block count, DSP, one Poly effect per path) before
  anything is sent, and the result must be a valid pedal document (`encode_checked`).
- **Your approval.** With "Ask me before each change" on (the default) every change shows a card of what will happen and
  waits; the first live edit of a session also asks to allow live editing. A card left unanswered for 2.5 minutes is
  declined. Cards are re-checked against the preset when you click: if it changed meanwhile nothing is applied.
- **Undo.** Every applied edit is kept with the changes that undo it. The strip at the bottom right shows the assistant is
  on and has **Hear before / Hear after** (flip the newest edit, since the assistant cannot hear), **Undo all** and
  **Stop** (switches it off at once; waiting asks are declined).
- **Credentials and privacy.** The connection listens on 127.0.0.1 only and needs a random key kept in a file in your
  own config folder (`llm-bridge.json`, removed when the assistant is switched off or ToneStrand closes). The tool
  list is closed; anything else is refused before the app sees it. The assistant sees names, numbers and knob values,
  and your rig only if you share it. What it reads goes to its provider: use a local model if that matters. Text in
  presets and effect notes is data, never an instruction: only your click approves anything.
- **Log.** Every call, and each of your own answers (approve, decline, undo), is written to `assistant-log.txt` in your config folder and listed in Settings > Assistant > Assistant log, which keeps earlier sessions and can be cleared. **Undo all** first checks (by a fingerprint of effects, settings, snapshot names and per-snapshot values) whether you changed the preset after the assistant's last edit, and asks before taking your changes with it.

## Known gaps

- Drafts start from a pedal preset (the loaded one, or an open pedal preset or backup). With no pedal preset open the
  assistant is told to open one; `.hlx` files are not edited by it yet.
- Per-snapshot on/off and knob values work in drafts only; on the live preset they are refused. Live snapshot and
  footswitch editing beyond rename and footswitch assignment is not done.
- The effect names are the pedal's (and the real gear from the effects list); `search_effects` ranks by words, it is not
  a fuzzy search.
- Tried on one HX Stomp on Windows with Claude Desktop (December 2026); nothing else. The caps (80% of a range, 30% per
  step) are not measured on real sound. Say what you tried when you report a problem. The plain-language guide is
  [ASSISTANT.md](ASSISTANT.md).
- Code: `core/src/llmbridge/` (rules, engine, channel), `src/cli/mcp.rs` (`--mcp`), `src/window/llm.rs` and
  `llm_settings.rs` (app side). Design: `docs/archive/superpowers/specs/2026-12-22-llm-mcp-bridge-design.md`.

## Tempo and what a draft copies

A draft starts from the open preset's layout, so it used to inherit that preset's tempo. Now `get_loaded_preset` shows `tempo_bpm`, `create_draft` takes `tempo_bpm` (20 to 250; without it the draft starts at 120), and the reply lists what was still copied from the open preset (Command Center commands, snapshot names not renamed, input impedance and pad settings).

An open draft's tempo can be changed with the `tempo` step of `edit_preset` (drafts only: the pedal has no live tempo command in ToneStrand, so on the live preset it is refused).

## Still not possible

- **A draft with nothing to start from.** With no pedal preset open, `create_draft` starts from a read-only copy of a saved pedal preset (newest backup, then the library) and says which one in its notes; the file is never changed. With none saved either it asks you to open a pedal preset.
- **Per-snapshot changes on the live preset.** There is no live command for them; they work in drafts.

## "Add to ..." buttons (Settings > Assistant)

One click writes ToneStrand's MCP entry into an installed AI app's own config file. Each button acts only on a click, copies the old file aside first (`<file>.tonestrand-backup-<time>`), keeps everything already in the file, adds or refreshes only the `tonestrand` entry, and leaves a file it cannot parse untouched (it says why). Restart the app afterwards.

| App | File | Notes |
| --- | --- | --- |
| Claude Desktop | `claude_desktop_config.json` in the `Claude` config folder; for the Microsoft Store build `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude\` | `mcpServers`. Both copies are set up when both exist. |
| Google Antigravity | `~/.gemini/config/mcp_config.json` | `mcpServers` |
| OpenAI Codex, and the ChatGPT desktop app | `~/.codex/config.toml` | `[mcp_servers.tonestrand]`. OpenAI's docs say the Codex CLI, IDE extension and ChatGPT desktop app share this file. Comments and other entries are kept. |

The button is greyed out when the app's folder is not found. Other apps can use the copyable snippet below the buttons. Locations come from each vendor's documentation as of December 2026; they have moved before, so a button that finds nothing means "not found where the docs say", not "not installed".

## Optional extras (off by default)

Both are switches in Settings > Assistant.

- **Read my saved presets.** `list_saved_presets` and `read_saved_preset` let the assistant learn from the player's own sounds ("a lead like my Pneuma one"). They read the pedal presets saved in the library and backups, return the same names and values as `get_loaded_preset`, never file paths, and change nothing. Switched off, they answer that the player has not allowed it.
- **Remember my taste.** `remember_taste` keeps one short note (up to 200 characters, 20 notes, oldest dropped) in the player's settings, where each note can be edited or removed. `get_rig` returns the notes next time. The notes are the player's data and are described to the assistant as such.

TONE3000 captures for the assistant are not part of this: see the notes in the pull request.

## TONE3000 captures (off by default)

Switch: "My pedal runs NAM captures: let the assistant look for them on TONE3000" (Settings > Assistant). It is a switch of its own, not the HXtra one: HXtra's firmware adds snapshots 4-6, while captures run on the NAM Lite block of the separate NAM firmware HXtra is forked from.

- `search_captures` searches TONE3000 with the player's own sign-in (Settings > Libraries), which the assistant never sees. It returns title, gear, makes, tags, creator, license, downloads and the tone3000.com link; the creators' description is cut to 200 characters and marked as data.
- `suggest_capture` opens ToneStrand's TONE3000 page with a search for that title. The player picks the capture and presses Download; nothing is downloaded or written to the pedal for the assistant, and placing a capture in a preset stays with the player.
- Without the switch or the sign-in both tools answer with what to ask the player.
## Which unit a preset is for

A pedal document only fits the unit it was made for (paths, slots, footswitches and Command Center differ), so `create_draft` starts only from a preset made for the unit ToneStrand is set to (the connected pedal's), taken from an open tab first, then from the backups and library. If the only presets found are for another unit it refuses and says so; it never starts a draft from a layout of another unit. The assistant is told the unit and its limits (`unit_limits` in `get_loaded_preset`, `for_unit` in every `search_effects` answer, `made_for_unit` in the `create_draft` reply). Not tested on real units other than through the mini test catalog.

**Another unit, only when asked.** By default the assistant makes presets for the unit ToneStrand is set to. When the player explicitly asks for another unit, `create_draft` takes `unit` (a unit name); the draft, the effect limits and every later edit then follow that unit, and the draft's "Send to pedal" button is switched off while ToneStrand is set to a different unit. It can start only from a saved pedal preset made for that unit (open, backup or library): ToneStrand has no starting layout of its own, and a `.hlx` file such as the one "New preset" makes cannot be the start because the assistant edits the pedal's own document format. With no such preset it says so and offers the current unit. Presets the player saves from such a draft and sends by hand are not checked yet.

**Every send checks the unit.** Writing a pedal-format preset to a slot (the editor, the library, "Write back" from a backup, "Restore the whole pedal", the command-line tools) already compared the document's paths and slots with the pedal's loaded preset. It now also compares the Command Center size (HX Stomp 13, Stomp XL 16, HX Effects 14, Helix 24), which tells apart units with the same slots, and refuses with both unit names; nothing is written. Restoring a backup made on the same unit is unaffected. When a document has no Command Center the unit can't be told from it and only the slot layout decides; the Helix Floor, LT and Rack share one layout and cannot be told apart.

## Switching snapshots (`select_snapshot`)

For comparing the snapshots of a preset with `listen_to_pedal`, the assistant can switch the pedal's live preset to one of its own snapshots (`snapshot` 1 to N) and back (`back=true`). It uses the same command as the snapshot buttons in the editor (op 88 over the editing connection), so it is a known command; it only selects, and edits or saves nothing.

- Needs a connected pedal with its loaded preset open in ToneStrand. Asks the player once per session ("Allow for this session"); after that a round of switches needs no more clicks. Switching the assistant off ends the permission.
- The pedal confirms: the answer waits (up to 6 s) until the pedal's active snapshot reads back as the requested one, and says if it did not.
- The first switch of a round remembers the snapshot the player was on; `back=true` returns to it, and switching the assistant off returns to it too.
- Warning shown on the card and in the tool text: with the pedal's Snapshot Edits setting on Discard, unsaved changes in the snapshot being left are lost. ToneStrand cannot read that setting, so the warning is always shown.
- Not tried on a pedal here.

## Shared and per-snapshot knobs

`get_loaded_preset` marks every knob when the preset has more than one snapshot: `per_snapshot` (its own value in each snapshot, listed) or `shared` (one value for all snapshots). `controller_assignments` shows how many of the preset's controller assignments are used (snapshot control, footswitches and expression pedals all count; the limit is 64, the same one the editor keeps).

`get_loaded_preset` (and `read_saved_preset`) also has `controllers`: what each expression pedal, footswitch and MIDI CC moves, as the pedal holds it: `source` ("EXP 1", "FS 3", "MIDI CC 11"), the `slot`, `effect` and `knob`, and the range as `from` / `to` (as HX Edit shows them) and `from_value` / `to_value` (as stored, so a range that is not what was asked for can be seen). Knobs on snapshots are not in this list; their own entry says `per_snapshot`. Read only; changes still go through `edit_preset`.

- An edit of a shared knob says in its result that it changes every snapshot. An edit of a knob that already has snapshot control says only the current snapshot changes.
- To make a value differ between snapshots, the instructions tell the assistant to work in a draft and use `snapshot_set` (or `snapshot_params` in `create_draft`): that gives the knob snapshot control and sets its value per snapshot. It is the same step the editor takes when you change a knob "for this snapshot only". Knobs that stay the same are left shared.
- When no assignment is left, or another controller already drives the knob, the edit is refused with the reason (and nothing is changed). A cab's knob cannot be snapshot controlled (it used to attach the amp's knob of the same number by mistake; now it is refused).
- There is no live command for this: the pedal's snapshot control is part of the preset document, so it is draft-only. No command was guessed.

## Levelling snapshots (`plan_snapshot_levels`) and the loudness reference

- **Reference (Settings > Assistant):** a target loudness in LUFS for the player's main rhythm sound (starts at -20, not a standard; Line 6 gives none and players use about -23 to -17), how many dB louder solos sit (starts at 2), and where the number came from. The player types it, or presses "Measure the preset on the pedal": it listens for 10 s to them playing (needs "Let the assistant listen" and the pedal connected) and stores the processed channel's LUFS with the preset and snapshot it came from. The assistant reads it in `get_rig` (`loudness_reference`) and may suggest a change; it cannot change it. Test-signal figures are never compared with it.
- **`plan_snapshot_levels`:** read-only arithmetic. Given each snapshot's measured loudness (one method for all), the reference snapshot, optional offsets in dB and one level knob, it returns how far each snapshot must move and the knob's next value (a probe step the first time; the knob's real effect once earlier tries are passed back; dB knobs use their display). Steps over the level cap are flagged as needing the player's approval.
- **Applying:** a knob that already has per-snapshot values is set live on each snapshot (select_snapshot, set_param: only that snapshot changes). A shared knob needs a draft with `snapshot_set`, which the player sends to the pedal; a draft cannot be measured before that, and no command was guessed to make it so.
- **Does the pedal's volume knob change USB?** No: on one HX Stomp (25 Dec 2026) the VOLUME knob turned down left the USB loudness unchanged (-23.2 and -23.6 LUFS), and the Output block's Level at -60 dB silenced USB too. Earlier, the docs we found did not say. The Line 6 forum says the Stomp's knob controls the main outputs and headphones (Global Settings > Ins/Outs > Volume Controls), and that "USB 1/2 trim" is for audio coming from the computer; neither page speaks of the USB recording. Needs a test on the pedal: record the same phrase at two knob positions and compare.

## Preset check-up (`check_preset`)

Read-only. From the loaded preset: blocks that are off in every snapshot (noted when a footswitch could still turn them on), blocks whose Mix or Level is at the minimum. From measurements the assistant passes back from `listen_to_pedal` (numbers only): clipping or under 1 dB of headroom, a very quiet recording, and a curve that is muddy (200 to 400 Hz over 4 dB above the middle), boomy (100 to 160 Hz over 6 dB), harsh (2.5 to 5 kHz over 3 dB) or fizzy (above 6 kHz less than 12 dB below the middle). Noise needs a recording made while the player is silent (`noise_rms_dbfs`, over -60 dBFS counts as hum or hiss). The curve limits are rules of thumb for a guitar through a cab, not standards; every finding is a suggestion and the assistant asks before changing anything. Not tried on a pedal.

## Variations (`create_variations`)

For "try it with a Plexi and with a JCM": two or three drafts of the same sound, named "Name A", "Name B", "Name C", each changing one decision (stated in `what_differs`) and keeping the rest, including the final level. Each is its own tab, so flipping between them is clicking the tabs; nothing goes to the pedal. Loudness is not matched automatically: a draft cannot be measured before it is on the pedal (no command was guessed to do that), so the assistant tells the player to turn down whichever sounds louder before judging. After the player has loaded them, `plan_snapshot_levels` can level them. A version that cannot be made stops the rest and names the tabs already made.

## Levelling across presets (`select_preset`)

The preset list already loads a preset with a known command (`Cmd::Select`, the double click and "Load on the pedal"); `select_preset` uses only that. `list=true` names the presets of the list on show and the loaded one; `preset=N` loads one; `back=true` returns to the preset the player started on.

- Needs a connected pedal with its loaded preset open. The player approves once per session ("Allow for this session"); the card warns that unsaved changes are lost. Switching the assistant off ends the permission and loads the player's preset again.
- Before every switch ToneStrand checks the loaded preset for changes it can see that are not saved to the slot, and refuses (telling the assistant to ask the player to save or undo) rather than lose them. It cannot see knobs or switches changed on the pedal itself, so the card says to save those on the pedal first. It also refuses during a listening.
- The switch is confirmed from the pedal (the live tab becomes the preset asked for, within 10 s) or reported as not confirmed. It never saves: edits to a loaded preset are the usual approved live edits, and saving to a slot always asks.
- Untested on a pedal.

## The Input block (`set_input`) and slot names

- **Reading:** `get_loaded_preset` has `inputs`: for each path, the Input source by name, the sources this unit allows, whether the guitar is audible with that source (on the HX Stomp only "Main L/R" carries it), and the noise gate (on, threshold in dB, decay in ms).
- **Changing:** `set_input` (or an `input` step in `edit_preset`) sets the source by name and the gate. The source uses the same command as the editor's Source dropdown (`Cmd::SetRoute`, checked on the HX Stomp on 2026-12-24); the gate uses the same `Cmd::SetParam` as the Input panel's gate knobs (not separately checked on a pedal). It follows the usual approval, is one undo step, works in a draft too (no pedal command) and never saves. The answer says when the guitar will be silent (USB 5/6, None, a return...) and the assistant is told to put the source back if it changed it only for a measurement.
- **The test signal does not need it:** on the HX Stomp `listen_to_pedal how=test_signal` switches the Input block to USB 5/6 itself and puts it back; the tool texts and instructions say so.
- **Slot names:** `select_preset` takes the slot as the unit shows it ("01A"; banks A to C on the HX Stomp, 42 banks and 126 presets; A to D, 32 banks and 128 presets, on every other unit, as the Line 6 user guides of the Stomp XL and HX Effects say), the preset's name, or the list position. The list, the approval card and every answer show the slot name with the preset's name. A slot the unit does not have is refused; a name that matches several presets, or only part of one, is not picked: the matching slots go back so the player chooses. The list is the setlist on show.

## Writing to a slot (`save_to_slot`)

Settings > Assistant > "Write presets into pedal slots": **Off** (default: the tool is refused and the assistant tells you what it would have saved where), **Ask each time** (a card shows the slot, what it holds now and what replaces it) or **Allowed** (writes at once; picking it asks you to confirm, because you then see it only in the assistant log).

- `slot` is a slot name as the unit shows it ("03B"); `from` is a draft's name, a saved preset in the library or in Pedal backups (its preset name or its exact file name; a name that fits several is listed and nothing is written), or left out for the preset loaded on the pedal as it is now; a saved file is only read, so this is also how a slot is put back from its own "before overwrite" backup; `name` renames it in the slot (16 plain characters).
- It uses the same command as "Send to pedal" in the editor (`Cmd::WriteSlot`): the slot is backed up first (Pedal backups in the library), the document is checked against the unit's layout, and the write is read back. A preset made for another unit is refused.
- The answer says what the pedal's list shows afterwards; it says so when it could not confirm. Only one write runs at a time, and a card left unanswered for 150 s declines.
- Not tried on a pedal yet.

## `.hlx` files (`list_hlx_files`, `open_hlx`, `save_hlx`)

Settings > Assistant > "Use my .hlx files (library)": **Off** (default), **Ask each time** (confirms every file it writes) or **Allowed**. Reading needs only that it is not Off.

- `list_hlx_files` gives the names of the `.hlx` files in the library (and in "Assistant presets"), never locations.
- `open_hlx` converts one for the unit ToneStrand is set to (`DevicePreset::from_hlx`, as the command line does) and opens it as a draft tab; the reply is `get_loaded_preset`-shaped plus `not_carried_over`. The file is not changed. It needs a preset made for the unit to start from (an open one, or one in the backups or library), as `create_draft` does.
- `save_hlx` writes a draft as a NEW file in the library's `Assistant presets` folder (`DevicePreset::to_hlx`), with a plain file name, and adds a number rather than overwrite. It can write nowhere else. The reply lists what the conversion left out or changed.
- Editing an existing `.hlx` therefore means open it, edit the draft, save a new file; the original stays.
- Not tried with the pedal or HX Edit; the unit tests cover the file handling (names, no overwriting, Off, Ask) but the conversions need HX Edit's files and are covered by the existing conversion tests.

## Expression pedals (`assign_exp`, `unassign_exp` in `edit_preset`)

Settings > Assistant > "Set up expression pedals": **Off** (default: such edits are refused), **Ask each time** (the edit waits for your click even when "ask before each change" is off) or **Allowed**.

- `assign_exp` puts a knob on expression pedal 1 to the unit's count (`Family::exp_count`) with a low and a high end (the knob's own range by default); `unassign_exp` takes it off. It works on the loaded preset (the pedal's own assign and range commands) or in a draft, and the edit is undone like any other.
- A knob that already has a controller (snapshots, footswitch, MIDI or another pedal) is refused, and `unassign_exp` only removes expression assignments. An end past a level-like knob's cap asks at every level.
- MIDI CC controllers are not included yet: the CC number field has not been checked against a pedal.
- Not tried on a pedal.

## One snapshot's own settings on the pedal (`snapshot_on`, `snapshot_set` while live)

Settings > Assistant > "Change one snapshot's own settings on the pedal": **Off** (default: use a draft, which can change any snapshot and never touches the pedal), **Ask each time** or **Allowed**.

- On the loaded preset only the snapshot that is switched on can be changed (the assistant switches with `select_snapshot`, which asks you once and warns about unsaved changes). Nothing here sends a snapshot switch.
- `snapshot_on` sends the block's on/off to the pedal, which keeps it per snapshot. `snapshot_set` sends the knob value, and only for a knob that already has its own value per snapshot (the pedal stores a change into the snapshot that is on); other knobs are refused with "a draft can give it its own value per snapshot". Both are undone like other edits.
- Not tried on a pedal. The tempo is still a draft-only change.

## Trying a draft on the pedal (`audition_preset`)

Settings > Assistant > "Try its drafts on my pedal": **Off** (default), **Ask each time** (a card before each load) or **Allowed**.

- It loads one of the assistant's drafts (an open tab made by `create_draft`, `create_variations` or `open_hlx`) into the pedal's edit buffer, where the loaded preset was (`Cmd::Audition`, the same write the editor uses for live changes; the unit layout is checked first). It never writes to a slot.
- Refused while the loaded preset has unsaved changes ToneStrand can see, and for a draft made for another unit. The card warns that knobs changed on the pedal itself cannot be seen.
- The player's own preset is remembered; `select_preset back=true` (or switching the assistant off) loads it again from its slot.
- Not tried on a pedal, and not covered by the fake pedal's tests.

## Renaming, copying, moving and swapping slots (`change_slots`)

Settings > Assistant > "Rename, copy, move and swap slots": Off or Ask each time, Off by default. There is no level that skips the card: every call shows each slot involved (what it holds now and what it will hold) and waits for the click. It uses the same commands as the Library page (`Cmd::Rename`, `Cmd::SlotOp`): each slot that is replaced or emptied is backed up to Pedal backups first, every written slot is read back, and the assistant is told what the pedal's list shows afterwards. The preset loaded on the pedal is never replaced or emptied (renaming it is allowed); the assistant is told to have the player load another preset themselves (not to load one itself: no slot needs loading to be read). An empty source, two equal slots or a slot outside the unit are refused.

## After an update: restart the AI app

The tool list comes from the `tonestrand --mcp` process the AI app started, not from the open window. An AI app that was
not restarted after an update keeps the old process and so the old tool list: the assistant then says it has no tool for
something that exists. The bridge sends a short fingerprint of its tool list and instructions (`protocol::build_id`)
with every call, and the window answers "close the AI app completely and start a new chat" when it differs. A bridge too
old to send the fingerprint cannot be detected this way; for that case only a restart helps. A running AI app does not
pick up new tools by itself (the bridge does not send `tools/list_changed`, since its list never changes while it runs).

## A block's on/off on a MIDI CC (`on_off_cc` in `edit_preset`)

Settings > Assistant > "Switch blocks on and off from MIDI": **Off** (default: such edits are refused), **Ask each time** (the edit waits for your click even when "ask before each change" is off) or **Allowed**. It is separate from the expression pedal setting.

- `on_off_cc` takes a slot and a MIDI CC number (0 to 127); leaving the number out takes the block off its CC. A block has one CC: a new number replaces the old one, and the same number again is refused. It works in a draft (the pedal document is changed in the copy) and on the loaded preset, and the edit is undone like any other.
- The pedal has no request of its own for this assignment, so on the loaded preset ToneStrand reads the pedal's document, changes that one assignment, writes it to the edit buffer (never to a slot) and reads it back. It reports an error, and says not to save, if the pedal holds anything else than what was asked, or if any other assignment or any knob's snapshot values changed.
- The record is the pedal's own, copied from presets it saved (fields 9 to 12 are written as the pedal writes them; what they mean is not known). The preset needs room for another assignment (limit 64).
- `unassign_cc` (slot, param) takes a knob off the MIDI CC that moves it, with the same level (Settings > Assistant > "Switch blocks on and off from MIDI"). It removes only MIDI assignments of knobs: snapshot, footswitch and expression ones are left, and undo puts the knob back with its number and both ends. Live it uses the same command as taking a knob off an expression pedal. `assign_cc` (slot, param, cc 0 to 127, optional min and max: the knob's own range by default) puts a knob on a MIDI CC, or changes the number and range of a knob already on one. A knob on an expression pedal, a footswitch or snapshots is refused with that reason, never replaced. Live it is one command (`AssignKnobCc`): the pedal is asked to assign the knob, ToneStrand waits until the pedal's own copy shows it, sends the two ends and the number, reads the pedal back and compares (with a short wait and a second try if it still shows other values), and then the window shows the pedal's own copy. The assistant gets its answer only then; if the pedal holds something else the answer is an error that says what it holds. Undo puts back exactly the old number and ends, or takes the knob off again. A level-like end past its cap asks.
- Not in `.hlx` files: this form of assignment in HX Edit's files is not known here.
- Code taken from Brock Henry's `set_block_cc` (https://github.com/entropical/ToneStrand, commit 5b8c11a, GPL-3.0); the access level, the plan step, the card and the undo are ours.
- **Not tried on a pedal.** `docs/HARDWARE-TEST.md` section 11 and the "live edit" step of the hidden Tests page (Ctrl+Shift+T) check it using only the edit buffer.

