//! The pedal's multichannel driver on Windows (an "ASIO" driver, ASIO being a registered trademark of Steinberg
//! Media Technologies GmbH), used for the assistant's ears. Windows' normal audio path shows only 1 channel in and
//! 2 out for an HX Stomp; this reaches all of them: USB 1/2 (processed sound), USB 5/6 (dry guitar, and the re-amp
//! input that goes through the preset).
//!
//! The driver is a COM object found in the registry and called through its vtable, written in Rust from the
//! interface definition in Steinberg's SDK, which Steinberg offers under the GPL version 3 (ToneStrand is GPL-3.0-or-later).
//! No SDK file is compiled, so no C or C++ compiler is needed. NEVER RUN against a real pedal when this was written.
//!
//! The driver is open only for the seconds of a listening and is closed (buffers disposed, object released) after.

use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tonestrand_core::ears::capture::Capture;
use tonestrand_core::ears::drivers::{candidates, map_for, Map};
use tonestrand_core::ears::progress::{self, Update};
use tonestrand_core::ears::samples::SampleType;
use tonestrand_core::ears::session::{Pair, PairIo};
use windows::core::{Interface, GUID, PCWSTR};
use windows::Win32::System::Com::{
    CoGetClassObject, CoInitializeEx, CoUninitialize, IClassFactory, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ};
use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;

type Fp<T> = unsafe extern "system" fn(*mut c_void) -> T;

/// The driver object's methods, in the order the interface declares them (IUnknown first).
#[repr(C)]
struct Vtbl {
    query_interface: usize,
    add_ref: usize,
    release: Fp<u32>,
    init: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    get_driver_name: usize,
    get_driver_version: usize,
    get_error_message: unsafe extern "system" fn(*mut c_void, *mut u8),
    start: Fp<i32>,
    stop: Fp<i32>,
    get_channels: unsafe extern "system" fn(*mut c_void, *mut i32, *mut i32) -> i32,
    get_latencies: usize,
    get_buffer_size: unsafe extern "system" fn(*mut c_void, *mut i32, *mut i32, *mut i32, *mut i32) -> i32,
    can_sample_rate: usize,
    get_sample_rate: unsafe extern "system" fn(*mut c_void, *mut f64) -> i32,
    set_sample_rate: usize,
    get_clock_sources: usize,
    set_clock_source: usize,
    get_sample_position: usize,
    get_channel_info: unsafe extern "system" fn(*mut c_void, *mut ChannelInfo) -> i32,
    create_buffers: unsafe extern "system" fn(*mut c_void, *mut BufferInfo, i32, i32, *const Callbacks) -> i32,
    dispose_buffers: Fp<i32>,
    control_panel: usize,
    future: usize,
    output_ready: usize,
}

#[repr(C, packed(4))]
struct ChannelInfo {
    channel: i32,
    is_input: i32,
    is_active: i32,
    channel_group: i32,
    sample_type: i32,
    name: [u8; 32],
}

#[repr(C, packed(4))]
#[derive(Clone, Copy)]
struct BufferInfo {
    is_input: i32,
    channel: i32,
    buffers: [*mut c_void; 2],
}

#[repr(C)]
struct Callbacks {
    buffer_switch: extern "system" fn(i32, i32),
    sample_rate_did_change: extern "system" fn(f64),
    asio_message: extern "system" fn(i32, i32, *mut c_void, *mut f64) -> i32,
    buffer_switch_time_info: extern "system" fn(*mut c_void, i32, i32) -> *mut c_void,
}

/// What the driver's callbacks work on (they are plain functions, so it lives in a static).
struct Engine {
    inputs: Vec<BufferInfo>,
    outputs: Vec<BufferInfo>,
    cap: Capture,
    /// Set when a callback hit something it could not handle; the run then ends with an error.
    failed: bool,
}
unsafe impl Send for Engine {}

