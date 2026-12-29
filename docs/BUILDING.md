# Building ToneStrand

## Toolchain

- **Rust stable**, edition 2021. Developed with rustc 1.100 on `x86_64-pc-windows-gnu`.
  Any recent stable toolchain should work; `rustup update stable` if a dependency complains.
- Windows: either toolchain works.
  - `x86_64-pc-windows-gnu` (what it is developed with) needs a MinGW-w64 GCC on `PATH`
    for linking (for example from MSYS2: `pacman -S mingw-w64-x86_64-gcc`).
  - `x86_64-pc-windows-msvc` needs the Visual Studio Build Tools ("Desktop development with C++").
- macOS: Xcode command-line tools (`xcode-select --install`).
- Linux: builds and passes its tests (CI job "linux", Ubuntu 22.04); not yet tried with a pedal. A C linker (`build-essential`)
  is all that is needed; the window libraries (X11, Wayland, OpenGL, xkbcommon) are loaded when the program runs, not linked.
  To open the pedal over USB you need the udev rule in `packaging/linux/` (README, "Linux"). HX Edit is not needed to run ToneStrand: without it the effect list built into the program
  (`catalogs/`) is used. (The Windows and macOS builds need nothing more than the above.)

No other system libraries: USB uses the pure-Rust `nusb` crate (no libusb), the WebSocket to
the ToneStrand Box link uses `tungstenite`, and box discovery uses `mdns-sd`.

So far it has been built and used mostly on **Windows 11**; CI builds macOS, and releases carry a Mac app built by `packaging/macos/build-macos.sh` (see [MACOS.md](MACOS.md)). The code has macOS/Linux branches
(file manager, link opening, window level) but those builds haven't been tried; expect small
fixes there.

## Build and run

```sh
cargo build --release          # target/release/tonestrand(.exe)
cargo run --release
```

Debug builds are optimised (`opt-level = 1`, dependencies at 2) so the UI stays smooth while
developing: `cargo run`.

Offline builds work once the crates are in the local cache: `cargo build --offline`.

### Patched crates (`vendor/`)

`Cargo.toml` patches four crates with local copies:

- `vendor/webbrowser`: a small stand-in that opens links with the system's default handler
  (Windows `ShellExecuteW`, macOS `open`, Linux `xdg-open`). The published crate links
  `shlwapi`, which the self-contained GNU toolchain doesn't ship. **When it can go:** on the
  MSVC toolchain (`x86_64-pc-windows-msvc`) `shlwapi` is available, so remove the `webbrowser`
  line under `[patch.crates-io]` in `Cargo.toml` and delete this folder; then build once with
  the MSVC toolchain and check that a link in the window still opens. Keep it for GNU builds.
