# File and document formats

## 1. The pedal's preset document (`.hxpreset`)

What the pedal stores in a slot and sends for "fetch slot" / "read loaded preset". ToneStrand
saves it byte for byte as `.hxpreset`. Code: `devpreset.rs`, `msgpack.rs`.

The document has no name field, so ToneStrand keeps the preset's exact name in a sidecar next to the file, `X.hxpreset.name` (UTF-8 text, the name only; at most 256 bytes are read). Without it the name is read from the file name. Code: `files.rs` (`write_name_sidecar`, `read_name_sidecar`).

```
"l6-helix\0"            MessagePack string
offset table (48 bytes) stored with the *string* type (str16)
tone                    one MessagePack map
```

- The offset table holds the tone's start, the offsets of top-level tone keys
  `0, 1, 3, 4, 2, 5, 6, 7, 10` (in that order), then the total length twice. It is rebuilt
  on every encode.
- `msgpack.rs` remembers the format byte each value was read with, so a document read and
  written back unchanged is byte-identical (checked on 126 real presets).

### Tone map keys

| Key | Meaning |
|---|---|
| `0`, `1` | path 0, path 1 (each a map; `22` = its slots) |
| `3` | footswitches (`{7: 2, 8: [per footswitch: nil or records]}`) |
| `4` | controllers (one entry per controller number) |
| `5` | settings (`16` = tempo, `30` = guitar input impedance: 0 Auto, 1 10k, 2 22k, 3 32k, 4 70k, 5 90k, 6 136k, 7 230k, 8 1M; `134` = guitar pad: 0 Global, 1 Off, 2 On). Same numbering as `.hlx` `@guitarinputZ` / `@guitarpad`. The pedal also has global settings under the same ids (read and written with ops 24 and 25). Checked on an HX Stomp: a preset's own value is what the pedal shows and uses (the global stayed Auto); Auto means the pedal picks the impedance from the first effect in the chain, and when a fixed value is set in the pedal's global settings an Auto preset uses that one; pad "Global" likewise defers to the global pad. |
| `7` | meta |
| `10` | snapshot section (`6` = current snapshot, `10` = snapshot list) |
| `12` | present in some pedal copies, after the snapshot section: a list of 128 text entries (32 hex characters and a zero byte each in the copies seen; probably one per user IR slot, not confirmed). The offset table's last two words (the end of the document) point at where key 12 starts, not at the real end. Without key 12 they are the real end. Checked on 1,920 backups read from a pedal (782 with key 12, 1,138 without, no exception) |
| `35` | firmware |
| `100` (`0x64`) | HXtra firmware only: snapshots 4-6 as raw records (a bin16 starting `HX6B`); see [HXTRA.md](HXTRA.md) |

### Slots (`path[22]`)

A path of `c` columns (8 on HX Stomp/XL and Helix, 9 on HX Effects) has `2c + 4` slots:
input `0`, lane A `1..=c`, output `c+1`, split `c+2`, lane B from `c+3`, merge `2c+3`.
The slot's wire number (used by live requests) is `20 * path + slot`.

Each slot: `{19: kind, 20: body}`. Kind: `0` input, `1` output, `2` split, `3` merge,
`6`/`7` block, `8` empty.

Body keys: `24 → 25` model number (the model's position in HX Edit's `Helix.sym`), `26`
paired model (amp's cab, dual cab's second cab), `12` paired values, `10` enabled,
`11 → 4` knob values in `Helix.sym` parameter order, `7` input/output values, `15` split
record, `17` merge record.

Split and merge: their own record (`15` / `17` inside the body) holds the attach point at key
`13` (the main-lane slot they sit before); body key `18` is the "active" flag (the path is
split). The split body also carries lane B's own input at key `14` (`{5: route, 7: values}`, the
shape of an Input slot's body) and the merge body lane B's own output at key `16` (`{6: route, 7:
values}`, the shape of an Output slot's body). In every document seen (HX Stomp and Helix Floor, all
merged) both are routed to `0` (None) with no values.