static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
static BUF_FRAMES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The engine, also if a thread once panicked while holding it (nothing here is left half-changed that matters).
fn engine() -> std::sync::MutexGuard<'static, Option<Engine>> {
    ENGINE.lock().unwrap_or_else(|e| e.into_inner())
}

/// A panic must never cross into the driver's thread (that would end the whole program), so the callback catches it.
extern "system" fn buffer_switch(index: i32, _direct: i32) {
    let r = std::panic::catch_unwind(|| {
        let Ok(mut g) = ENGINE.try_lock() else { return };
        let Some(e) = g.as_mut() else { return };
        let n = BUF_FRAMES.load(std::sync::atomic::Ordering::Relaxed);
        let idx = (index & 1) as usize;
        // On the stack: this runs on the driver's real-time thread, where allocating can stall and drop audio.
        // A take opens four inputs and two outputs at most.
        const MAX: usize = 8;
        let mut ins: [&[u8]; MAX] = [&[]; MAX];
        let mut outs: [&mut [u8]; MAX] = Default::default();
        let (ni, no) = (e.inputs.len().min(MAX), e.outputs.len().min(MAX));
        for (k, (slot, info)) in ins.iter_mut().zip(&e.inputs).enumerate() {
            // SAFETY: the driver gave `n` samples of this type at this address for this callback.
            *slot = unsafe { std::slice::from_raw_parts(info.buffers[idx] as *const u8, n * e.cap.input_width(k)) };
        }
        for (k, (slot, info)) in outs.iter_mut().zip(&e.outputs).enumerate() {
            // SAFETY: as above, for writing.
            *slot = unsafe { std::slice::from_raw_parts_mut(info.buffers[idx] as *mut u8, n * e.cap.output_width(k)) };
        }
        e.cap.process(&ins[..ni], &mut outs[..no], n);
    });
    if r.is_err() {
        if let Ok(mut g) = ENGINE.try_lock() {
            if let Some(e) = g.as_mut() {
                e.failed = true;
            }
        }
    }
}

extern "system" fn sample_rate_did_change(_: f64) {}
extern "system" fn asio_message(selector: i32, value: i32, _: *mut c_void, _: *mut f64) -> i32 {
    match selector {
        1 => (value == 2 || value == 1) as i32, // kAsioSelectorSupported: engine version
        2 => 2,                                 // kAsioEngineVersion
        _ => 0,                                 // no time info, no resets
    }
}
extern "system" fn buffer_switch_time_info(t: *mut c_void, index: i32, direct: i32) -> *mut c_void {
    buffer_switch(index, direct);
    t
}

static CALLBACKS: Callbacks = Callbacks { buffer_switch, sample_rate_did_change, asio_message, buffer_switch_time_info };

pub struct Asio {
    /// The driver's registry name, e.g. "ASIO HX Stomp".
    pub driver: String,
    map: Map,
    obj: *mut c_void,
    created: bool,
    com: bool,
    rate: u32,
    frames: i32,
    ins: usize,
    outs: usize,
    /// How many test sweeps this driver has played (shown as "sweep 1 of 2").
    sweeps: u32,
    in_types: Vec<(SampleType, String)>,
    out_types: Vec<(SampleType, String)>,
}

fn vt(obj: *mut c_void) -> &'static Vtbl {
    // A null object or table would be a driver that did not create its object: stop with a message (the listening
    // helper catches it and tells the assistant) instead of reading address 0.
    assert!(!obj.is_null(), "the audio driver gave no object");
    let table = unsafe { *(obj as *const *const Vtbl) };
    assert!(!table.is_null(), "the audio driver gave no method table");
    // SAFETY: a COM object's first field is a pointer to its vtable, which lives as long as the object.
    unsafe { &*table }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Every registered ASIO driver: (CLSID text, registry name), in registry order. Nothing is loaded.
