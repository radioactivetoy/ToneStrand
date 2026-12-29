# ToneStrand on a Mac

Releases carry `ToneStrand-<version>-macos-arm64.zip`: a `ToneStrand.app` for **Apple silicon Macs** (M1 or newer, macOS 11 or
newer). There is no Intel Mac version. It is built by the `macos` jobs of `.github/workflows/release.yml` with
`packaging/macos/build-macos.sh`. GitHub's Apple-silicon runners are often short, so the same app is also built on an Intel
runner (`macos-cross`, a cross-compile that cannot start it) and the first build that succeeds is used. The Mac file is added to
the release after the other files (job `publish-mac`), so a missing Mac machine never delays a release; if the build fails,
re-run the failed jobs of the run later.

## Opening it the first time

The app has an "ad hoc" signature, not a paid Apple Developer ID, and is not notarised. macOS therefore blocks the first start:

1. Drag `ToneStrand.app` to Applications and open it. Choose **Done** on the warning.
2. System Settings > Privacy & Security > scroll to "ToneStrand was blocked" > **Open Anyway** > confirm.
   (On macOS 14 and older, right-click > Open also works. macOS 15 removed that.)
3. If macOS says the app is "damaged": `xattr -dr com.apple.quarantine /Applications/ToneStrand.app`.

You only do this once per downloaded version.

## What macOS asks for

| Question | Why | If refused |
|---|---|---|
| Local Network | Finding and talking to a ToneStrand Box (Bonjour and its address) | The Box is not found; the pedal over USB still works |
| Microphone | "Let the assistant listen" records the pedal's USB audio, which macOS counts as a microphone | Listening does not work; everything else does |

USB needs nothing: the pedal is opened directly (no driver, no permission). Close HX Edit first, since only one program can use the pedal.

## Files

Settings, the pairing tokens and the TONE3000 sign-in are plain files in `~/Library/Application Support/ToneStrand`, readable by
you only (the same as on Linux; there is no Keychain use). The update notice opens the releases page ("Update now" is Windows only).

## Not signed: what it would take

Notarised apps open with no warning. That needs the Apple Developer Program (99 USD a year), a "Developer ID Application"
certificate, and `codesign --options runtime` plus `notarytool submit --wait` and `stapler staple` in the release job (the
certificate and an app-specific password would be secrets in an environment like `android-signing`). Not done: the maintainer
chose not to pay for signing on Windows either.

## Not checked

Untested on a Mac so far (the README says so too). Test list: [MACOS-TEST.md](MACOS-TEST.md). CI only proves it compiles, links and passes the unit tests.