Routing rules (two-path units; issue #3, from Line 6's manuals; `routes::path_ends`,
`DevicePreset::lanes_merge`, `hlx::lanes_merge`):
- Each Output block has one route: None, Multi, a jack, or, on path 1 only, "Path 2A" / "Path 2B" /
  "Path 2A+B" (values 2-4), which send it into path 2. A path 1 output goes either into path 2 or to
  an output, never both from one Output block.
- A split that is not merged always ends in two Output blocks (lane A's and lane B's), each with its
  own route: "no merge" and "lane B has its own output" are one case. HX Edit gets there when the merge
  is dragged past the end. So "feeds path 2" is decided per Output block: path 1's lane A can go to
  Path 2A while lane B goes to Multi.
- Pedal document: the lanes don't merge when the path has no merge slot, when the merge's lane-B
  output (`16` → `6`) is routed somewhere, or when the merge attaches past the Output slot. The last
  two are assumed (no unmerged document has been seen yet); the shape of key `16` is known.
- `.hlx`: the lanes don't merge when there is no `join`, when `outputB` has `@output` != 0, or when
  `@topologyN` names a split without a join (`"SAB"`; merged files carry `"SABJ"`). Merged files
  seen keep `outputB` at 0; `"SAB"` and a routed `outputB` for an unmerged path are assumed.

### Snapshots (`tone[10][10]`)

`tone[10][8]` is the number of records in the controller table (below): equal in 125 of 126 presets read from an HX Stomp
(the other had been written by ToneStrand). It must be true: with a number too high the pedal refuses every snapshot
change (code -3). ToneStrand writes it whenever it writes the table (`count_assignments`). The records' numbers (`t`, the first element of each record) are only ids: the pedal gives a new record the lowest free number, closes the snapshots' entries up when one is taken off and marks the empty entries with 13 (stored presets have 64), so gaps, a table that lists the records in another order than the entries, and 13 are all normal (seen live on a real preset: loaded 0 to 6; two records from the middle taken off; a new knob put on took number 2 and came first in the table, its entry last). What the pedal needs: the count is the number of records; in every snapshot the entries come first, one for each record that has values, none twice and none for a number the table does not have, and only empty ones after them. It recalls as many entries as the count says, so a number it cannot match leaves later knobs on the first snapshot's values (a stored copy of one preset had records numbered 0, 1, 2, 5, 6, entries 0 to 6 and a count of 0: three knobs recalled wrongly after a snapshot switch; with the count set to 5 alone the pedal refused every switch; with the entries laid out as 0 to 4 and the count 5 every switch worked). `controller_table_problems()` finds a table that breaks this, and what ToneStrand sends to the pedal or saves as a file is laid out again when it does (a table the pedal can recall, gaps and 13 included, is written as it is).

Each snapshot entry: `4` name, `5` tempo, `2` knob values for the controller assignments
(64 records `[footswitch on, assignment order t, value]`, unused `[false, 64, nil]`),
`3` per-slot on/off (indexed by wire number, element 1).

Seen in 126 presets read from an HX Stomp: for the current snapshot, the stored knob values and
the blocks' and splits' on/off match the slots; a merge's on/off entry is not used (it reads off
while the merge is on); the stored tempo often differs from the preset's, so ToneStrand doesn't
apply it when it shows another snapshot. Showing a snapshot recalls the knobs on snapshots and on
footswitches; knobs on expression pedals or MIDI follow their controller.

### Controllers (`tone[4]`)

One entry per controller number; each holds records
`{0: order t, 1: {0: controller, 1: cc (4 unless MIDI), 2: min, 3: max,
4: 0 knob / 1 setting / 2 on-off, 5: wire number, 6: {28: cab, 29: knob index, 41: trails},
7: 0, 13: snapshot-disable}}`, ordered by controller, then slot, then knob.

### Footswitches (`tone[3]`)

`{7: 2, 8: [...]}`; a record `{10: order, 11: {0: 1 block on/off / 2 knob, 5: label,
6: LED colour, 7: on, 8: wire number, 2: 0, 9: knob target}, 12: momentary, 13/14: custom
label, 15/16: custom colour}`.

### Command Center (`tone[2]`)

Full details (every command type's fields, slot lists per unit, per-snapshot records, live
requests) are in [COMMAND_CENTER.md](COMMAND_CENTER.md).

