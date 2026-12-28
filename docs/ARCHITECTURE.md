# Architecture

ToneStrand is a Rust workspace of two crates. `tonestrand-core` (`core/`) holds everything that does not
draw: the pedal link, documents, `.hlx` editing, the effects list. It has no UI dependency (the compiler
enforces it, so the same code can serve an Android app). The app crate (root, `src/`) is the egui window and
re-exports the core modules at its root, so code there says `crate::session`, `crate::devpreset` and so on.
The app is one binary built on eframe/egui (immediate-mode UI, OpenGL via glow).
The window runs on the main thread; all talk with the pedal happens on one background
thread. Everything else is plain data structures edited in place every frame.

```
            ┌───────────────────────── main thread (egui) ─────────────────────────┐
            │ window/    App: tabs of Doc { kind: Hlx(json) | Device(DevicePreset) }│
            │   ├─ editors/     chain + block panel + controllers (per Doc kind)    │
            │   ├─ chain/       signal-path diagram (cells, hits, line menu)        │
            │   ├─ controllers.rs   (.hlx and Command Center drawing)             │
            │   │             (.hlx editing itself: core/ hlx, snapshots, units)  │
            │   ├─ library.rs / folders.rs / tonelib.rs        (files on disk)      │
            │   └─ theme.rs / icons.rs / modelinfo.rs / realnames.rs (look, data)   │
            └───────────────▲──────────────────────────────┬──────────────────────┘
                     Event  │  (mpsc)                 Cmd  │
            ┌───────────────┴──────────────────────────────▼──────────────────────┐
            │ device.rs   background thread: owns the Session, runs one Cmd at a   │
            │             time, idles/keeps the link alive, reports Events          │
            │   session.rs  channels, requests/replies, acks, notifications         │
            │   proto.rs    frames, channel headers, opcodes, keys                  │
            │   msgpack.rs  format-preserving MessagePack                           │
            │   wire.rs     UsbWire (nusb bulk endpoints) | BoxWire (WebSocket)     │
            └─────────────────────────────────────────────────────────────────────┘
```

## Modules

