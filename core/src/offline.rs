//! "Offline" mode for test builds that an inspector drives (the `inspect` feature of the app; see docs/INSPECTION.md).
//!
//! Once [`go`] has been called, nothing in this process opens a USB pedal, a connection to a ToneStrand Box or an HTTP
//! request to a Box, and settings are no longer written. Nothing in a normal build calls [`go`], so everything here
//! stays inert there. The checks sit at the lowest level (the wire and the Box HTTP clients), not in the window code,
//! so a path nobody thought of still cannot reach a pedal.

#[cfg(not(test))]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(test))]
static OFFLINE: AtomicBool = AtomicBool::new(false);

/// From now on this process never talks to a pedal or a Box and never saves settings. Cannot be undone.
pub fn go() {
    #[cfg(test)]
    TEST_OFFLINE.with(|f| f.set(true));
    #[cfg(not(test))]
    OFFLINE.store(true, Ordering::SeqCst);
}

// In the crate's own tests the switch is per thread, so a test that turns it on cannot make another one refuse.
#[cfg(test)]
thread_local! {
    static TEST_OFFLINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether [`go`] has been called.
pub fn is_offline() -> bool {
    #[cfg(test)]
    return TEST_OFFLINE.with(|f| f.get());
    #[cfg(not(test))]
    OFFLINE.load(Ordering::SeqCst)
}

/// The refusal that the pedal and Box openers give.
pub const REFUSAL: &str = "this is an inspection test build without a pedal: it never connects to one";

/// Name lookups for a Box's HTTP client: every one fails once offline, so a request never leaves the computer.
#[derive(Debug)]
pub struct BoxResolver;

impl ureq::Resolver for BoxResolver {
    fn resolve(&self, netloc: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
        use std::net::ToSocketAddrs;
        if is_offline() {
            return Err(std::io::Error::other(REFUSAL));
        }
        netloc.to_socket_addrs().map(|a| a.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ureq::Resolver;

    #[test]
    fn the_resolver_refuses_once_offline_and_the_wire_openers_too() {
        // The flag is per thread in tests (see TEST_OFFLINE).
        assert!(!is_offline());
        assert!(BoxResolver.resolve("127.0.0.1:80").is_ok());
        go();
        assert!(is_offline());
        assert!(BoxResolver.resolve("127.0.0.1:80").is_err());
        assert!(crate::wire::list_usb_pedals().is_empty());
        assert_eq!(crate::wire::BoxWire::open("127.0.0.1:9", "t", "x").err().as_deref(), Some(REFUSAL));
        assert_eq!(crate::wire::UsbWire::open(0x1234).err().as_deref(), Some(REFUSAL));
    }
}