- `vendor/windows-link`: windows-link 0.2.1 (used by eframe 0.38's Windows crates) declares Windows functions with
  `raw-dylib`, which on the GNU toolchain makes rustc run `dlltool`, and `dlltool` runs the assembler `as`. Rustup's
  self-contained MinGW folder has `dlltool.exe` but no `as.exe`, so such a PC cannot build it. The copy declares the functions
  plainly on the GNU target (`src/lib.rs`) and its `build.rs` asks for the import libraries (`libkernel32.a` and the like) that
  that same folder carries; every other target keeps the original code. Checked by linking the Windows GNU build with no
  `dlltool` and no `as` on the path: it has the same imported DLLs as the 0.31 build. **When it can go:** when the
  GNU toolchain no longer needs `dlltool` for `raw-dylib`, or on a machine that has MinGW binutils everywhere; remove the
  `windows-link` line under `[patch.crates-io]` and delete the folder. The MSVC toolchain (and the release builds on GitHub) never use it.
  Also: `schannel` (reached through native-tls on Windows) is held at 0.1.28 in `Cargo.lock`. From 0.1.29 the crate has its own
  copy of windows-link with `raw-dylib` (`src/link.rs`), which this patch cannot replace; `.github/dependabot.yml` ignores those versions.
  Remove both with this patch.
- `.cargo/config.toml` (getrandom): getrandom 0.4 (reached through tungstenite 0.30 and rand 0.10, the Box's WebSocket library) calls
  `ProcessPrng` with `raw-dylib`, which on the GNU toolchain again needs `dlltool` and `as`. The file selects getrandom's other Windows
  backend (`RtlGenRandom` from advapi32, a plain import library) for `x86_64-pc-windows-gnu` only; MSVC builds (the GitHub release)
  keep the default. Checked: without the file the core crate fails with "error calling dlltool", with it the crate compiles. An
  environment `RUSTFLAGS` replaces the file's flags, so add `--cfg getrandom_backend="windows_legacy"` to it on a GNU PC that sets one.
  **When it can go:** with the `windows-link` entry above, when the GNU toolchain no longer needs `dlltool` for `raw-dylib`.
- `vendor/accesskit_unix`: an empty stand-in for the Linux screen reader link (accesskit_unix 0.24.2). `accesskit` is off for Linux in
  `Cargo.toml` because the real crate needs zbus 5 (RUSTSEC-2026-0724, fixed from zbus 6.9); `accesskit_winit` still lists it as
  an optional Linux dependency, which would keep zbus in `Cargo.lock`, so this empty crate takes its place. **When it can go:**
  when a published accesskit_unix needs zbus 6.9 or newer: add `"accesskit"` back to the Linux eframe line in `Cargo.toml`,
  remove the `accesskit_unix` line under `[patch.crates-io]` (also in `android/Cargo.toml`) and delete this folder.
- `vendor/autocfg`: upstream autocfg 1.1.0 with one change in `src/lib.rs`: its check of the scratch folder no longer
  refuses a folder Windows reports as read-only (OneDrive does that for synced folders, which broke builds there).
  Elsewhere the upstream crate works: without the `[patch.crates-io]` line `cargo check` builds (checked 2026-12-07; the lock
  moves to autocfg 1.5.1).

If you prefer the upstream crates, remove the `[patch.crates-io]` section and the `vendor/`
folder.

### Assets

`build.rs` packs every PNG in `assets/models/icons` into the program
(`OUT_DIR/photos.rs`), so the executable works on its own wherever it is copied. Logos, the
effect-type icon sheet and `models.json` are included with `include_bytes!`/`include_str!`
from `src/`. Adding a photo: drop `<name>.png` into that folder and reference it from
`assets/models/models.json`.

## Tests

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check   # run `cargo fmt` to fix
```

The tests (two crates, `cargo test --workspace`): the session against a fake pedal (`fakepedal.rs`: handshake order, refusals,
timeouts, chunked writes, half-finished transfers, pings), the MessagePack codec, the pedal document round trip, `.hlx` editing,
snapshots and controllers, unit conversion, IR/NAM conversion, icons, catalog value formatting.
Some tests read HX Edit's files when present and skip themselves otherwise; the built-in effects list tests always run.
Ignored on purpose: `cargo test -- --ignored recycles_to_the_bin` moves a scratch file into the real Windows Recycle Bin.

## Checking the UI without a person

```sh
tonestrand --screenshot shot.png
```

Starts normally, draws about 120 frames, saves the window as a PNG and exits. The window
opens without taking focus. Combine with the environment variables below to picture a given
page or file.

| Variable | Effect |
|---|---|
| (none) | `--screenshot` always opens the sample preset and changes nothing in your settings file |
| `TONESTRAND_PAGE` | Start on `settings`, `irs`, `tones`, `tests`, `library` or `open` |
| `TONESTRAND_OPEN` | With `TONESTRAND_PAGE=open`: open this preset file at start |
| `TONESTRAND_UNIT` | Start for this unit's device number (e.g. `2162694` HX Stomp) |
| `TONESTRAND_LIBRARY` | Use this preset library folder |
| `TONESTRAND_TONES` | Use this IR/NAM library folder |
| `TONESTRAND_REAL_NAMES` | `1`: show real gear names |
| `TONESTRAND_NAM` | `1`: turn the NAM A2 Lite support on |
| `TONESTRAND_HXTRA` | `1`: show HXtra's snapshots 4-6 (as the Settings choice does) |
| `TONESTRAND_SIZE` | `1400x1100`: the window size (points) for a picture |
| `TONESTRAND_SELECT` | With `TONESTRAND_OPEN`: the place in the chain to select (0 is the input) |
| `TONESTRAND_CTL_TAB` | The Controllers card's tab to start on (0 Footswitches ... last = Command Center) |
| `TONESTRAND_LAYOUT` | `chain` or `block`: start with the chain or the block panel maximized (not saved) |
| `TONESTRAND_FOCUS` | `1`: show Focus (the pad) instead of the knobs for effects that have it, unless a saved choice exists (never read from your settings in a picture) |
| `TONESTRAND_FOCUS_AT` | `x,y` in -1..1: put the Focus puck there on a block's first frame, as a gesture (for pictures) |
| `TONESTRAND_FOCUS_GHOST` | `x,y` in -1..1: write the values at that point into the block with no gesture, as if saved from the pad, so the ghost ring shows there (for pictures) |
| `TONESTRAND_TOUCH` | Any value: use the touch layouts (bigger Focus pad, buttons and snap radius) on the desktop |
| `TONESTRAND_TABS` | Press Tab this many times in a picture (to see where the keyboard focus goes) |
| `TONESTRAND_SETTINGS` | With `TONESTRAND_PAGE=settings`: the category to show (`general`, `display`, `editor`, `libraries`, `pedal`, `effects`, `assistant`, `about`) |
| `TONESTRAND_CHAIN_H` | `300`: the chain area's height in points in the editor, as if the divider between the chain and the knobs had been dragged (for pictures) |
| `TONESTRAND_PIN` | `1`: show the effects list pinned beside the editor (not saved) |
| `TONESTRAND_T3K` | `demo` or `demo-detail`: with `TONESTRAND_PAGE=irs`, draw the TONE3000 page with made-up results (for pictures) |
| `TONESTRAND_PICK` | With `TONESTRAND_OPEN` and `TONESTRAND_SELECT` (a pedal preset): open "Change the effect" on the selected block, searching for this text (for pictures) |
| `TONESTRAND_SEARCH` | With `TONESTRAND_PAGE=library`: type this into the search box and click into it, so the suggestions show (for pictures) |
| `TONESTRAND_GIG_DEMO` | Any value: show the Gig check window with made-up findings (for pictures) |
| `TONESTRAND_REFUSAL` | Any value: show a made-up refusal from the pedal over the block panel (for pictures) |

Test builds that another program (an assistant) can look at and click through: see [INSPECTION.md](INSPECTION.md)
(`cargo build --features inspect`; never used by the release workflow).

## Read-only command-line tools

Handy when working on formats or the protocol; none of them writes to the pedal.

| Command | What it does |
|---|---|
| `--probe [host]` | Connect (USB, or a paired ToneStrand Box at `host`), list setlists/presets, disconnect |
| `--find-boxes` | Look for boxes on the network (mDNS and the `.local` names) and print their status |
| `--list-models` | Print the effects list in use (HX Edit's, else the built-in one): category, variant, name |
| `--export-focus <Stadium Native res\meta-data\focus-view-xy-defaults> <out folder> <version>` | Make the Focus mode pack (`<out folder>/<version>/focus.json.gz` and `meta.json`) from Helix Stadium Native's tones, matched to the effects list in use; it refuses if that version's folder exists. The bundled pack is `focus/1.4.1` (see `focus/README.md`). Reads Line 6's folder and writes only the pack |
| `--read-backup <file>` | List the presets inside an `.hxb` or `.hls` |
| `--dump-doc <file>` | Print a pedal document's structure (`.hxpreset`) |
| `--commands <file or slot> [host]` | Print a preset's Command Center as the pedal stores it (a `.hxpreset`, or a slot such as `42B` read from the pedal) |
| `--cc-compare <file or slot> <file.hlx> [host]` | Line an HX Edit `.hlx` export up with the pedal's Command Center: slot positions and which argument holds each field |
| `--cc-raw <host> <slot 0-12> <id> [args]` | WRITES one Command Center slot of the loaded preset into the pedal's edit buffer (not saved), for trying argument layouts |
| `--cc-reload <host>` | Reload the loaded preset from flash, dropping edit-buffer changes (wait a few seconds after another tool; the pedal needs a moment between sessions) |
| `--dump-loaded <host> <file>` | Save the loaded preset's edit buffer (unsaved changes included) to a `.hxpreset` file; reads only |
| `--put-slot <host> <slot> <file.hxpreset> <name> [backup folder]` | WRITES a saved pedal document back to a slot (undo a test); the slot's old contents are backed up first and the document must fit the loaded preset |
| `--cc-snap <host> <snapshot> <slot> [args]` | WRITES one command's values in one snapshot into the edit buffer (not saved) |
| `--send-hlx <host> <slot> <file.hlx> <backup folder>` | WRITES a `.hlx` to a slot as the app does, after saving the slot's document to the folder; reports whether it reads back the same |
| `--box-proxy <listen address:port> <box address[:port]> [folder]` | A logging pass-through: point another editor at this computer instead of the box, and see the pedal's requests and replies it makes (documents are saved to the folder) |
| `--ctl-check <files>` | Read and rewrite each document's controllers; must stay byte-identical |
| `--attach-check <files>` | Move split/merge positions in memory and read them back |
| `--dsp-report <files>` | Per-path DSP load of pedal documents |
| `--hlx-check <files>` | Convert `.hlx` files to pedal documents and report |
| `--to-hlx <file.hxpreset> <out.hlx> [device]` | A pedal preset as a `.hlx`, optionally made for another unit (reads and writes files only) |
| `--fmt-check` | Print value formatting for every catalog parameter |
| `--find-blocks <files>` | Find which documents use given models |
| `--nam2ir <out> <files>` | Convert NAM captures to User IR `.wav` files (writes files, not the pedal) |

Run `tonestrand --help` for the full list. In release builds on Windows the output appears in
the terminal the tool was started from.

## Releases

`.github/workflows/release.yml` runs on a `v*` tag, or by hand ("Run workflow"). The build jobs (`windows`, `linux`, `android`) only
have a read-only token, because they run code from outside sources (every crate's build script, third-party actions). They hand
their files on as run artifacts (`release-files-windows`, `release-files-linux`, `release-files-android`, `release-notes`).
The last job, `publish`, is the only one that can write to the repository; it checks out nothing and runs none of the
project's or its dependencies' code. It downloads the artifacts, checks the installer against its `.sha256`, creates the
release as a draft with all the files, and then makes it visible: as the latest release (which is what the update check
reads), or as a pre-release when the version has a dash and is later than 1.0.0 (v1.1.0-beta.1). If the Linux or Android
files are missing, the release is still made and the notes say so. Third-party actions are pinned by commit in this file
(the comment says which tag); Dependabot updates both.

A run by hand builds the Windows and Linux files, and `publish` goes through everything except creating the release: it
lists the files and the notes a tag would publish and whether that release already exists. Use it to try a change to
the workflow (`gh workflow run release.yml --ref <branch>`). The `android` job needs a tag.

The release has these assets:

- `ToneStrand-<version>-windows.zip` and `ToneStrand-Setup-<version>.exe`;
- `ToneStrand-Setup-<version>.exe.sha256`: the installer's SHA-256 as `<64 hex digits>  <file name>` (the `sha256sum`
  format; check it with `sha256sum -c` or `Get-FileHash`). "Update now" in the app downloads this file, compares it with
  the installer it downloaded and refuses to run the installer on a mismatch, or when a release has no such file;
- the Linux tarball and `.deb`, and the signed Android APK.

The `android` job uses the `android-signing` Environment (`v*` tags only), so a changed copy of the workflow on a branch cannot
read the signing secrets (see `docs/ANDROID.md`).

## Where things are stored

- Settings: `<config dir>/ToneStrand/settings.json` (Windows: `%APPDATA%\ToneStrand`).
- Preset library: `Documents/ToneStrand Presets` by default (changeable in Settings), with
  `IRs and NAM` inside for the IR/NAM library and `Self-test backups` for the self-test.
