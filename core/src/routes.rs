//! Where a path's input takes its sound from and where its output sends it, by unit.
//! The numbers are the ones .hlx files and the pedal keep; what they mean differs per unit.

use crate::snapshots::Family;

/// Input and output choices of a unit, as (value, name). `second_path` drops what only the
/// first path of a two-path unit can do (feeding the second path).
pub fn route_names(fam: Family, input: bool, second_path: bool) -> Vec<(i64, &'static str)> {
    if fam.paths == 1 {
        return if input {
            vec![(0, "None"), (1, "Main L/R"), (4, "Return L/R"), (6, "USB 5/6")]
        } else {
            vec![(0, "None"), (1, "Multi (Main L/R, Send, USB)")]
        };
    }
    let names: &[&str] = if input {
        &[
            "None",
            "Multi (Guitar, Aux, Variax)",
            "Guitar",
            "Aux",
            "Variax",
            "Variax Magnetics",
            "Mic",
            "Return 1",
            "Return 2",
            "Return 3",
            "Return 4",
            "Return 1/2",
            "Return 3/4",
            "S/PDIF",
            "USB 3/4",
            "USB 5/6",
            "USB 7/8",
        ]
    } else {
        &[
            "None",
            "Multi (1/4\", XLR, Digital, USB 1/2)",
            "Path 2A",
            "Path 2B",
            "Path 2A+B",
            "1/4\"",
            "XLR",
            "Send 1/2",
            "Send 3/4",
            "Digital",
            "USB 1/2",
            "USB 3/4",
            "USB 5/6",
        ]
    };
    // What the Helix LT's panel doesn't have: no Aux, Mic or S/PDIF input, two returns, two sends.
    let lt = fam.name == "Helix LT";
    let missing: &[i64] = match (lt, input) {
        (true, true) => &[3, 6, 9, 10, 12, 13],
        (true, false) => &[8],
        _ => &[],
    };
    names
        .iter()
        .enumerate()
        .map(|(i, n)| (i as i64, *n))
        .filter(|(v, _)| !missing.contains(v))
        .filter(|(v, _)| input || !((2..=4).contains(v) && second_path))
        .collect()
}

/// Whether an Input block set to this source carries the guitar (and Variax): on the HX Stomp only the guitar jack
/// ("Main L/R"), on the Helix units the guitar and Variax sources. Anything else (None, a return, USB, S/PDIF, Aux...) is
/// silent for the player's playing.
pub fn carries_guitar(fam: Family, name: &str) -> bool {
    if fam.paths == 1 {
        name == "Main L/R"
    } else {
        name.starts_with("Multi (Guitar") || matches!(name, "Guitar" | "Variax" | "Variax Magnetics")
    }
}

/// The name of a route value on a unit (any path), if the unit has it.
pub fn route_name(fam: Family, input: bool, value: i64) -> Option<&'static str> {
    [false, true].into_iter().find_map(|second| route_names(fam, input, second).into_iter().find(|(v, _)| *v == value).map(|(_, n)| n))
}

/// Whether an Output block with this route sends its sound into the second path ("Path 2A",
/// "Path 2B", "Path 2A+B"). Each Output block has one route, so path 1 goes either into path 2 or
/// to a jack from a given output, never both; but a path 1 split without a merge has two Output
/// blocks, so this is decided per Output block (lane A and lane B), not per path. Only the first
/// path (`path_index` 0) of a two-path unit can feed path 2.
pub fn feeds_second_path(paths: usize, path_index: usize, route: i64) -> bool {
    paths >= 2 && path_index == 0 && (2..=4).contains(&route)
}

/// A route's name short enough to sit under a round IN/OUT terminal: "Multi (Guitar, Aux, Variax)" is "Multi".
pub fn short_name(name: &str) -> &str {
    name.split(" (").next().unwrap_or(name)
}

/// What a path's round IN and OUT terminals say: a caption (the route, short) and hover text each,
/// and which of its Output blocks feed path 2.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PathEnds {
    pub input: (String, String),
    pub output: (String, String),
    /// Lane B's own Output block, when the lanes don't merge again.
    pub lower_output: Option<(String, String)>,
    /// Lane A's / lane B's Output block sends into path 2.
    pub feeds: (bool, bool),
}

