# Following the unit

The live tab shows what happens on the pedal itself. Nothing is sent back to the pedal for these, they are not
edits (no undo step, the tab is not marked changed), and what ToneStrand itself just sent is not applied twice.

Tested on an HX Stomp through a ToneStrand Box. Other units are expected to send the same messages, but have not
been tried.

## Followed

| On the unit | On the screen | How |
|---|---|---|
| Footswitch (effect on or off) | The block switches on or off | event 49 `{98, 59}` |
| Knob turned | The knob moves (main or paired cab) | event 30 |
| Effect swapped, added or removed | The chain is read again | events 28, 39, 40, 43, 47 (guessed from the request numbers; worked on the Stomp) |
| Block moved | The chain is read again half a second later | event 49 `{75, 76}` |
| Snapshot picked | The snapshot chip and the block states change | events 42 and 46 `{92}` |
| Tempo turned | The BPM changes | event 22 `{118: 15, 119}` (16 on a Helix) |
| Block picked on the unit | The same block is selected in the live tab | event 39 `{98}` |
| Another preset picked | The preset list and the live tab show it | events 1, 20, 4 |

## Not followed yet

These have not been captured, so it is not known whether the pedal announces them. To find out, turn on Settings,
Pedal, "Write the pedal's own messages to Activity", do one thing on the unit and look at the Activity list.

- Preset or snapshot renamed on the unit.
- Footswitch and controller assignments changed on the unit.
- Input and output block settings and the global settings.
- A preset saved, moved or deleted on the unit, and setlist changes.
- The tuner, and message 22 values `19` (true/false) and `21` (0 to 3), whose meaning is not known.
- Snapshot values edited on the unit while a snapshot is not the current one.
- A change made on the unit while the preset has unsaved edits in the live tab: the live tab is replaced by what
  the pedal has.
