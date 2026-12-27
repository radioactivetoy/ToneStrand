//! An empty stand-in for `accesskit_unix` 0.24.2. See "Patched crates" in docs/BUILDING.md.
//!
//! ToneStrand does not switch the screen reader link on for Linux (Cargo.toml), because the real crate needs zbus 5
//! (RUSTSEC-2026-0724). `accesskit_winit` lists `accesskit_unix` as an optional Linux dependency, which would put zbus
//! and its friends into Cargo.lock although no build uses them; this crate takes their place. If someone switches
//! `accesskit` on for Linux without removing the patch, `accesskit_winit` fails to compile, which is the intended signal.