`{0: [command id per slot], 1: [[id, arg1 .. arg6] per slot]}`, one slot per trigger. The HX Stomp has 13,
in this order: Instant 1-6, FS 1-5, EXP 1, EXP 2 (confirmed by live capture; the Command Center's own
numbers, see COMMAND_CENTER.md section 1). The ids are the ones `.hlx` files
use (14 HX Preset, 15 HX Snapshot, 16/17 HX Looper, 18 MIDI CC ...) and the arguments follow the
command's fields in order: HX Preset `[preset]` (0 Next, 1 Prev, 2+ the slot), HX Snapshot
`[behaviour, press, release/hold]`, MIDI CC `[channel, cc, value, wait]`. The argument order of ids 1 to 6, 12, 13,
14, 15, 16, 17, 18, 19, 20 is checked on a pedal (HX Looper 16 only for its first argument). `snapshot[n]` entry 1 holds up to 13 per-snapshot command entries `[slot, flag, [0, arg1 .. arg6]]`; an unused entry is
`[13, false, [0 x 7]]`. Four of the 126 presets read use them (snapshot-specific HX Snapshot presses on FS 4 and FS 5,
e.g. snapshot 1 presses snapshot 2 on FS 4 and snapshot 3 on FS 5): the entry names the slot it is for, its values
line up with the command's arguments (arg2 = press), and the flag was false in all of them (its meaning is not
known). Written to a slot, the pedal keeps them as sent.

### Pedal document → `.hlx`

`DevicePreset::to_hlx` (`core/src/devpreset_to_hlx.rs`) is the reverse of the conversion below: blocks, values, cabs, split/merge, input and output, names, tempo, snapshot on/offs, footswitches, knob controllers with snapshot values, the Command Center, guitar settings. Checked by a test that takes every real preset there and back.

### `.hlx` → pedal document

`DevicePreset::from_hlx` starts from a document read from the same pedal (so the firmware
shape is right), empties both lanes and places the `.hlx` blocks: a block goes to slot
`(@path == 1 ? c+3 : 1) + @position`; split/merge attach = `@position + 1`; knob values in
`Helix.sym` order with each knob's type; on/off per snapshot; controllers, per-snapshot
values and footswitches as above.

## 2. `.hlx` (JSON)

The preset format Helix editors export. Code: `hlx/`, `snapshots.rs`, `controllers.rs`,
`units.rs`.

- `data.device`: the unit's device number (`2162694` HX Stomp, `2162699` HX Stomp XL,
  `2162693` HX Effects, `2162689` Helix Floor, `2162692` Helix LT, `2162690` Helix Rack).