/// The terminals of path `path_index` (0 = path 1) of a unit with `paths` paths.
/// `lower_output`: `Some(route)` when the lanes don't merge again, so lane B has its own Output
/// block (`Some(None)` when its route can't be read). `fed_by`: the routes of path 1's Output
/// blocks that send into this path (only for path 2; empty otherwise).
pub fn path_ends(
    fam: Family,
    path_index: usize,
    input: Option<i64>,
    output: Option<i64>,
    lower_output: Option<Option<i64>>,
    fed_by: &[i64],
) -> PathEnds {
    let name = |inp: bool, v: i64| route_name(fam, inp, v).map(str::to_owned).unwrap_or(format!("route {v}"));
    let out = |route: Option<i64>, lane: &str| -> ((String, String), bool) {
        let Some(v) = route else { return ((String::new(), format!("Output of {lane}")), false) };
        let feeds = feeds_second_path(fam.paths, path_index, v);
        let full = name(false, v);
        let tip = if feeds { format!("Output of {lane}: {full}, into path 2") } else { format!("Output of {lane}: {full}") };
        ((short_name(&full).to_owned(), tip), feeds)
    };
    let lanes = if lower_output.is_some() { ("lane A", "lane B") } else { ("this path", "lane B") };
    let (output, feeds_a) = out(output, lanes.0);
    let (lower, feeds_b) = match lower_output {
        Some(r) => {
            let (t, f) = out(r, lanes.1);
            (Some(t), f)
        }
        None => (None, false),
    };
    let input = match (input, fed_by.is_empty()) {
        (v, false) => {
            let from = fed_by.iter().map(|r| name(false, *r)).collect::<Vec<_>>().join(", ");
            match v.filter(|v| *v != 0) {
                Some(v) => ("Path 1 +".to_owned(), format!("Input: path 1's output ({from}) and {}", name(true, v))),
                None => ("Path 1".to_owned(), format!("Input: path 1's output ({from})")),
            }
        }
        (Some(v), true) => {
            let full = name(true, v);
            (short_name(&full).to_owned(), format!("Input: {full}"))
        }
        (None, true) => (String::new(), "Input of this path".to_owned()),
    };
    PathEnds { input, output, lower_output: lower, feeds: (feeds_a, feeds_b) }
}