fn list_drivers() -> Result<Vec<(String, String)>, String> {
    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(wide("SOFTWARE\\ASIO").as_ptr()), 0, KEY_READ, &mut root).is_err() {
            return Err("no multichannel (ASIO) drivers are installed on this computer".into());
        }
        let mut all = Vec::new();
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(root, i, windows::core::PWSTR(name.as_mut_ptr()), &mut len, None, windows::core::PWSTR::null(), None, None)
                .is_err()
            {
                break;
            }
            let key = String::from_utf16_lossy(&name[..len as usize]);
            let mut sub = HKEY::default();
            if RegOpenKeyExW(root, PCWSTR(wide(&key).as_ptr()), 0, KEY_READ, &mut sub).is_ok() {
                let mut buf = [0u16; 128];
                let mut size = (buf.len() * 2) as u32;
                if RegQueryValueExW(sub, PCWSTR(wide("CLSID").as_ptr()), None, None, Some(buf.as_mut_ptr() as *mut u8), Some(&mut size))
                    .is_ok()
                {
                    let n = (size as usize / 2).min(buf.len());
                    all.push((String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_owned(), key));
                }
                let _ = RegCloseKey(sub);
            }
        }
        let _ = RegCloseKey(root);
        Ok(all)
    }
}

fn text(buf: &[u8]) -> String {
    String::from_utf8_lossy(&buf[..buf.iter().position(|&b| b == 0).unwrap_or(buf.len())]).into_owned()
}

impl Asio {
    /// Opens the driver of the connected pedal. `unit_hint` is the audio device's name from the system ("Digital Audio
    /// Interface (Line 6 HX Stomp)"): the driver whose model name it contains is used. Without a hint, each Helix/HX
    /// driver is tried in turn. The error lists what was found and what each attempt said.
    pub fn open(record_dry: bool, play: bool, unit_hint: &str) -> Result<Asio, String> {
        let drivers = list_drivers()?;
        let names: Vec<String> = drivers.iter().map(|d| d.1.clone()).collect();
        let wanted: Vec<&(String, String)> =
            candidates(&names, unit_hint)?.into_iter().filter_map(|n| drivers.iter().find(|d| d.1 == n)).collect();
        let mut tried = Vec::new();
        for (clsid, key) in wanted {
            match Asio::open_one(clsid, key, record_dry, play) {
                Ok(a) => return Ok(a),
                Err(e) => tried.push(format!("{key}: {e}")),
            }
        }
        Err(tried.join("; "))
    }

