# HXtra snapshots 4-6 (HX Stomp)

[HXtra](https://github.com/wisemandenny/hxtra) is a community firmware for the HX Stomp. Among other things it adds a
second bank of snapshots, 4-6 ("bank B"). ToneStrand can show them, read only (issue #2, stage 0). Nothing here has been tried
on an HXtra pedal yet: the reader follows HXtra's own research notes, and the tests use documents made from that description.

## Using it

Settings > Effects: tick **HXtra firmware (HX Stomp)** (off by default). Then, for an HX Stomp preset that has bank B:

- the editor's top bar shows snapshots 4-6 after 1-3, greyed and labelled "HXtra". They can't be picked, renamed or copied:
  switch to them on the pedal. Hovering one shows its tempo (when it reads as a plausible BPM) and which blocks it turns on and off;
- the library marks the preset with a small "4-6".

Pedal backups (`.hxpreset`, "Back up this setlist", the "before overwrite" backups) keep bank B: they are the pedal's own
document, saved as it came. `.hlx` files don't keep it (neither do HX Edit's exports and `.hxb` backups).

## How a preset stores them

HXtra appends one key, `0x64` (100), to the tone map (the top-level map whose entry count is at byte 0x3d of a pedal's file,
the byte HXtra adds one to). Its value is a bin16 of 0x728 bytes:

| Offset | Bytes | Meaning |
|---|---|---|
| 0 | 4 | `"HX6B"` |
| 4 | 1 | version, 1 |
| 5 | 3 | spare |
| 8 | 3 x 0x260 | snapshots 4, 5, 6: one raw record each |

A record, from HXtra's notes on the pedal's snapshot manager:

| Offset | Meaning | How ToneStrand reads it |
|---|---|---|
| `+0x00..+0x13` | block on/off, 20 bytes | 0 off, 1 on, anything else unknown. Taken to follow the slot's wire number (`20 * path + slot`), as snapshot entry 3 does for snapshots 1-3 (an HX Stomp document has 20 slots and 20 entries there). **Unverified.** |
| `+0x28` | controller entries, 7 bytes each (value at `+1`) | not read: their count is kept by the pedal, not in the record |
| `+0x1e8` | footswitch entries, 9 bytes each | not read |
| `+0x24b` | "valid": 0 until the snapshot holds a sound | read |
| `+0x24c` | named as the custom name in one note; seems to be a "renamed" flag | not read |
| `+0x250` | tempo, encoding not documented | read as a little-endian f32, shown only when 20-300 BPM. **Guess.** |
| `+0x255` | name, 11 bytes, NUL-terminated or full (default `SNAPSHOT n`) | read |

Anything else under key `0x64` (another mark, version 2, a different length, not binary) is ignored. The stock snapshot list is
never given more than three entries: the stock firmware's parser has no bound on it and would overrun its memory.

Code: `core/src/hxtra.rs` (reader and tests), `editors/studio.rs` (`studio_strip_hxtra`), `library.rs` (the mark).

## Not known yet

- Whether HXtra updates the document's offset table (the total length at its end) when it appends the key. ToneStrand rebuilds
  that table when it writes a document, so a restore keeps key `0x64` byte for byte but may write a different total than HXtra's
  file had, if HXtra leaves the stock total. A pedal file from HXtra would settle it.
- The tempo encoding, and the block on/off mapping (above).

The next stages (switching to 4-6 from the app, then editing them) need `.hxpreset` backups from a pedal running HXtra; see issue #2.
