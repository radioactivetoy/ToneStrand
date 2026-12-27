# Hardware test

Sections 1 to 5 were run before beta.21 and section 6 before beta.22: all passed on Windows with an HX Stomp via a
Box (2026-12-07). Section 7 passed too. Only the Android and Helix lines are still open. Turn on Settings → Pedal "Write the pedal's own messages to Activity"
so a miss can be sent as a log. Tick each line; note what happened if it did not work.

## 1. Following the unit (HX Stomp, then a Helix if possible)

- [ ] Footswitch on/off shows in the live tab
- [ ] Turn a knob on the unit: the knob moves, also while you are editing in the app
- [ ] Swap an effect on the unit: the tab updates within about 3 s
- [ ] Add a block / remove a block on the unit (Helix: issue #9): the tab updates
- [ ] Move a block on the unit
- [ ] Pick a snapshot on the unit
- [ ] Change the tempo on the unit (Helix sends it as 16, Stomp as 15)
- [ ] Select a block on the unit's screen: the same block is selected in the live tab
- [ ] Edit in the app, then change something on the unit within 2 s: the unit's change still shows
- [ ] Change preset on the unit; pick the same preset again on the unit to drop edits: the tab reloads

## 2. Writing to the pedal

- [ ] Edit a knob / swap an effect in the app: the unit follows
- [ ] Write back, Send to pedal: works, tab is marked saved only after the pedal has it
- [ ] Back up / write on an EMPTY slot (the empty-slot reply is assumed, not confirmed)
- [ ] Restore a backup; full backup of a setlist
- [ ] Try to write a preset made for another unit: refused with a message

## 3. Editor

- [ ] Open a .hlx and a pedal preset; select blocks: Undo stays greyed until you change something
- [ ] Two tabs of the same preset: focus pad edits don't leak between them
- [ ] Effect picker: open it, close the tab behind it, pick: nothing lands on another tab
- [ ] Save As, edit while the dialog is open: the tab stays "changed"
- [ ] Move a block with a footswitch/knob assigned: assignments move with it; remove it: they go

## 4. Tabs, link, library

- [ ] Unplug USB: live tab becomes "(offline)", the app says the link stopped
- [ ] Plug in again: one new live tab, old "(offline)" copy gone (unless it had changes), focus stays on your tab
- [ ] Close the live tab, change something on the unit: it comes back without taking the focus
- [ ] Tags: add tags, restart, they are still there
- [ ] Drop a .nam on a folder: the .nam and its .wav move together

## 5. Other

- [ ] `tonestrand --send-hlx` with a file saved with a BOM
- [ ] Self-test (Ctrl+Shift+T) on a spare slot, if you want it

## 6. After beta.21 (passed, except the Android line)

Library and IRs
- [ ] Library page: "Scanning..." shows briefly and clears; save, delete, move a preset and add a tag: the list updates and the tag stays
- [ ] IRs page (the folder list): "Scanning..." shows and clears; convert a capture: the list updates
- [ ] Change the library folder in Settings: the new folder's presets appear
- [ ] Open / Save As dialogs: the window stays responsive while one is open
- [ ] Box: "Turn relay mode on" works and the button is disabled while it runs

Backups and names
- [ ] Back up a slot or setlist, name a preset with characters Windows can't hold (`A/B: "x"?`) and restore it: the exact name comes back
- [ ] Delete the `.name` file next to a backup: the restore still works, using the file name
- [ ] Move a preset in the library: its `.name` file moves with it

Box and following
- [ ] A slow write over the Box (a full setlist backup or restore) doesn't drop the link
- [ ] Pick a preset in another setlist at the same index as the current one: the live tab follows
- [ ] A paired Box that appears at a new address asks "Use this address?" and nothing is sent until you say yes

Other
- [ ] `tonestrand --send-hlx` with a preset made for another unit: converted, notes printed (use a spare slot)
- [ ] New Stomp preset saved as `.hlx` opens in Stadium (done) and in HX Edit
- [ ] Android: the debug APK installs; saving over an existing file keeps the old file if it fails (tablet needed)

## 7. After the file splits and the live rename (passed 2026-12-07, HX Stomp)

The code only moved, so these are quick checks that nothing came loose.

- [ ] Connect; knobs, footswitches, a snapshot and a block swap on the unit show in the live tab
- [ ] Unplug and plug in again: "(offline)", then one new live tab
- [ ] Click a preset in the pedal list; drag one onto another slot and cancel
- [ ] Focus pad: drag the puck, pick a tone, Undo
- [ ] Chain: select, drag a block, add from the line, move a split or merge dot, arrow keys and Delete (then Undo)
- [ ] Leave "Rename preset" open on a pedal slot and unplug: the question closes
- [ ] Live tab: change a knob (don't save), type a new name, press Enter: the unit shows the name and the knob change
      is still there, unsaved; then "Save on pedal" keeps both. Escape cancels a typed name
- [ ] "Rename..." in the pedal list on the loaded preset: the live tab's name follows

## 8. Save on pedal backups and clearing out old copies (main check passed 2026-12-07, HX Stomp)

- [x] Live tab: change a knob and a block, don't save, then "Save on pedal": the changes are kept on the unit, and
      Activity names a backup file in `Pedal backups` holding what the slot stored before
- [x] "Clear slot" on a spare preset: it is emptied, and Activity names the backup, which restores it
- [x] Restore that file into the slot: the preset as it was before the save comes back
- [ ] "Save on pedal" twice without other changes in between: the second note says "already kept" when the slot's
      newest copy holds the same preset
- [ ] Settings, Pedal: set "Keep the newest of each slot" to 2, write one slot three times with changes: two copies of
      it remain, the oldest is in the Recycle Bin (with its `.name` file); other slots' newest copies and the
      "Back up this setlist" folders are untouched
- [ ] "Keep this many days": copies older than that go at the next write; each slot's newest stays
- [ ] No Windows dialog appears while old copies are cleared out, and the write over a ToneStrand Box keeps its link
- [ ] Self-test run a fourth time with no failures: only the newest 3 `backup-...` folders remain, the older one is in
      the Recycle Bin; a folder with a file of your own added stays

Result notes:

## 9. Loading and snapshots (after beta.24; snapshots passed 2026-12-07, the Live tab lines not run yet)

- [ ] With a file tab in front, double-click a preset in the pedal's list: the Live tab comes forward with that preset.
      The same with "Load" and "Load on the pedal"
- [ ] With a file tab in front, switch presets on the unit itself: the file tab stays in front
- [x] Send `May Special.hlx` to a slot again, load it and switch between its three snapshots: no error, and the amp's
      Drive and Ch Vol change with the snapshot

## 10. Add an effect between two (after beta.25)

2026-12-10, HX Stomp: inserting between two effects works. Footswitch and snapshot settings of the moved effects, and
the split path, were not checked separately.

- [ ] Live tab: click the line between two effects, "Add an effect here", pick one: it lands between them, the later
      effects move one place along (on the unit too), and their footswitches and snapshot settings go with them
- [ ] The same on a split path, on a line inside the parallel part: the split and merge stay around the same effects

## 11. A block's on/off on a MIDI CC (assistant; not run on a pedal yet)

The assistant's `on_off_cc` rewrites the loaded preset's document in the edit buffer (the pedal has no request of its own
for this) and reads it back. Nothing is written to a slot. Take a spare preset, or one you can reload without saving.

- [ ] Settings > Tests (Ctrl+Shift+T), tick "live edit", run: the step "Block on/off on a MIDI CC" passes (CC 127 read
      back, taken off again, other assignments unchanged) and the preset is reloaded afterwards
- [ ] Settings > Assistant > "Switch blocks on and off from MIDI": Off by default. Switch it to "Ask each time"; ask the
      assistant to put the amp on and off from MIDI CC 102: a card appears, and after "Allow" the pedal keeps working
- [ ] In the editor's Controllers card (or HX Edit), the block's on/off shows MIDI CC 102
- [ ] Send CC 102 from a MIDI device (value 127, then 0): the block switches on and off
- [ ] "Undo all" in the assistant strip takes the CC off again; the other controller assignments (snapshots, footswitch,
      expression pedal) are as before
- [ ] Reload the preset from the pedal without saving: nothing was stored

## 12. Assistant slot changes (copy, move and swap checked on an HX Stomp; rename not confirmed)

Only write to slot 42B (and read from any slot). Settings > Assistant > "Rename, copy, move and swap slots" = Ask each time.

1. Rename: ask the assistant to rename 42B. The card names 42B and the new name. After the click the pedal's list shows it, and the preset in 42B is unchanged.
2. Copy into 42B: ask it to copy any other slot (not the loaded one) to 42B. The card names both. A backup of the old 42B appears in Pedal backups, and 42B shows the copied name.
3. Decline: click Decline on a card. Nothing changes.
4. Loaded slot: with 42B loaded, ask it to copy another slot onto 42B. It must refuse and say to load another preset first.
5. Move and swap each write a second slot (move empties the source, swap rewrites it), so they need one more spare slot (for example 42A). With only 42B they are covered by the fake-pedal tests of `slot_op` (copy, move, swap, with backups and read-back).