    fn open_one(clsid: &str, name: &str, record_dry: bool, play: bool) -> Result<Asio, String> {
        let map = map_for(name).ok_or("not a Helix or HX driver")?;
        let name = name.to_owned();
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let mut me = Asio {
                driver: name.clone(),
                map,
                obj: std::ptr::null_mut(),
                created: false,
                com,
                rate: 0,
                frames: 0,
                ins: 0,
                outs: 0,
                sweeps: 0,
                in_types: vec![],
                out_types: vec![],
            };
            let guid =
                windows::Win32::System::Com::CLSIDFromString(PCWSTR(wide(clsid).as_ptr())).map_err(|e| format!("bad driver id: {e}"))?;
            let factory: IClassFactory =
                CoGetClassObject(&guid, CLSCTX_INPROC_SERVER, None).map_err(|e| format!("could not load the driver: {e}"))?;
            // ASIO drivers are asked for their own CLSID as the interface id.
            let mut p: *mut c_void = std::ptr::null_mut();
            let hr = (Interface::vtable(&factory).CreateInstance)(
                Interface::as_raw(&factory),
                std::ptr::null_mut(),
                &guid as *const GUID,
                &mut p,
            );
            if hr.is_err() || p.is_null() {
                return Err(format!("could not create the driver (code 0x{:08X})", hr.0 as u32));
            }
            me.obj = p;
            let v = vt(p);
            if (v.init)(p, GetDesktopWindow().0 as *mut c_void) == 0 {
                let mut msg = [0u8; 128];
                (v.get_error_message)(p, msg.as_mut_ptr());
                let why = text(&msg);
                return Err(format!(
                    "the driver did not start ({}). Is that pedal connected, switched on and not in use by another program?",
                    if why.trim().is_empty() { "it gave no reason".to_owned() } else { why }
                ));
            }
            let (mut ni, mut no) = (0i32, 0i32);
            (v.get_channels)(p, &mut ni, &mut no);
            me.ins = ni as usize;
            me.outs = no as usize;
            let dry = if record_dry { me.map.dry } else { None };
            let reamp = if play {
                Some(me.map.reamp.ok_or("no known re-amp input for this unit, so the test sweep is not possible")?)
            } else {
                None
            };
            let need_in = dry.map_or(me.map.wet[1] + 1, |d| d[1] + 1);
            let need_out = reamp.map_or(0, |r| r[1] + 1);
            if me.ins < need_in || me.outs < need_out {
                return Err(format!("it offers {ni} inputs and {no} outputs, fewer than needed ({need_in} in, {need_out} out)"));
            }
            let mut rate = 0f64;
            (v.get_sample_rate)(p, &mut rate);
            me.rate = rate.round() as u32;
            let (mut mn, mut mx, mut pref, mut gran) = (0i32, 0i32, 0i32, 0i32);
            (v.get_buffer_size)(p, &mut mn, &mut mx, &mut pref, &mut gran);
            me.frames = if pref > 0 { pref } else { mx.max(256) };
            let mut infos: Vec<BufferInfo> = Vec::new();
            let mut ins: Vec<usize> = me.map.wet.to_vec();
            if let Some(d) = dry {
                ins.extend(d);
            }
            for &c in &ins {
                let mut ci = ChannelInfo { channel: c as i32, is_input: 1, is_active: 0, channel_group: 0, sample_type: 0, name: [0; 32] };
                (v.get_channel_info)(p, &mut ci);
                let ty = SampleType::from_asio(ci.sample_type)
                    .ok_or_else(|| format!("its sample format ({}) is not supported", { ci.sample_type }))?;
                me.in_types.push((ty, text(&ci.name)));
                infos.push(BufferInfo { is_input: 1, channel: c as i32, buffers: [std::ptr::null_mut(); 2] });
            }
            for &c in reamp.iter().flatten() {
                let mut ci = ChannelInfo { channel: c as i32, is_input: 0, is_active: 0, channel_group: 0, sample_type: 0, name: [0; 32] };
                (v.get_channel_info)(p, &mut ci);
                let ty = SampleType::from_asio(ci.sample_type)
                    .ok_or_else(|| format!("its sample format ({}) is not supported", { ci.sample_type }))?;
                me.out_types.push((ty, text(&ci.name)));
                infos.push(BufferInfo { is_input: 0, channel: c as i32, buffers: [std::ptr::null_mut(); 2] });
            }
            let r = (v.create_buffers)(p, infos.as_mut_ptr(), infos.len() as i32, me.frames, &CALLBACKS);
            if r != 0 {
                return Err(format!("it refused its buffers (error {r}); another program may be using it"));
            }
            me.created = true;
            BUF_FRAMES.store(me.frames as usize, std::sync::atomic::Ordering::Relaxed);
            let n_in = me.in_types.len();
            *engine() = Some(Engine {
                inputs: infos[..n_in].to_vec(),
                outputs: infos[n_in..].to_vec(),
                cap: Capture::new(me.in_types.iter().map(|t| t.0).collect(), me.out_types.iter().map(|t| t.0).collect()),
                failed: false,
            });
            Ok(me)
        }
    }

    /// Runs for `seconds` (plus what the driver needs) and returns the recorded channels.
    fn run(&mut self, seconds: f64, play: Vec<f32>) -> Result<Vec<Vec<f32>>, String> {
        let target = (seconds * self.rate as f64) as usize;
        let play_len = play.len();
        progress::report(Update::Starting);
        {
            let mut g = engine();
            let e = g.as_mut().ok_or("the driver is not open")?;
            e.failed = false;
            e.cap.start(target, play);
        }
        let v = vt(self.obj);
        // SAFETY: the driver object is alive until `drop`.
        if unsafe { (v.start)(self.obj) } != 0 {
            return Err("the driver would not start".into());
        }
        let t0 = Instant::now();
        let mut done = false;
        let mut said = -1.0;
        self.sweeps += u32::from(play_len > 0);
        let run = if play_len > 0 { self.sweeps } else { 0 };
        let runs = if play_len > 0 { 2 } else { 0 };
        while t0.elapsed() < Duration::from_secs_f64(seconds + 3.0) {
            std::thread::sleep(Duration::from_millis(20));
            if progress::cancelled() {
                unsafe { (v.stop)(self.obj) };
                return Err(progress::CANCELLED.into());
            }
            let (finished, frames) = engine().as_ref().map_or((false, 0), |e| (e.cap.done() || e.failed, e.cap.frames()));
            if finished {
                done = true;
                break;
            }
            // What the driver has really delivered, not the clock: recording is shown only once blocks arrive.
            if frames > 0 {
                let left = ((target.saturating_sub(frames)) as f64 / self.rate as f64 * 5.0).round() / 5.0;
                if (left - said).abs() > 0.01 {
                    said = left;
                    progress::report(Update::Recording { seconds, left, run, runs });
                }
            }
        }
        unsafe { (v.stop)(self.obj) };
        let mut g = engine();
        let e = g.as_mut().ok_or("the driver is not open")?;
        if e.failed {
            return Err("the driver sent audio in a form this program could not handle".into());
        }
        if !done {
            return Err("the driver stopped delivering audio".into());
        }
        Ok(e.cap.take())
    }

    fn pair(&mut self, seconds: f64, play: Vec<f32>) -> Result<Pair, String> {
        let wet_dry = self.run(seconds, play)?;
        progress::report(Update::Measuring);
        let mean = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x + y) * 0.5).collect::<Vec<f32>>();
        let wet = mean(&wet_dry[0], &wet_dry[1]);
        let (dry, dry_from) = if wet_dry.len() >= 4 {
            // A guitar is usually mono: take the louder of the two dry channels, not their mean (which would read 6 dB low).
            let e = |v: &[f32]| v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>();
            let k = if e(&wet_dry[3]) > e(&wet_dry[2]) { 3 } else { 2 };
            (Some(wet_dry[k].clone()), self.in_types[k].1.clone())
        } else {
            (None, String::new())
        };
        let played_to = self.out_types.iter().map(|t| t.1.clone()).collect::<Vec<_>>().join(" + ");
        Ok(Pair {
            wet,
            dry,
            sample_rate: self.rate,
            wet_from: format!("{} + {}", self.in_types[0].1, self.in_types[1].1),
            dry_from,
            played_to,
        })
    }
}

impl PairIo for Asio {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn record_pair(&mut self, seconds: f64) -> Result<Pair, String> {
        self.pair(seconds, Vec::new())
    }
    fn play_and_record_pair(&mut self, signal: &[f32]) -> Result<Pair, String> {
        let secs = signal.len() as f64 / self.rate as f64 + 0.5;
        self.pair(secs, signal.to_vec())
    }
}

impl Drop for Asio {
    fn drop(&mut self) {
        if !self.obj.is_null() {
            let v = vt(self.obj);
            // SAFETY: closing in the order the driver expects: stop, dispose buffers, release.
            unsafe {
                (v.stop)(self.obj);
                if self.created {
                    (v.dispose_buffers)(self.obj);
                }
                (v.release)(self.obj);
            }
        }
        *engine() = None;
        if self.com {
            unsafe { CoUninitialize() };
        }
    }
}

/// Whether a driver for a Helix or HX pedal is registered (reads the registry only).
pub fn available() -> bool {
    list_drivers().is_ok_and(|d| d.iter().any(|(_, k)| map_for(k).is_some()))
}