/// The same route on another unit: (value there, whether it is an exact match). A route the
/// target doesn't have becomes its nearest equivalent (the main input or output, a return pair).
pub fn map_route(from: Family, to: Family, input: bool, value: i64) -> (i64, bool) {
    if value == 0 {
        return (0, true);
    }
    let Some(name) = route_name(from, input, value) else { return (1, false) };
    // The same name on the target.
    if let Some((v, _)) = [false, true].into_iter().flat_map(|second| route_names(to, input, second)).find(|(_, n)| *n == name) {
        return (v, true);
    }
    // The nearest equivalent.
    let want = if input {
        if name.starts_with("Return") {
            "Return"
        } else if name.starts_with("USB") {
            "USB"
        } else {
            "Main"
        }
    } else {
        "Multi"
    };
    let near = [false, true].into_iter().flat_map(|second| route_names(to, input, second)).find(|(_, n)| match want {
        "Return" => *n == "Return L/R" || *n == "Return 1/2",
        "USB" => n.starts_with("USB"),
        "Main" => *n == "Main L/R" || n.starts_with("Multi"),
        _ => n.starts_with("Multi"),
    });
    // A Stomp's Main L/R and a Helix's Multi stand for each other, as do the return pairs.
    let exact = match want {
        "Return" => matches!(name, "Return L/R" | "Return 1/2"),
        "USB" => false,
        "Main" => name.starts_with("Multi") || name == "Main L/R",
        _ => name.starts_with("Multi"),
    };
    match near {
        Some((v, _)) => (v, exact),
        None => (1, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshots::family_of_device;

    #[test]
    fn units_list_only_the_jacks_they_have() {
        let lt = family_of_device(2162692);
        assert!(!route_names(lt, true, false).iter().any(|(_, n)| *n == "Mic" || *n == "Aux"));
        assert!(!route_names(lt, false, false).iter().any(|(_, n)| *n == "Send 3/4"));
        let floor = family_of_device(2162689);
        assert!(route_names(floor, true, false).iter().any(|(_, n)| *n == "Mic"));
        // Only Path 1 can feed Path 2.
        assert!(route_names(floor, false, false).iter().any(|(_, n)| *n == "Path 2A"));
        assert!(!route_names(floor, false, true).iter().any(|(_, n)| *n == "Path 2A"));
        // One-path units (Effects included) get the short list.
        assert_eq!(route_names(family_of_device(2162693), true, false).len(), 4);
    }

    #[test]
    fn only_path_1_outputs_routed_to_path_2_feed_it() {
        // Helix LT/Floor: Path 2A, 2B and 2A+B feed path 2, from path 1 only.
        for r in [2, 3, 4] {
            assert!(feeds_second_path(2, 0, r));
            assert!(!feeds_second_path(2, 1, r), "path 2 cannot feed itself");
        }
        // None, Multi and the jacks don't.
        for r in [0, 1, 5, 6, 7, 9, 10] {
            assert!(!feeds_second_path(2, 0, r));
        }
        // One-path units have no path 2 (and their route 2+ means something else).
        assert!(!feeds_second_path(1, 0, 4));
        // Per output block: lane A into path 2 while lane B goes to Multi.
        let (lane_a, lane_b) = (2, 1);
        assert!(feeds_second_path(2, 0, lane_a) && !feeds_second_path(2, 0, lane_b));
        let lt = family_of_device(2162692);
        assert_eq!(route_name(lt, false, 2).map(short_name), Some("Path 2A"));
        assert_eq!(route_name(lt, false, 1).map(short_name), Some("Multi"));
        assert_eq!(route_name(lt, true, 0).map(short_name), Some("None"));
    }

    #[test]
    fn terminals_name_their_routes_and_path_1_into_path_2() {
        let lt = family_of_device(2162692);
        // Issue #3: path 1 out to "Path 2A"...
        let p1 = path_ends(lt, 0, Some(1), Some(2), None, &[]);
        assert_eq!(p1.output.0, "Path 2A");
        assert!(p1.output.1.contains("into path 2"));
        assert_eq!(p1.feeds, (true, false));
        assert_eq!(p1.input.0, "Multi");
        // ...path 2's input None, fed by path 1; split with no merge, both lanes to Multi.
        let p2 = path_ends(lt, 1, Some(0), Some(1), Some(Some(1)), &[2]);
        assert_eq!(p2.input.0, "Path 1");
        assert!(p2.input.1.contains("Path 2A"));
        assert_eq!(p2.output.0, "Multi");
        assert!(p2.output.1.contains("lane A"));
        assert_eq!(p2.lower_output.as_ref().map(|t| t.0.as_str()), Some("Multi"));
        assert_eq!(p2.feeds, (false, false), "path 2 feeds nothing");
        // Path 2 with its own input as well as path 1's.
        assert_eq!(path_ends(lt, 1, Some(2), Some(1), None, &[2]).input.0, "Path 1 +");
        // Path 1 split, no merge: lane A into path 2, lane B to Multi; and lane B at None is still an OUT.
        let p1 = path_ends(lt, 0, Some(1), Some(2), Some(Some(1)), &[]);
        assert_eq!(p1.feeds, (true, false));
        let p1 = path_ends(lt, 0, Some(1), Some(1), Some(Some(0)), &[]);
        assert_eq!(p1.lower_output.map(|t| t.0), Some("None".to_owned()));
        // Merged: no lane B output; to a jack: separate paths.
        let p1 = path_ends(lt, 0, Some(1), Some(6), None, &[]);
        assert_eq!((p1.lower_output, p1.feeds), (None, (false, false)));
    }

    #[test]
    fn routes_follow_their_meaning_between_units() {
        let stomp = family_of_device(2162694);
        let floor = family_of_device(2162689);
        let lt = family_of_device(2162692);
        // Stomp "Return L/R" (4) is the Helix's "Return 1/2" (11), not its Variax (4).
        assert_eq!(map_route(stomp, floor, true, 4), (11, true));
        assert_eq!(map_route(floor, stomp, true, 11), (4, true));
        // USB 5/6 matches by name.
        assert_eq!(map_route(stomp, floor, true, 6), (15, true));
        // The Helix's Mic has no equivalent on a Stomp: the main input, flagged.
        assert_eq!(map_route(floor, stomp, true, 6), (1, false));
        // Floor's Mic isn't on an LT.
        assert_eq!(map_route(floor, lt, true, 6), (1, false));
        // Outputs: Multi stays Multi; a specific jack falls back to it, flagged.
        assert_eq!(map_route(floor, stomp, false, 1), (1, true));
        assert_eq!(map_route(floor, stomp, false, 6), (1, false));
        assert_eq!(map_route(stomp, floor, true, 0), (0, true));
    }
}