- `data.tone.dspN`: `inputA`, `outputA` (and `inputB`, `outputB`: lane B's own input and output,
  live when the split or merge is dragged past the end; `@input` / `@output` 0 otherwise), `split`, `join`, `blockN` (`@model`, `@position`,
  `@path`, `@enabled`, `@stereo`, knob values), `cabN` riding with an amp or a dual cab
  (referenced by the block's `@cab`).
- `data.tone.global`: `@tempo`, `@current_snapshot`, `@topologyN` (`"A"` single lane,
  other values split).
- `data.tone.snapshotN`: `@name`, `@valid`, `blocks/dspX/blockN` (on/off),
  `controllers/dspX/blockN/Knob/@value`, `commands`.
- `data.tone.controller/dspX/blockN/Knob`: `@controller`, `@min`, `@max`, `@cc`.
- `data.tone.footswitch/dspX/blockN`: `@fs_index`, `@fs_momentary`, `@fs_label`, ...
- Command Center: `data.tone.command<Slot>` (`@command` 1..20) and per-snapshot values in
  `snapshotN/commands/command<Slot>`.

HX Edit files may contain `split`/`join` even when the path is a single lane (topology `"A"`,
nothing on the lower lane); ToneStrand treats those as not split.

## Backup file names (`Pedal backups`)

Code: `device/backup.rs` (writing), `device/retention.rs` (clearing out old ones).

- Before a write, a preset: `<slot> <name> - before overwrite <unix secs>[ sl<n>][ (k)].hxpreset`, with
  `<same>.hxpreset.name` beside it. `<slot>` is `01A`..., `<name>` the name made safe for a file, `sl<n>` the setlist
  counted from 0 (left out for the first one), ` (k)` (2 and up) when the name was taken.
- Before a write, an IR, in `IRs/`: `<nnn> <name> - before overwrite <unix secs>[ (k)].wav` (`<nnn>`: 001-128).
- Only names of exactly these forms (a 10-digit time) are ever removed by the retention setting. Copies of different
  setlists are counted apart. On a pedal with several setlists, preset copies without `sl` are all kept (they may
  be from the first setlist, or from any of them when made by an older version).
- "Back up this setlist" and "Back up the whole pedal" write `<slot> <name>.hxpreset` into folders of their own;
  those are never removed.
- A self-test writes `backup-<unix secs>/` (in `Self-test backups` unless another folder is picked) holding
  `<slot> <name>.hxpreset` files with their `.name` files, `ir-list.txt` and at most the test IR `<nnn> <name>.wav`.
  Old runs are removed (Windows only) when a folder holds nothing else and has `ir-list.txt`.

## 3. HX Edit backups and setlists

Code: `backup.rs`.

- `.hxb`: `"AF6L"`, u32 version 1, u64 index offset, u64 entry count, u32 device, ...;
  36-byte index entries: 4-character tag stored backwards, u64 offset, u64 stored size,
  u32 compressed flag, u64 size. Tags: `SLnn` setlists (zlib JSON
  `{data: {meta: {name}, presets: [...]}}`), `SLNM` setlist names, `Innn` IRs (`.wav`).
- `.hls`: JSON `{schema: "L6Setlist", encoded_data: base64(zlib), compression: {type,
  decompressed_size, crc32}, meta: {name}}`.

## 4. User IRs

Code: `irs.rs`.

- On the pedal: 2,048 samples, 32-bit float little-endian, 48 kHz mono (8,192 bytes).
- Reading a `.wav`: PCM 8/16/24/32-bit or float 32/64. 48 kHz mono float goes over byte for
  byte; anything else is mixed to mono, resampled (windowed sinc) and cut or padded to
  2,048 samples.
- A converted NAM capture is recognised by its first samples: `0.5, -0.5, 3.0`.

## 5. NAM A2 Lite captures

Code: `nam.rs`. For the community firmware
[hx-stomp-nam-lite](https://github.com/nocaseguy/hx-stomp-nam-lite) (HX Stomp, HX Stomp XL,
HX Effects; firmware 3.80). The block takes the place of the mono Xenomorph Fuzz model
(`HD2_DistXenomorphFuzz`).

- Knob mapping (stock parameter → NAM): Gain → Input (-20..+20 dB), Tone → Treble (±12 dB at
  2.5 kHz), Level → Output, Clipping → Polarity (0 normal, 1 inverted), OscLevel → Bass
  (±12 dB, 150 Hz shelf), OscTone → Mid (±12 dB), MinFreq → Capture (User IR slot 1..128,
  otherwise empty), MaxFreq → Mid Freq (150..3000 Hz), WaveShape → Q (0.7 / 1.4 / 2.8),
  Sensitivity → High Cut (1.0 = off).
- At most 3 NAM blocks per preset; about 23% of an HX Stomp's DSP each (its README). ToneStrand counts a NAM block as
  18.4 load units (`nam::DSP_LOAD`), about 25% of the 75-unit path.
- Converter output: a 2,048-sample, 48 kHz mono float32 `.wav`: header `0.5, -0.5, 3, 2^e,
  1871/1024, level, loudness, 0`; then the capture's 1,871 weights in the block's load order;
  then 72 words of its silence state (each / 16); everything divided by `2^e` so every sample
  stays within ±15.5; the rest 0. Level word `10^(-dBu/20)` (input level, 11.5 dBu reference),
  loudness word `10^((-18 - loudness)/20)` (0 when it isn't below 15.8489). Captures not at
  48 kHz, or not the A2 Lite shape, are refused.
- The converter was checked byte for byte against the NAM A2 Lite project's own `nam2ir.py` on a real capture. That
  capture and its reference outputs were removed from the repository because their rights were not checked, and
  the test with them; the unit tests use a made-up capture.
- Without the firmware the pedal refuses these files and the transfer can hang; the upload
  window asks the person to confirm they have it.
