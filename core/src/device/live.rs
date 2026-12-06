use super::*;
use crate::session::Session;

/// Which preset the pedal had loaded when it was last read: the setlist counts too, as the same index in another
/// setlist is another preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Loaded {
    pub(super) setlist: i64,
    pub(super) index: i64,
}

pub(super) fn refresh(s: &mut Session, send: &dyn Fn(Event)) -> Result<i64, String> {
    let setlists = s.setlists().map_err(|e| e.to_string())?;
    let (setlist, index, name) = s.preset_info().map_err(|e| e.to_string())?;
    let setlist = setlist.max(0);
    send(Event::Setlists(setlists));
    let presets = s.presets(setlist).map_err(|e| e.to_string())?;
    send(Event::Presets(setlist, presets));
    send(Event::Current(setlist, index, name));
    Ok(setlist)
}

/// Read the playing preset and hand it to the window as the live document.
pub(super) fn read_live(s: &mut Session, send: &dyn Fn(Event)) -> Result<Loaded, String> {
    read_live_as(s, send, Purpose::Edit)
}

/// The same for a copy that no edit of this app asked for.
pub(super) fn read_followed(s: &mut Session, send: &dyn Fn(Event)) -> Result<Loaded, String> {
    read_live_as(s, send, Purpose::Follow)
}

fn read_live_as(s: &mut Session, send: &dyn Fn(Event), purpose: Purpose) -> Result<Loaded, String> {
    // The preset and which preset it is take two requests; when the unit moved to another preset in between,
    // the pair doesn't belong together, so read again.
    let mut tries = 0;
    let (blob, sl, idx, name) = loop {
        let before = s.preset_info().map_err(|e| e.to_string())?;
        let blob = s.read_current().map_err(|e| e.to_string())?;
        let (sl, idx, name) = s.preset_info().map_err(|e| e.to_string())?;
        tries += 1;
        if (before.0, before.1) == (sl, idx) || tries >= 3 {
            break (blob, sl, idx, name);
        }
    };
    send(Event::Current(sl.max(0), idx, name));
    send(Event::Document { setlist: sl.max(0), index: idx, live: true, purpose, blob: Some(blob) });
    Ok(Loaded { setlist: sl.max(0), index: idx })
}

/// After a write into a slot: when that slot is the one loaded on the pedal, the live tab
/// has to show what is there now, not what was loaded before.
pub(super) fn follow_write(s: &mut Session, send: &dyn Fn(Event), setlist: i64, index: i64, last: &mut Loaded) {
    if let Ok((sl, idx, _)) = s.preset_info() {
        if sl.max(0) == setlist && idx == index {
            if let Ok(i) = read_followed(s, send) {
                *last = i;
            }
        }
    }
}
