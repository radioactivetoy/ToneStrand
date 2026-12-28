//! Turning a .hlx preset into the pedal's own document.

use super::controllers::FootswitchEntry;
use super::*;

/// A footswitch LED colour as the pedal stores it: lit or dim variant of the colour.
fn led_colour(c: i64, lit: bool) -> i64 {
    const PAIRS: [(i64, i64); 10] = [
        (0xd0af00, 525824),
        (0xff0003, 786434),
        (3277055, 196619),
        (458496, 67840),
        (13055, 1037),
        (0xff2d00, 1049600),
        (8716032, 527360),
        (65408, 3334),
        (7077838, 462860),
        (0xff0028, 720903),
    ];
    for (on, off) in PAIRS {
        if c == on || c == off {
            return if lit { on } else { off };
        }
    }
    let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
    if lit || r.max(g).max(b) < 64 {
        return c;
    }
    let d = |x: i64| (x as f64 / 21.0).round() as i64;
    (d(r) << 16) | (d(g) << 8) | d(b)
}

/// A controller's min/max as the pedal stores it for the knob's type.
fn typed_bound(v: Option<&serde_json::Value>, vt: i64, default: f64) -> Value {
    match v {
        Some(serde_json::Value::Bool(b)) => Value::Bool(*b),
        Some(serde_json::Value::Number(n)) => {
            let x = n.as_f64().unwrap_or(default);
            if vt == 0 {
                Value::int(x.round() as i64)
            } else {
                Value::F32(x as f32)
            }
        }
        _ => {
            if vt == 0 {
                Value::int(default.round() as i64)
            } else {
                Value::F32(default as f32)
            }
        }
    }
}

/// One knob assigned to a controller, in the pedal's order.
struct Assign {
    controller: i64,
    dsp: i64,
    slot: usize,
    key: String,
    param: String,
    index: usize,
    vt: i64,
    trails: bool,
    cab: bool,
    cfg: serde_json::Map<String, serde_json::Value>,
}

/// A .hlx knob value as the pedal stores it for that knob's type.
fn knob_value(v: Option<&serde_json::Value>, vt: i64, default: f64) -> Value {
    let n = match v {
        Some(serde_json::Value::Bool(b)) => *b as u8 as f64,
        Some(serde_json::Value::Number(x)) => x.as_f64().unwrap_or(default),
        _ => default,
    };
    match vt {
        2 => Value::Bool(n != 0.0),
        0 => Value::int(n.round() as i64),
        _ => Value::F32(n as f32),
    }
}

