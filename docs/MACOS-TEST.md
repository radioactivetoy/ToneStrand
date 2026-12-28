# Mac test list

For someone with a Mac who tries the macOS download. Say which macOS version and which Mac (the chip: M1, M2, ...) you used. The app runs on Apple silicon only; on an Intel Mac it will not start.

1. **Open it.** Unzip, drag `ToneStrand.app` to Applications, open it and follow [MACOS.md](MACOS.md) ("Open Anyway"). Did the steps work as written?
2. **Window.** Does it open and look right (text, icons, dark and light)? Does Settings > About show the right version?
3. **USB.** With HX Edit closed, plug in the pedal. Does it connect? Read a preset, load it, change a knob.
4. **Save safely.** Save to a spare slot. A backup of that slot is made first; check Settings > Pedal for the backup folder.
5. **Unplug.** Pull the cable (leave it out 5 seconds), plug it in again. Does it reconnect?
6. **Box** (only with a ToneStrand Box on the same Wi-Fi). Did macOS ask for Local Network? Is the Box found? Pair and connect.
7. **Listening.** Settings > Assistant > "Let the assistant listen": did macOS ask for Microphone? Does the level meter work?
8. **Files.** "Show library folder" opens Finder. Open and save a `.hlx` with the file dialogs.
9. **TONE3000.** Sign in (the browser opens and returns), download a capture, quit and reopen: still signed in?
10. **Updates.** Settings > Updates > Check now: what does it say?
11. **Quit** with the red button and with Cmd+Q, reopen: are your settings kept?

If something fails, send: the step number, what you saw (a screenshot), and the Activity > Problem report text. If the app will not start at all, open Terminal and run `/Applications/ToneStrand.app/Contents/MacOS/tonestrand` and send what it prints.