| File | Role |
|---|---|
| `main.rs` | Entry point: window options, `--screenshot`; hands command-line tools to `cli/`. |
| `inspect.rs`, `core/src/offline.rs` | Test builds only (`--features inspect`): `inspect.rs` opens egui's inspection port on 127.0.0.1 so an assistant can click through the window; `offline.rs` is the switch that stops every pedal and Box connection and settings write in that run (see INSPECTION.md). |
| `cli/` | The command-line tools (`--help` lists them; see BUILDING.md). `mod.rs` (flag list, help text, dispatch, shared helpers), `checks.rs` (offline checks and listings), `convert.rs` (conversion and export to files), `command_center.rs`, `connect.rs` (probe, find boxes, proxy, dump the loaded preset), `write.rs` (lab tools that write to the pedal). |
| `window/llm.rs`, `window/llm_settings.rs`, `cli/mcp.rs` | The assistant in the app: `poll_llm` answers what it asked, applies edits through the editor's own `Cmd`s, keeps each edit with its undo (`Batch`), and shows the card and strip; `--mcp` is the stdio MCP server that forwards calls to the window. |
| `window/` | `App` (`mod.rs`: tabs, the layout, dialogs, saving/loading, undo/redo) and one file per part: `bars.rs` (top bars, status bar with the Activity menu and problem reports, left panel, the first-connection notice), `connection/` (`link.rs`: polling the device thread, connect and reconnect; `events.rs`: device thread events; `devices.rs`: the Connect card and pairing; `pedal_card.rs`, `slot_drop.rs`, `prompt.rs`: the preset list, its copy/swap/move dialog and the connect prompt), `refresh.rs` (`RefreshGuard`: of several edits sent in a row only the newest copy of the live preset from the pedal is shown), `library_page.rs`, `irs.rs`, `settings.rs`, `tests_page.rs`. Pages (Editor, Library, IRs, Settings, hidden Tests), dialogs, the Studio layout, connection handling, saving/loading, undo/redo. Layout: `state.rs` (App and its state types), `init.rs` (start-up; `App::bare` is the state with nothing loaded or started, which `App::new` fills in and the `on_event` tests use as it is), `doc.rs` (`Doc`, `DocKind`) and `docs.rs` (opening, saving, closing, undo, unit change), `doc_bar.rs` (tab strip, preset bar), `dock.rs` (Studio layout, editor area), `cards.rs` (central area cards), `dialogs.rs`, `drop.rs` (dropped files), `picker_glue.rs` (a pick applied to a document), `shortcuts.rs`, `storage.rs` (library, backup and tone folders; `scan_library` reads the library on a background thread and `poll_scan` takes the newest result), `screenshot.rs`, `helpers.rs`, `picks.rs` (what a file dialog's answer is for), `echo.rs` (the pedal's echo of what was just sent), `backups.rs` and `restore_all.rs` (restoring one preset or the whole pedal), `compare_window.rs`, `update.rs` (the newer-version notice and its settings); `mod.rs` keeps the root types and `update`. |
| `editors/` | The editor for both document kinds (`mod.rs`: shared widgets and the effect picker; `device.rs`: pedal documents and their controllers card; `hlx_file.rs`: `.hlx`; `studio.rs`: Studio top-bar strips): chain per path, block panel (every block panel body is `BODY_H` tall: a photo tile, a divider and the knobs; an amp with a cab is two such sections with a line between; inputs and outputs have a jack picture and their own header tile), value widgets (knobs, typed values, IR/NAM slot pickers), effect picker window, controllers card for pedal documents, Studio top-bar strips (snapshot chips, BPM, path meters). Layout: `mod.rs` (the part switch, notes, Focus flags, `SlotDrag`), `picker.rs` (effect picker: `Fit`, `PickerState`, window and panel), `widgets.rs` (knobs, switches, value widgets, capture picker), `io.rs` (input/output panels), `panel_layout.rs` (block header, body sections, cab menu, knob grid), `chips.rs` (chip strip, footswitch strip); `device/` and `hlx_file/` hold the chain strip, hit handling and block panel of each editor (`paths.rs`, `panels.rs`, `block.rs`); `shared.rs` holds what both editors need that does not depend on the document model, as plain functions over positions, columns and routes and with tests: the lane partition and split/merge columns (`partition`, `columns`, `attach_for`), the nearest free place for a gap menu and its notes (`nearest_free`, `no_free_place_note`, `gap_request`), path 1 feeding path 2 (`Feeds`, `terminals`, `path_title`), the split/merge position stepper and `knobs_per_row`; what still reads a document (the `on_hit` handlers, the block panels' title row, footswitch row and side column, the chain's `Chain` fields) stays in each editor; the other files are as above. |
| `chain/` | The diagram: `Chain { main, lower, split, merge, selected, ... }` → `show()` returns `Vec<Hit>` (click, drop, toggle, gap menu actions...). Draws effect boxes, loop markers for sends/returns, IN/OUT terminals with their routes (lane B's own OUT when the lanes don't merge), split/merge dots, keyboard shortcuts; `show_ends` + `draw_feed` draw path 1 flowing into path 2. Files: `mod.rs` (types, `show` and the drawing order), `geometry.rs` (sizes, columns and the lines), `block.rs` (effect boxes, loop markers, name sizes), `cells.rs` (cells of both lanes, drag and drop, right-click menu, return warnings), `line_controls.rs` (gap menus, the "+" after lane B, split and merge dots), `terminals.rs` (IN/OUT, `draw_feed`), `keys.rs` (keyboard), `jacks.rs` (`loop_jacks` jack hints, with its test). |
| `controllers.rs` | Controllers panel for `.hlx` (footswitches, expression, snapshots, MIDI, Command Center), and the Command Center grid and editor for pedal documents (`device_slots` per unit, `device_command_center`, `hlx_arg_keys`). |
| `core/src/snapshots.rs` | `.hlx` snapshots (select, add, copy/paste, delete) and controller assignments; unit `Family` table (snapshot counts, footswitches, paths, FX loops, slot limits). |
| `core/src/hlx/` | `.hlx` JSON helpers. `mod.rs`: reading the file (name, tempo, blocks, model names) and the re-exports; `blocks.rs`: placing, moving, removing and restoring blocks; `splits.rs`: finding, adding, removing and changing a split and merge; `lanes.rs`: the lower lane's length, fitting and widening it; `routing.rs`: whether a path is split and merged, inputs and outputs; `documents.rs`: blank presets per unit, a second path, closing columns for a smaller unit; tests in `*_tests.rs`. |
| `core/src/units.rs` | Converting a `.hlx` to another unit with a report of everything that doesn't fit. |
| `core/src/devpreset_to_hlx.rs` | `DevicePreset::to_hlx`: a pedal document as a `.hlx` (the reverse of `from_hlx`), with a round-trip test over real presets; `guess_device` finds the unit a document came from. |
| `core/src/devpreset.rs` | `DevicePreset`: the pedal's own document (parse/encode byte-for-byte), slots, values, snapshots, showing another snapshot of a document that isn't on the pedal (`show_snapshot`), putting a knob on snapshots (`put_on_snapshots`), controllers, footswitches, split/merge attach, Command Center (commands, Momentary, per-snapshot values, footswitch records), `.hlx` → pedal conversion (including Command Center). Split into `devpreset/`: `commands.rs` (Command Center), `controllers.rs`, `from_hlx.rs`, `snapshots.rs`, `tests.rs`; `devpreset.rs` keeps `DevicePreset`, the keys and the parsing. |
| `core/src/hxtra.rs` | HXtra's snapshots 4-6 on the HX Stomp (tone key `0x64`, `HX6B`): a read-only reader with tests; nothing writes it (see docs/HXTRA.md). |
| `core/src/catalog/` | The effects list: model numbers ↔ symbols, names, categories, colours, parameters with display formatting, DSP loads, picker groups. `mod.rs` reads it from HX Edit's installed files or from the built-in pack; `load_best` picks HX Edit's when found and not older (by symbol count), else the built-in one (`CatalogSource` says which). `pack.rs` is the pack format (gzip JSON). `catalogs/<HX Edit version>/` holds the committed packs, made with `--export-catalog <res> <catalogs> <version>`; `core/build.rs` embeds the newest (by `catalog/version.rs`, shared with the build script). Known limit: "newer" is judged only by the number of models, because HX Edit's files carry no version; an HX Edit update that only changes knobs or ranges, with no new model, is not seen as newer (HX Edit wins a tie, so an installed copy of that update is still used). Files: `mod.rs` (types, loading, lookups), `controls.rs` (control display types, building parameters), `display.rs` (showing, stepping and parsing values), `facts.rs` (DSP cost, mic and trails facts), `tests.rs`. |
| `core/src/cmdslots.rs` | Command Center data without drawing: per-unit slot tables and field order (`controllers.rs` keeps the drawing and re-exports it). |
| `core/src/device.rs` | The pedal thread: `Cmd` (UI → thread) and `Event` (thread → UI); heartbeat, recovery after failures, IR kind sorting; `slot_op` copies, moves and swaps preset slots (backup first, read-back check, tested in `fakepedal.rs`); `change_command_center` (the pedal's own Command Center requests, read back and checked, falling back to writing the edit buffer). Split into `device/`: `cmd.rs` (`Cmd`, `Event`, `Target`), `run.rs` (the thread loop), `link.rs` (`Link`, `connect`), `backup.rs` (slot, IR and setlist backups), `retention.rs` (clearing out old automatic backups and self-test runs; keeps anything in doubt), `slots.rs` (`slot_op`), `command_center.rs`, `coalesce.rs` (merging queued knob edits), `live.rs` (reading the live preset), `notes.rs` (messages from the pedal), `follow.rs` (following changes made on the unit), `exec_preset.rs`, `exec_live.rs`, `exec_controls.rs`, `exec_ir.rs` and `exec_backup.rs` (running each group of `Cmd`s), `refusal.rs`; `device.rs` only declares and re-exports them. |
| `core/src/session.rs` | One conversation with the pedal over any `Wire`: handshake, services, chunked sends, acks, request/reply matching, high-level operations (presets, slots, live edits, IRs, controllers). Split into `session/`: `transport.rs` (frames, acks, `request`), `preset.rs` (presets, slots, blocks, snapshots), `live.rs` (Command Center live), `controllers.rs`, `ir.rs`, `names.rs` (name limits and cleaning); `session.rs` keeps `Session`, `SessionError` and the constants. |
| `core/src/proto.rs` | Frame and channel header encoding, opcode and key constants, slot labels. |
| `core/src/msgpack.rs` | MessagePack codec that remembers each value's original format byte so documents re-encode identically. |
| `core/src/wire.rs` | `Wire` trait; `UsbWire` (Line 6 vendor 0x0e41, bulk 0x01/0x81) and `BoxWire` (ToneStrand Box `ws://<box>/raw`). |
| `core/src/boxes.rs` | ToneStrand Box discovery (mDNS plus a repeated `.local` lookup that finds a box at a new address; for a paired box the window asks before using it), pairing, relay status (incl. direct mode), relay mode, settings file (`Settings`). `boxes/settings.rs` holds `Settings`, its defaults and loading. |
| `core/src/backup.rs` | Reading HX Edit `.hxb` backups and `.hls` setlists. |
| `core/src/irs.rs` | WAV ↔ pedal IR (2,048 float32 samples at 48 kHz); NAM capture detection. |
| `core/src/nam.rs` | NAM A2 Lite support: block knob mapping and the `.nam` → IR converter. |
| `core/src/files.rs` | Safe writes: `write_atomic` (temp file + rename) and `unique_path` / `copy_into` (never replace an existing file). |
| `library.rs`, `folders.rs`, `tonelib.rs` | Preset library and IR/NAM library as real folders on disk; the library also keeps tags (`tags.rs`: `.tonestrand-tags-v2.json`, by path in the library; the old by-name `.tonestrand-tags.json` is read once and left alone) and searches names, effects, snapshot names and tags. |
| `core/src/support.rs` | What has been tried on which unit (only the HX Stomp so far): shown the first time a unit connects and put in problem reports; the report folder's date stamp. |
| `core/src/cmdtool.rs` | The Command Center command-line tools' logic (`--commands`, `--cc-compare`). |
| `updates.rs`, `sha256.rs` | Asking GitHub for a newer release and, on Windows, downloading its installer, which runs only if it matches the published SHA-256. |
| `boxproxy.rs` | `--box-proxy`: a logging pass-through to a ToneStrand Box, to see what another editor sends the pedal. |
| `core/src/fakepedal.rs` | Tests only: a fake pedal behind `Wire` for testing `Session` without hardware. |
| `core/src/selftest.rs` | Hidden Tests page: backs up, exercises every operation on one preset slot and one IR slot, restores, verifies; stops immediately if the link drops. |
| `theme.rs` | Palette, accent colour (picked in Settings), cards, pills, help (?) icons, logos. Split into `theme/`: `palette.rs` (colours, accent, `apply`), `touch.rs` (long-press rows, keyboard focus ring), `widgets.rs` (cards, pills, help icon, search box); `theme.rs` keeps the logos. |
| `icons.rs` | Effect-type icons cut from `assets/block Images/Blocks_stadium.png` (category line icons and per-kind tiles; the dark edge of each tile is un-mixed so it does not show as a band on a coloured block). `kind_label` names an amp carrying its cab "Amp+Cab" (a cab carrying a second cab "Dual Cab"); `paint_model` draws Amp+Cab as the amp tile with a small cab tile on its corner. |
| `modelinfo.rs` | Effect photos and descriptions (`assets/models`, Line 6 material from its firmware release notes; see README). For an amp + cab or dual cab, `photo_tile()` draws one photo at a fixed size (the amp's, and the cab's in its own section); `about()` gives the description for the help pop-up. |
| `core/src/ears/` | Measuring a recording of the pedal (loudness, third-octave curve, test sweep and response); no sound card. `src/audio.rs` is the `cpal` side. See docs/EARS.md. |
| `core/src/llmbridge/` | The AI assistant's rules, with no drawing: `protocol.rs` (the closed tool list, `parse_call`, the instructions MCP sends), `knowledge.rs` (effect search and description, `data/tone_guide.md`), `limits.rs` (caps and rate limit), `engine.rs` (`plan` checks an edit on a copy and returns the changes, the diff, the reasons a click is needed and the undo; `apply`; `draft`; `preset_json`), `channel.rs` (the loopback server with a key file, and the client `--mcp` uses), `settings.rs` (the choices and the rig), `audit.rs`. See docs/LLM_BRIDGE.md. |
| `core/src/realnames.rs` | Optional real-gear names for effects. |
| `core/src/focus.rs` | Focus mode's data and maths, no drawing: the five tones of each model (`FocusModel`), `weights` (the blend on the plane), `evaluate` (the value of every parameter at a point), `locate` (where on the pad a block's current values sit, with `GHOST_MAX_ERROR`), the resolver from Helix Stadium Native's folder to the pedal's symbols and value indices (`FocusSet::resolve`, constant parameters left out), and the pack (gzip JSON, `to_pack` / `from_pack`). The built-in pack in `focus/<version>/` is embedded by `core/build.rs` (the newest version is used). |
| `editors/focus_pad/` | The Focus pad of a block, pedal preset or `.hlx` (through `PadTarget`): the photo as background, the five tones, the puck or a ghost ring, Centre / Revert / Undo / Redo, the pad's own history for the live preset (kept per snapshot), putting the knobs it moves on snapshots (pedal documents), paced live sending, the on/off choice per effect (kept in the settings), and the knob-grid order and dots. Split by topic: `widget.rs` (one frame of the pad), `paint.rs` (drawing), `geometry.rs` (sizes, position and (x, y), snapping), `input.rs` (gestures and the flags for the window's undo), `values.rs` (stored values and writing them), `send.rs` (flush pacing), `state.rs` (pad memory, ids, the pad's undo stack, `knob_order`, puck rules), `target.rs` (`PadTarget`, `DeviceTarget`), `choices.rs` (tones per model, on/off). The pure helpers are tested in `tests.rs`. |

## Data model

- `App.docs: Vec<Doc>` is the list of open tabs; `App.active` the shown one.
- `Doc.kind`:
  - `DocKind::Hlx { json }`: a `.hlx` file kept as `serde_json::Value` (order preserved) and
    edited in place by `hlx/`, `snapshots.rs`, `units.rs`.
  - `DocKind::Device { preset: DevicePreset, origin }`: the pedal's own document.
    `origin` is `Live { setlist, index }` (the loaded preset: edits are also sent to the pedal as
    they happen), `Slot { .. }` (read from a slot, written back on request) or `File`.
- Undo/redo: `track_history(i, before, history)` compares the document before and after each
  frame's edits and pushes snapshots (merged when edits come within 700 ms), except that a Focus pad gesture (`editors::focus_gesture_*`) is always one step however long it lasts. Live documents
  have no undo (their changes are already on the pedal).
- `Doc.selected`: the selected block. For pedal documents it is the index in
  `DevicePreset::slots()`; for `.hlx` it is the index in the editor's block list, or codes
  `10_000+path` (input), `20_000+path` (output), `30_000+path` (lane B's own output, when the lanes don't merge), `40_000+path` (split), `50_000+path` (merge).

## Editing flow

1. `window/mod.rs` draws a tab and calls `editors::hlx_editor` or `editors::device_editor`.
2. The editor builds `chain::Chain` per path and calls `show()`; the returned `Hit`s are
   applied to the document (moves, toggles, picker requests, split/merge changes).
3. On a live pedal document each change also pushes a `Cmd` (`SetParam`, `SetEnabled`,
   `MoveBlock`, `MoveSplit`/`MoveJoin`, `AssignController`, ...). The window sends them to the
   device thread after the frame. `SnapshotKnobs` (Focus) assigns several knobs to snapshots
   before their new values; the window has already made the same change to its copy, so no fresh
   copy is read back.
4. The device thread runs commands one by one (Command Center edits use the pedal's own requests and are checked by reading back); after structural changes it re-reads the live
   preset and sends `Event::Document`, which replaces the live tab's document. When several such edits are sent in a row, `window/refresh.rs` shows only the newest copy.
5. The effect picker (`editors::picker_window`) is a separate window; its pick comes back to
   `App::apply_pick`, which places the model in the document (and sends `SetModel` live) and
   records the step for undo. A different model loses the old one's knob assignments
   (`drop_knob_controllers`); the bypass assignment stays.
6. The pinned list (`window/pinned.rs`) is the same list (`editors::picker_panel`) in a side panel,
   drawn before the chain so that it takes Up and Down first when it was clicked last. It keeps the
   document as it was before the first swap in a block; "Back to ..." copies that block back
   (`restore_block`; live, `Cmd::RestoreBlock` puts it into a freshly read edit buffer and writes that).

### Editor parts

`editors::set_part(p)` makes an editor draw only part of itself:
`0` everything (the reset state), `1` chain only, `2` selected block's panel only,
`3` controllers only (window-side). The layout (`App::studio_central`) draws the chain
in a top panel sized to its measured height and the block/controllers panel below it, filling
the rest.

### The chain

- Main lane cells are positions; the lower lane exists when the path is really split
  (`hlx::split_active`, `DevicePreset::split_active`). Pedal documents draw the lower lane
  packed (effects in order, then one free place), because the pedal keeps them in numbered
  slots with gaps.
- Clicking the line between two places opens a menu: split here / move split / move merge /
  add an effect / add an FX loop, send or return. Sends, returns and FX loops are drawn as a
  loop marker above the line instead of an effect box (they still take a slot on the pedal).
- Block width follows the available width (`Chain.width`).

## The device thread

`device::connect(target, repaint)` spawns the thread and returns `Link { tx: Sender<Cmd>,
rx: Receiver<Event> }`. The loop:

- Waits up to 40 ms for a `Cmd`; when one arrives it takes everything already waiting and drops each `SetParam` that a later `SetParam` for the same knob replaces (`coalesce_set_params`: nothing is dropped across another command for the same block or a command naming no block), then does the queue in order. A fast drag of the Focus pad sends about nine knobs every 50 ms, each a round trip to the pedal, so the pedal would otherwise keep catching up after the pointer stopped. A failed `SetParam` or `SetHidden` says which block and parameter.
- When no command arrives, calls `Session::idle` (reads, acks, collects
  notifications, keeps the Box link alive) and follows preset changes made on the pedal.
- Every 15 s of inactivity asks for the preset info (heartbeat). If that fails it re-opens the
  loaded preset; if that fails too it reports `Disconnected`.
- After any failed command it re-opens the loaded preset so the next live edit has a fresh link.
- Writes (slots, IRs) wait 750 ms after the reply so flash commits never stack.

## Look and feel

- One look: a mockup-style top bar, flat effect boxes with icons, a docked block panel and
  round IN/OUT terminals. (Function names with `studio` in them date from when there was also
  a "Classic" look, which has been removed.) `theme::bg()/panel()/card_bg()/card_hi()/line()` are the
  palette, with a dark and a light set (`theme::set_light`, chosen in Settings; `TONESTRAND_THEME=light` for
  one run); `theme::accent()` is the accent colour chosen in Settings.
- egui's default fonts lack some symbols (`●`, `→`, `▾`, `↶`); they render as squares. Paint
  dots/arrows with the painter, or use plain text.
- Tips go behind `theme::help(ui, text)` (a "?" icon), not as visible small text.
- Block types: an amp with its built-in cab shows as **Amp+Cab** (label and icon), a cab with
  a second cab as **Dual Cab**; use `icons::kind_label(category, has_paired_model)` wherever a
  block's type is shown, and `icons::paint_model` / `icons::show_model` to draw its icon.

## Settings and persistence

`boxes::Settings` is serialised to `<config dir>/ToneStrand/settings.json`: box pairings and
tokens, library folders, HX Edit folder, unit, look, accent, real names, NAM options, UI scale,
confirmations. `Settings` has a struct-level `#[serde(default)]`: give a new field its value in `impl Default for Settings`, so older files still load.

## Testing

- `cargo test`: unit tests per module (codec, document round trip, `.hlx` operations,
  snapshots, conversion, NAM converter against reference files, icons).
- Hardware: the hidden Tests page (Ctrl+Shift+T) runs the self-test against a real pedal.
- UI: `--screenshot` (see BUILDING.md).

## The DSP estimate

The DSP meter and the effect picker add up HX Edit's own `load` figures for the blocks of a path (`Catalog::dsp_cost`; a cab
riding with an amp counts too, split and merge do not) and divide by `catalog::DSP_BUDGET`, 75 units per path on every unit.
75 is the real ceiling: a user found HX Edit refusing presets above it, Ben Vesco's published Helix DSP allocation tables are HX
Edit's load divided by 75, and the owner's 126 HX Stomp presets all stay at or below 74.90. (It used to be 80, from one preset whose
IR block was counted at its old cost.)

IR blocks (`HD2_ImpulseResponse1024`, `HD2_ImpulseResponse2048`) carry a second figure in HX Edit's `fixed.models`, `load_320`
(2.50, against `load` 7 or 13): their cost on firmware 3.20 and later. `ModelInfo::load_320` keeps it and `dsp_cost` uses it when
present. This is read from HX Edit's file, not measured on a pedal.

The picker (`editors::pick_fit`) greys out a choice that would take the path over 100% (a replacement counts what the old block
frees), shows 95-100% in orange as "may not fit", and allows one Poly effect per path (`Catalog::is_poly`, by HX Edit's name
"Poly ...", since its files carry no flag). When the pedal still refuses, `Session` remembers the code, the device thread sends
`Event::Refused` with what was asked (`device::RefusedAction`), and the window shows `device::refusal_message` over the block panel.