impl DevicePreset {
    /// Turn a .hlx preset into the pedal's own document, starting from `template`
    /// (a preset read from the same pedal, so the document has its firmware's shape).
    ///
    /// The pedal's document layout: a path
    /// of `c` columns has `2c + 4` slots: input 0, lane A at 1..=c, output c+1,
    /// split c+2, lane B from c+3, merge 2c+3; a split or merge attaches before
    /// main-lane slot `@position + 1`. Blocks, their cabs, knob values and on/off,
    /// split and merge points, the split's type, split and merge knobs, tempo, snapshot names and on/offs, controllers with
    /// their snapshot values, footswitches and the Command Center are carried over. What can't be is listed in the notes.
    pub fn from_hlx(template: &DevicePreset, doc: &serde_json::Value, cat: &Catalog) -> Result<(DevicePreset, Vec<String>), String> {
        let mut out = template.clone();
        let mut notes = Vec::new();
        // (dsp, block key, slot, model, is a cab) of every block and paired cab placed, for the controllers.
        let mut placed: Vec<(i64, String, usize, i64, bool)> = Vec::new();
        let blocks = crate::hlx::blocks(doc);
        for dsp in crate::hlx::dsps(doc) {
            let d: i64 = dsp.trim_start_matches("dsp").parse().unwrap_or(0);
            let pk = key::PATH0 + d;
            let on_path: Vec<&crate::hlx::HlxBlock> = blocks.iter().filter(|b| b.dsp == dsp && b.key.starts_with("block")).collect();
            let Some(len) = out.tone.at(&[pk, key::SLOTS]).and_then(Value::as_array).map(|a| a.len()) else {
                if !on_path.is_empty() {
                    return Err(format!("it uses Path {} ({} blocks), and this pedal has no such path", d + 1, on_path.len()));
                }
                continue;
            };
            if len < 6 || (len - 4) % 2 != 0 {
                return Err(format!("this pedal's path has {len} slots, a layout this app doesn't know"));
            }
            let columns = (len - 4) / 2;
            let (row_a, split_at, row_b, join_at) = (1, columns + 2, columns + 3, 2 * columns + 3);
            // Start from empty lanes.
            for i in (row_a..row_a + columns).chain(row_b..row_b + columns) {
                out.clear_slot(pk, i);
            }
            for b in &on_path {
                let pos = b.position.max(0) as usize;
                if pos >= columns {
                    notes.push(format!("{} sits at position {} beyond this pedal's {columns}; left out.", b.model, pos + 1));
                    continue;
                }
                let slot = if b.path == 1 { row_b } else { row_a } + pos;
                let obj = crate::hlx::block(doc, b).cloned().unwrap_or_default();
                let stereo = obj.get("@stereo").and_then(serde_json::Value::as_bool).unwrap_or(false);
                let Some(model) = cat.number_for_hlx(&b.model, stereo) else {
                    notes.push(format!("{} isn't in this pedal's effect list; left out.", b.model));
                    continue;
                };
                if !cat.allowed_on(&b.model, crate::snapshots::device(doc)) {
                    notes.push(format!("{} may not be available on this unit.", cat.model_name(model)));
                }
                let cab_obj = obj
                    .get("@cab")
                    .and_then(serde_json::Value::as_str)
                    .and_then(|k| doc.pointer(&format!("/data/tone/{dsp}/{k}")))
                    .cloned();
                let cab = cab_obj
                    .as_ref()
                    .and_then(|c| c.get("@model"))
                    .and_then(serde_json::Value::as_str)
                    .and_then(|m| cat.number_for_hlx(m, false));
                out.place_model(cat, pk, slot, model, cab);
                placed.push((d, b.key.clone(), slot, model, false));
                if let (Some(c), Some(k)) = (cab, obj.get("@cab").and_then(serde_json::Value::as_str)) {
                    placed.push((d, k.to_owned(), slot, c, true));
                }
                for (i, (id, vt, def)) in cat.default_values(model).into_iter().enumerate() {
                    out.set_value(pk, slot, i, knob_value(obj.get(&id), vt, def));
                }
                // The value after the listed knobs (a delay's or reverb's Trails), when the file has it.
                if let Some((i, id, vt, def)) = cat.hidden_value(model).filter(|h| obj.contains_key(&h.1)) {
                    out.set_value(pk, slot, i, knob_value(obj.get(&id), vt, def));
                }
                if let (Some(c), Some(cobj)) = (cab, cab_obj.as_ref()) {
                    for (i, (id, vt, def)) in cat.default_values(c).into_iter().enumerate() {
                        out.set_paired_value(pk, slot, i, knob_value(cobj.get(&id), vt, def));
                    }
                    // A single cab's Mic.
                    if let Some((i, id, vt, def)) = cat.hidden_value(c).filter(|h| cobj.get(&h.1).is_some()) {
                        out.set_paired_value(pk, slot, i, knob_value(cobj.get(&id), vt, def));
                    }
                }
                let on = obj.get("@enabled").and_then(serde_json::Value::as_bool).unwrap_or(true);
                out.set_enabled(pk, slot, on);
                // Each snapshot's own on/off for this block (snapshotN/blocks/dspX/blockY in the .hlx).
                let wire = (20 * (pk - key::PATH0) + slot as i64).max(0) as usize;
                for i in 0..out.snapshot_names().len() {
                    let state = doc.pointer(&format!("/data/tone/snapshot{i}/blocks/{dsp}/{}", b.key)).and_then(serde_json::Value::as_bool);
                    if let Some(state) = state {
                        out.set_snapshot_enabled(i, wire, state);
                    }
                }
            }
            // Split and merge points.
            let tone = format!("/data/tone/{dsp}");
            let pos_of = |k: &str| doc.pointer(&format!("{tone}/{k}/@position")).and_then(serde_json::Value::as_i64);
            // The split sits before a main-lane slot (at most the last one), the merge before
            // one or at the end; a file from a longer path is held to this pedal's columns.
            let cols = columns as i64;
            let split_attach = (pos_of("split").unwrap_or(0) + 1).clamp(1, cols);
            let join_attach = (pos_of("join").unwrap_or(cols) + 1).clamp(split_attach, cols + 1);
            if (pos_of("split").unwrap_or(0) + 1 > cols) || (pos_of("join").unwrap_or(cols) + 1 > cols + 1) {
                notes.push(format!("Path {}'s split or merge sat beyond this pedal's {columns} places; moved to the end.", d + 1));
            }
            for (at, attach) in [(split_at, split_attach), (join_at, join_attach)] {
                if out.attach(pk, at).is_some() {
                    out.set_attach(pk, at, attach);
                }
            }
            // What the split and the merge are, and their knobs.
            for (name, slot) in [("split", split_at), ("join", join_at)] {
                let Some(obj) = doc.pointer(&format!("{tone}/{name}")).and_then(serde_json::Value::as_object) else { continue };
                let Some(symbol) = obj.get("@model").and_then(serde_json::Value::as_str) else { continue };
                let Some(model) = cat.number_for_hlx(symbol, false) else {
                    notes.push(format!("Path {}'s {name} ({symbol}) isn't in this pedal's effect list; left as it was.", d + 1));
                    continue;
                };
                out.set_routing_model(cat, pk, slot, model);
                for (i, (id, vt, def)) in cat.default_values(model).into_iter().enumerate() {
                    out.set_value(pk, slot, i, knob_value(obj.get(&id), vt, def));
                }
            }
            // The path's input and output: where the sound comes from and goes, and their knobs.
            let (hlx_fam, pedal_fam) = (crate::snapshots::family(doc), crate::snapshots::family_of_device(template.guess_device()));
            for (sec, input, slot) in [("inputA", true, 0usize), ("outputA", false, columns + 1)] {
                let Some(obj) = doc.pointer(&format!("{tone}/{sec}")).and_then(serde_json::Value::as_object) else { continue };
                let route = obj.get(if input { "@input" } else { "@output" }).and_then(serde_json::Value::as_i64);
                if let (Some(v), Some(_)) = (route, out.io_route(pk, slot)) {
                    let (nv, exact) = crate::routes::map_route(hlx_fam, pedal_fam, input, v);
                    out.set_io_route(pk, slot, nv);
                    if !exact {
                        let was = crate::routes::route_name(hlx_fam, input, v).map(str::to_owned).unwrap_or(format!("route {v}"));
                        let now = crate::routes::route_name(pedal_fam, input, nv).unwrap_or("the main one");
                        let what = if input { "input" } else { "output" };
                        notes.push(format!("Path {} {what}: \"{was}\" isn't on this pedal; set to \"{now}\".", d + 1));
                    }
                }
                let knobs: &[(usize, &str, i64)] =
                    if input { &[(0, "noiseGate", 2), (1, "threshold", 1), (2, "decay", 1)] } else { &[(0, "pan", 1), (1, "gain", 1)] };
                for (i, id, vt) in knobs {
                    if let Some(v) = obj.get(*id) {
                        out.set_value(pk, slot, *i, knob_value(Some(v), *vt, 0.0));
                    }
                }
            }
            // A split whose lanes don't merge again: lane B's own output, with its route, pan and level.
            if !crate::hlx::lanes_merge(doc, &dsp) {
                if let (Some(r), Some(_)) = (crate::hlx::output_route(doc, &dsp, true), out.lane_b_output(pk)) {
                    let (nv, exact) = crate::routes::map_route(hlx_fam, pedal_fam, false, r);
                    out.set_lane_b_output(pk, nv);
                    if !exact {
                        notes.push(format!("Path {}'s lane B output isn't on this pedal; set to the main one.", d + 1));
                    }
                    for (i, id) in ["pan", "gain"].iter().enumerate() {
                        if let Some(v) = doc.pointer(&format!("{tone}/outputB/{id}")) {
                            out.set_lane_b_value(pk, i, knob_value(Some(v), 1, 0.0));
                        }
                    }
                }
            }
            out.sync_split_active(pk);
        }
        if let Some(t) = doc.pointer("/data/tone/global/@tempo").and_then(serde_json::Value::as_f64) {
            out.set_tempo(t);
            // The pedal also keeps a tempo per snapshot: the file's tempo goes into all of them, so
            // changing snapshots doesn't bring back the template's tempo.
            if let Some(Value::Array(snaps, _)) = out.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
                for v in snaps.iter_mut().filter_map(|s| s.get_mut(5)) {
                    if matches!(v, Value::F32(_)) {
                        *v = Value::F32(t.clamp(20.0, 250.0) as f32);
                    }
                }
            }
        }
        // The guitar input impedance and pad: preset settings on the pedal, preset globals in the file
        // (the same numbering: 0 Auto .. 8 1M, and 0 Global / 1 Off / 2 On).
        for (name, field) in [("@guitarinputZ", key::GUITAR_IN_Z), ("@guitarpad", key::GUITAR_PAD)] {
            if let Some(v) = doc.pointer(&format!("/data/tone/global/{name}")).and_then(serde_json::Value::as_i64) {
                if out.setting_int(field) != Some(v) && !out.set_setting_int(field, v) {
                    notes.push(format!("{name} has no place in this pedal's preset; left out."));
                }
            }
        }
        let n = out.snapshot_names().len();
        for (i, name) in crate::snapshots::list(doc) {
            if i < n && !name.is_empty() {
                out.set_snapshot_name(i, &name);
            }
        }
        // The file's current snapshot (the blocks and knobs above are as the file has them for it).
        let cur = crate::snapshots::current(doc);
        if cur < n && cur != out.current_snapshot() {
            if let Some(v) = out.tone.at_mut(&[key::SNAPSHOT_SECTION, 6]) {
                *v = Value::int(cur as i64);
            }
        }
        out.apply_hlx_controllers(doc, cat, &placed, &mut notes);
        out.apply_hlx_commands(doc, &mut notes);
        Ok((out, notes))
    }

    /// Controllers, per-snapshot knob values and footswitches from a .hlx, laid out
    /// as the pedal keeps them (tone key 4 = controllers, key 3 =
    /// footswitches, each snapshot's field 2 = values of the assigned knobs).
    fn apply_hlx_controllers(
        &mut self,
        doc: &serde_json::Value,
        cat: &Catalog,
        placed: &[(i64, String, usize, i64, bool)],
        notes: &mut Vec<String>,
    ) {
        let fam = crate::snapshots::family(doc);
        // Every knob on a controller.
        let mut list: Vec<Assign> = Vec::new();
        if let Some(ctl) = doc.pointer("/data/tone/controller").and_then(serde_json::Value::as_object) {
            for (dsp_key, blocks) in ctl {
                let Some(d) = dsp_key.strip_prefix("dsp").and_then(|n| n.parse::<i64>().ok()) else {
                    notes.push(format!("Controllers on {dsp_key} aren't carried over yet."));
                    continue;
                };
                let Some(blocks) = blocks.as_object() else { continue };
                for (key, knobs) in blocks {
                    let Some((_, _, slot, model, is_cab)) = placed.iter().find(|p| p.0 == d && &p.1 == key) else {
                        notes.push(format!("Controllers on {key} (not an effect block) aren't carried over yet."));
                        continue;
                    };
                    let params = cat.default_values(*model);
                    let Some(knobs) = knobs.as_object() else { continue };
                    for (param, cfg) in knobs {
                        let Some(cfg) = cfg.as_object() else { continue };
                        let Some(controller) = cfg.get("@controller").and_then(serde_json::Value::as_i64) else { continue };
                        let trails = param == "@trails";
                        let (index, vt) = if trails {
                            (0, 2)
                        } else if let Some(i) = params.iter().position(|p| &p.0 == param) {
                            (i, params[i].1)
                        } else {
                            notes.push(format!(
                                "{}'s {param} has no place on the pedal; its controller was left out.",
                                cat.model_name(*model)
                            ));
                            continue;
                        };
                        list.push(Assign {
                            controller,
                            dsp: d,
                            slot: *slot,
                            key: key.clone(),
                            param: param.clone(),
                            index,
                            vt,
                            trails,
                            cab: *is_cab,
                            cfg: cfg.clone(),
                        });
                    }
                }
            }
        }
        list.sort_by(|a, b| {
            a.controller
                .cmp(&b.controller)
                .then((1000 * a.dsp + a.slot as i64).cmp(&(1000 * b.dsp + b.slot as i64)))
                .then(a.param.cmp(&b.param))
        });

        // Tone key 4: per controller number, its knobs.
        if let Some(Value::Array(table, fmt)) = self.tone.get(4).cloned() {
            let mut table: Vec<Value> = vec![Value::Nil; table.len()];
            for (t, a) in list.iter().enumerate() {
                let Some(row) = table.get_mut(a.controller as usize) else {
                    notes.push(format!("Controller {} has no place on this pedal; left out.", a.controller));
                    continue;
                };
                let cc = a.cfg.get("@cc").and_then(serde_json::Value::as_i64).unwrap_or(4);
                let rec = Value::map(vec![
                    (0, Value::int(t as i64)),
                    (
                        1,
                        Value::map(vec![
                            (0, Value::int(a.controller)),
                            (1, Value::int(cc)),
                            (2, typed_bound(a.cfg.get("@min"), a.vt, 0.0)),
                            (3, typed_bound(a.cfg.get("@max"), a.vt, 1.0)),
                            (4, Value::int(0)),
                            (5, Value::int(20 * a.dsp + a.slot as i64)),
                            (
                                6,
                                Value::map(vec![
                                    (28, Value::int(a.cab as i64)),
                                    (29, Value::int(a.index as i64)),
                                    (41, Value::Bool(a.trails)),
                                ]),
                            ),
                            (7, Value::int(0)),
                            (13, Value::Bool(a.cfg.get("@snapshot_disable").and_then(serde_json::Value::as_bool).unwrap_or(false))),
                        ]),
                    ),
                ]);
                match row {
                    Value::Array(items, _) => items.push(rec),
                    _ => *row = Value::Array(vec![rec], crate::msgpack::AUTO),
                }
            }
            if let Some(slot) = self.tone.get_mut(4) {
                *slot = Value::Array(table, fmt);
            }
        } else if !list.is_empty() {
            notes.push("This pedal's preset has no controller table; controllers were left out.".into());
        }

        self.count_assignments();

        // Each snapshot's values for the assigned knobs (field 2: [footswitch on, which, value] x 64).
        let snaps = self.snapshot_names().len();
        if let Some(Value::Array(snap_list, _)) = self.tone.at_mut(&[key::SNAPSHOT_SECTION, key::SNAPSHOTS]) {
            for (i, snap) in snap_list.iter_mut().enumerate().take(snaps) {
                let mut f: Vec<Value> =
                    (0..64).map(|_| Value::Array(vec![Value::Bool(false), Value::int(64), Value::Nil], crate::msgpack::AUTO)).collect();
                for (t, a) in list.iter().enumerate() {
                    let p = t;
                    if p >= 64 {
                        break;
                    }
                    let s = doc.pointer(&format!("/data/tone/snapshot{i}/controllers/dsp{}/{}/{}", a.dsp, a.key, a.param));
                    let on = s.and_then(|v| v.get("@fs_enabled")).and_then(serde_json::Value::as_bool).unwrap_or(false);
                    let value = match s.and_then(|v| v.get("@value")) {
                        Some(serde_json::Value::Bool(b)) => Value::Bool(*b),
                        Some(serde_json::Value::Number(n)) => {
                            let x = n.as_f64().unwrap_or(0.0);
                            if a.vt == 0 {
                                Value::int(x.round() as i64)
                            } else {
                                Value::F32(x as f32)
                            }
                        }
                        _ => Value::Nil,
                    };
                    f[p] = Value::Array(vec![Value::Bool(on), Value::int(t as i64), value], crate::msgpack::AUTO);
                }
                if let Some(slot) = snap.get_mut(2) {
                    *slot = Value::Array(f, crate::msgpack::AUTO);
                }
            }
        }

        // Tone key 3: footswitches (block bypass, and knobs on a footswitch).
        let Some(switches) = self.tone.at(&[3, 8]).and_then(Value::as_array).map(|a| a.len()) else { return };
        // (sort keys: primary flag, kind order, ordinal), record
        let mut per: Vec<Vec<FootswitchEntry>> = vec![Vec::new(); switches];
        let wrap = |n: &serde_json::Map<String, serde_json::Value>, inner: Value| -> Vec<(i64, Value)> {
            let custom = n.get("@fs_customlabel").and_then(serde_json::Value::as_str).unwrap_or("").to_owned();
            let colour = n.get("@fs_customcolor").and_then(serde_json::Value::as_i64).unwrap_or(0);
            vec![
                (10, Value::int(if n.get("@fs_primary").and_then(serde_json::Value::as_bool) == Some(true) { 0 } else { 1 })),
                (11, inner),
                (12, Value::Bool(n.get("@fs_momentary").and_then(serde_json::Value::as_bool).unwrap_or(false))),
                (13, Value::Bool(!custom.is_empty())),
                (14, Value::str(&format!("{custom}\0"))),
                (15, Value::Bool(colour != 0)),
                (16, Value::int(colour)),
            ]
        };
        if let Some(fs) = doc.pointer("/data/tone/footswitch").and_then(serde_json::Value::as_object) {
            for (dsp_key, blocks) in fs {
                let d: i64 = dsp_key.trim_start_matches("dsp").parse().unwrap_or(0);
                let Some(blocks) = blocks.as_object() else { continue };
                for (key, n) in blocks {
                    let Some(n) = n.as_object() else { continue };
                    if n.get("@fs_label").and_then(serde_json::Value::as_str).is_none() {
                        // A block's on/off on an expression pedal: not carried yet, and said so.
                        notes.push(format!("{key}'s on/off on an expression pedal isn't carried over yet; left out."));
                        continue;
                    }
                    let Some((_, _, slot, _, _)) = placed.iter().find(|p| p.0 == d && &p.1 == key && !p.4) else { continue };
                    let Some(index) = n.get("@fs_index").and_then(serde_json::Value::as_i64) else { continue };
                    if index < 1 || index as usize > switches {
                        notes.push(format!("{key} is on footswitch {index}, which this pedal doesn't have; left out."));
                        continue;
                    }
                    let enabled = n.get("@fs_enabled").and_then(serde_json::Value::as_bool).unwrap_or(false);
                    let led = n.get("@fs_ledcolor").and_then(serde_json::Value::as_i64).unwrap_or(0);
                    let led = if n.get("@fs_customcolor").and_then(serde_json::Value::as_i64).unwrap_or(0) != 0 {
                        led
                    } else {
                        led_colour(led, enabled)
                    };
                    let ordinal = 20 * d + *slot as i64;
                    let inner = Value::map(vec![
                        (0, Value::int(1)),
                        (5, Value::str(&format!("{}\0", n.get("@fs_label").and_then(serde_json::Value::as_str).unwrap_or("")))),
                        (6, Value::int(led)),
                        (7, Value::Bool(enabled)),
                        (8, Value::int(ordinal)),
                        (2, Value::int(0)),
                    ]);
                    let primary = if n.get("@fs_primary").and_then(serde_json::Value::as_bool) == Some(true) { 0 } else { 1 };
                    per[index as usize - 1].push(((primary, 1, ordinal), wrap(n, inner)));
                }
            }
        }
        // Knobs on a footswitch (controller numbers fs_first.. are the switches).
        for a in &list {
            let n = a.controller - fam.fs_first + 1;
            if a.controller < fam.fs_first
                || n < 1
                || n as usize > switches
                || a.cfg.get("@fs_label").and_then(serde_json::Value::as_str).is_none()
            {
                continue;
            }
            let ordinal = 20 * a.dsp + a.slot as i64;
            let inner = Value::map(vec![
                (0, Value::int(2)),
                (5, Value::str(&format!("{}\0", a.cfg.get("@fs_label").and_then(serde_json::Value::as_str).unwrap_or("")))),
                (6, Value::int(a.cfg.get("@fs_ledcolor").and_then(serde_json::Value::as_i64).unwrap_or(0))),
                (7, Value::Bool(a.cfg.get("@fs_enabled").and_then(serde_json::Value::as_bool).unwrap_or(false))),
                (8, Value::int(ordinal)),
                (2, Value::int(0)),
                (9, Value::map(vec![(28, Value::int(a.cab as i64)), (29, Value::int(a.index as i64)), (41, Value::Bool(a.trails))])),
            ]);
            let primary = if a.cfg.get("@fs_primary").and_then(serde_json::Value::as_bool) == Some(true) { 0 } else { 1 };
            per[n as usize - 1].push(((primary, 2, ordinal), wrap(&a.cfg, inner)));
        }
        let table: Vec<Value> = per
            .into_iter()
            .map(|mut recs| {
                if recs.is_empty() {
                    return Value::Nil;
                }
                recs.sort_by_key(|r| r.0);
                let items = recs
                    .into_iter()
                    .enumerate()
                    .map(|(i, (_, mut fields))| {
                        fields[0] = (10, Value::int(i as i64));
                        Value::map(fields)
                    })
                    .collect();
                Value::Array(items, crate::msgpack::AUTO)
            })
            .collect();
        if let Some(t) = self.tone.at_mut(&[3, 8]) {
            *t = Value::Array(table, crate::msgpack::AUTO);
        }
    }
}
