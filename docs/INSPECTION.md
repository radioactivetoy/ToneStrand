# Letting an assistant see and use the window (test builds only)

A test build made with `--features inspect` can be read and driven from outside: another program (the `egui_mcp` server, which
an AI assistant uses) sees the window's accessibility tree, takes screenshots, and clicks, types, scrolls and drags in it. It
saves a person from clicking through a list by hand after a change.

**It is never in a release.** The feature is off by default, no release or packaging file turns it on (CI runs
`scripts/check-inspect-off.py` to enforce that), and even in a test build nothing happens unless `TONESTRAND_INSPECT` is set.

## Safety

- **The port listens on this computer only.** ToneStrand opens `127.0.0.1:5719` itself (`src/inspect.rs`). eframe's own switch,
  `EGUI_INSPECTION`, which can name any address, is not used. There is no password: any program on this computer can drive the
  window while the port is open, so use it on a computer you trust and close the app afterwards.
- **No pedal unless asked for.** `TONESTRAND_INSPECT=1` (or `offline`) puts the process in offline mode
  (`core/src/offline.rs`), checked where the connections are made, not in the window code:
  - no USB pedal is listed or opened, no Box connection is opened, no Box HTTP request leaves the computer (name lookups for
    them fail), no Box is searched for, and the assistant (MCP) server is not started;
  - settings are not written, so the run leaves your settings file as it was (it still reads it, and a library folder you have
    set is used: point `TONESTRAND_LIBRARY` at a scratch folder if the inspector may change files in it).
  - Only the `with-pedal` mode (`TONESTRAND_INSPECT=with-pedal`) connects to a pedal or a Box. The inspector can then do whatever a
    hand can, writes to the pedal included, so start it only for a check that needs a pedal, and tell the assistant which
    pedal slots it may touch. The assistant must not use this mode unasked.
- Not covered by offline mode: TONE3000 (search, sign-in and downloads still work if you are signed in) and the update check
  (set `TONESTRAND_NO_UPDATE_CHECK=1`).

## Running it

1. Build the test app: `cargo build --features inspect` (add `--release` for a fast one). A normal `cargo build` has none of this.
2. Install the server once: `cargo install egui_mcp --locked` (installs `egui-mcp`).
3. Give the assistant the server. In Claude Code on that computer: `claude mcp add egui -- egui-mcp`. Its tools are
   `ui_attach`, `ui_status`, `ui_widget_tree`, `ui_click`, `ui_drag`, `ui_scroll`, `ui_hover`, `ui_press_key`, `ui_type_text`,
   `ui_resize`, `ui_screenshot`, `ui_wait_for` and `ui_batch`.
4. Start the app with the variable set (Windows, in a Command Prompt):
   ```
   set TONESTRAND_INSPECT=1
   set TONESTRAND_NO_UPDATE_CHECK=1
   target\debug\tonestrand.exe
   ```
   (Linux and macOS: `TONESTRAND_INSPECT=1 target/debug/tonestrand`.) It prints
   `ToneStrand inspection: listening on 127.0.0.1:5719 (offline, no pedal)`. Another port: `TONESTRAND_INSPECT_PORT`
   (1024 or more).
5. Tell the assistant to `ui_attach`, then what to check.

## What works, and what to know

Checked on Linux (X11, software GL) against the eframe 0.38 build:

- Widgets that egui labels (buttons, tabs, sliders, text fields) are found by label and clicked by name. Things painted by hand
  (the chain's blocks, the knobs' rings, some menus) show up in the tree only partly: use `ui_screenshot` and coordinates for them.
- **The window needs the focus.** A knob takes the mouse wheel only after it was clicked, which needs the window to have
  the keyboard focus. On a normal desktop that is so; under `Xvfb` run a window manager too (for example `openbox`), or the focus
  never arrives and the wheel and arrow keys on knobs do nothing.
- The windows (Gig check, Add a block and the rest) are all anchored in the centre; they cannot be dragged, by design.
- Files dropped on the window cannot be injected (egui's drop is not an input event): do that by hand.
- A minimized window still answers the inspector, and still runs its background work (the library picks up a new file while it
  is minimized). The inspector wakes the app itself, so this does not prove that an idle minimized window polls a connected
  pedal: that check needs a pedal and `with-pedal`.
- A screenshot needs a window that is drawn (not minimized or hidden).

## How the pieces fit

`src/inspect.rs` reads the variable and starts egui's `InspectionPlugin` (crate `egui_inspection`) on the loopback address;
`main.rs` calls it before the window state exists, so offline mode is on before anything can connect. The plugin reads egui's
accessibility tree (egui builds it for the plugin even where eframe's screen reader link is switched off, as on Linux) and
turns requests from the server into input events and screenshots.
