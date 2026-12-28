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

/// The preset just loaded: the same, but the snapshot the pedal reports is read until it stops changing. Right after a
/// load the pedal can still hand over the snapshot it was on before while the knobs are already the new preset's
/// (seen with a preset loaded while another snapshot was selected), and a copy with that index shows one snapshot's
/// name over another snapshot's values.
pub(super) fn read_loaded(s: &mut Session, send: &dyn Fn(Event)) -> Result<Loaded, String> {
    read_live_with(s, send, Purpose::Edit, true)
}

/// A preset that came to be the loaded one without this app asking (picked on the pedal, or found at connect): followed
/// the same way, with the snapshot settled.
pub(super) fn read_followed_loaded(s: &mut Session, send: &dyn Fn(Event)) -> Result<Loaded, String> {
    read_live_with(s, send, Purpose::Follow, true)
}

/// The loaded preset read again after the pedal reported a change in its chain (or an edit failed): the same preset, its
/// edits still in it.
pub(super) fn read_reread(s: &mut Session, send: &dyn Fn(Event)) -> Result<Loaded, String> {
    read_live_as(s, send, Purpose::Reread)
}

/// The same for a copy that no edit of this app asked for.
pub(super) fn read_followed(s: &mut Session, send: &dyn Fn(Event)) -> Result<Loaded, String> {
    read_live_as(s, send, Purpose::Follow)
}

fn read_live_as(s: &mut Session, send: &dyn Fn(Event), purpose: Purpose) -> Result<Loaded, String> {
    read_live_with(s, send, purpose, false)
}

/// How often and how far apart the snapshot is read again after a load.
const SETTLE_READS: usize = 5;
const SETTLE_GAP: std::time::Duration = std::time::Duration::from_millis(120);

fn read_live_with(s: &mut Session, send: &dyn Fn(Event), purpose: Purpose, settle: bool) -> Result<Loaded, String> {
    // The preset and which preset it is take two requests; when the unit moved to another preset in between,
    // the pair doesn't belong together, so read again.
    let mut tries = 0;
    let (mut blob, sl, idx, name) = loop {
        let before = s.preset_info().map_err(|e| e.to_string())?;
        let blob = s.read_current().map_err(|e| e.to_string())?;
        let (sl, idx, name) = s.preset_info().map_err(|e| e.to_string())?;
        tries += 1;
        if (before.0, before.1) == (sl, idx) || tries >= 3 {
            break (blob, sl, idx, name);
        }
    };
    if settle {
        // The snapshot a load ends on is the one the slot stores. Read until the pedal says that one and says it twice
        // in a row (or, when the slot can't be read, until the document is consistent and stable); give up after a
        // while and say so, without treating a slot that is stored inconsistent as an error.
        let parse = |b: &[u8]| crate::devpreset::DevicePreset::parse(b).ok();
        let stored = s.fetch_slot(sl.max(0), idx).ok().flatten().and_then(|b| parse(&b)).map(|d| d.current_snapshot());
        let mut prev: Option<usize> = None;
        let mut last_ok = false;
        for _ in 0..SETTLE_READS {
            let doc = parse(&blob);
            let cur = doc.as_ref().map(|d| d.current_snapshot());
            let good = match (stored, &doc) {
                (Some(st), _) => cur == Some(st),
                (None, Some(d)) => d.snapshot_value_mismatches().is_empty(),
                _ => false,
            };
            last_ok = good;
            if good && prev == cur {
                break;
            }
            prev = cur;
            std::thread::sleep(SETTLE_GAP);
            let Ok(again) = s.read_current() else { break };
            blob = again;
        }
        if let (false, Some(st)) = (last_ok, stored) {
            let shown = parse(&blob).map(|d| d.current_snapshot() + 1).unwrap_or(0);
            send(Event::Info(format!(
                "The pedal reports snapshot {shown} but the preset is stored on snapshot {}: the snapshot shown may not be right. Pick a snapshot to be sure.",
                st + 1
            )));
        }
    }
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
