# Hardware test before beta.21

Everything since beta.20 is untested on a pedal. Turn on Settings → Pedal "Write the pedal's own messages to Activity"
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

Result notes:
