ToneStrand on a Mac
===================

1. Drag ToneStrand.app into your Applications folder.
2. The first time, macOS says it cannot check the app for malicious software, because ToneStrand is not signed with
   a paid Apple developer account. Opening it once with your OK is enough:
   - Open ToneStrand. When the warning appears, choose Done (not Move to Trash).
   - Open System Settings > Privacy & Security, scroll down to "ToneStrand was blocked", click Open Anyway
     and confirm with your password or Touch ID.
   (macOS 14 and older: right-click the app, choose Open, then Open. macOS 15 and newer removed that shortcut.)
   If macOS says the app is "damaged", open Terminal and run:  xattr -dr com.apple.quarantine /Applications/ToneStrand.app
3. ToneStrand may ask for "Local Network" access: allow it, or it cannot find a ToneStrand Box.
   (Changed your mind? System Settings > Privacy & Security > Local Network.)
4. "Let the assistant listen" asks for Microphone access (the pedal's USB audio counts as one). Allow it.
5. The HX Stomp (or another pedal) is found over USB with no driver. Close HX Edit first: only one program can use the pedal.

Your files: ~/Library/Application Support/ToneStrand (settings, TONE3000 sign-in).
Problems: README.md > Troubleshooting, or report on GitHub.
