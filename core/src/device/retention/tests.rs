//! Everything here works on scratch folders, and removes with `std::fs` (nothing goes to the real Recycle Bin).

use super::*;

const NOW: u64 = 1_800_000_000;
const DAY: u64 = 86_400;

fn copy(slot: &str, name: &str, days_ago: u64) -> String {
    format!("{slot} {name} - before overwrite {}.hxpreset", NOW - days_ago * DAY)
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tonestrand-retention-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn put(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, b"x").unwrap();
    p
}

fn names_in(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect()
}

fn remove_file(p: &Path) -> io::Result<()> {
    std::fs::remove_file(p)
}

/// Names a person could have made, or that other parts of the app make: never an automatic copy.
const LOOK_ALIKES: &[&str] = &[
    "01A Lead - before overwrite 1700000000 - Copy.hxpreset",
    "01A Lead - before overwrite 1700000000 keep.hxpreset",
    "01A Lead - before overwrite notes.hxpreset",
    "01A Lead - before overwrite.hxpreset",
    "01A Lead - before overwrite 200.hxpreset",
    "01A Lead - before overwrite 17000000000.hxpreset",
    "01A Lead - before overwrite 0700000000.hxpreset",
    "01A Lead - before overwrite 1700000000.hxpreset.bak",
    "01A Lead - before overwrite 1700000009.HXPRESET",
    "01A Lead - before overwrite 1700000000.hlx",
    "01A Lead - before overwrite 1700000000.txt",
    "01A Lead - before overwrite 1700000000 (1).hxpreset",
    "01A Lead - before overwrite 1700000000 (old).hxpreset",
    "01A Lead - before overwrite 1700000000 sl0.hxpreset",
    "01A Lead - before overwrite 1700000000 (2) sl1.hxpreset",
    "00A Lead - before overwrite 1700000000.hxpreset",
    "1A Lead - before overwrite 1700000000.hxpreset",
    "01D Lead - before overwrite 1700000000.hxpreset",
    "Lead - before overwrite 1700000000.hxpreset",
    "01A  - before overwrite 1700000000.hxpreset",
    "My 01A Lead - before overwrite 1700000000.hxpreset",
    "01A Lead [mine] - before overwrite 1700000000.hxpreset",
    "01A Lead.hxpreset",
    "01A Lead (2).hxpreset",
    "01A Lead - before overwrite 1700000000.wav",
];

#[test]
fn only_the_exact_names_are_read() {
    let n = parse_auto_name("03B Clean - Dry - before overwrite 1700000000 sl2 (3).hxpreset", Kind::Preset).unwrap();
    assert_eq!(n, AutoName { slot: 7, setlist: 2, name: "Clean - Dry", secs: 1_700_000_000 });
    assert!(parse_auto_name("01A preset - before overwrite 1700000000.hxpreset", Kind::Preset).is_some());
    let ir = crate::irs::file_name(4, "Cab A/B");
    let file = format!("{} - before overwrite 1700000000 (2).wav", ir.strip_suffix(".wav").unwrap());
    assert_eq!(parse_auto_name(&file, Kind::Ir).map(|n| n.slot), Some(4));
    for bad in LOOK_ALIKES {
        assert_eq!(parse_auto_name(bad, Kind::Preset), None, "{bad}");
    }
    for bad in [
        "005 Cab.wav",
        "005 Cab - before overwrite notes.wav",
        "005 Cab - before overwrite 1700000000 copy.wav",
        "000 Cab - before overwrite 1700000000.wav",
        "999 Cab - before overwrite 1700000000.wav",
        "5 Cab - before overwrite 1700000000.wav",
        "01A Cab - before overwrite 1700000000.wav",
        "005 Cab - before overwrite 1700000000.hxpreset",
    ] {
        assert_eq!(parse_auto_name(bad, Kind::Ir), None, "{bad}");
    }
}

#[test]
fn count_mode_keeps_the_newest_of_each_slot() {
    let files: Vec<String> = (1..=5).map(|d| copy("01A", "Lead", d)).chain((1..=2).map(|d| copy("01B", "Other", d))).collect();
    let gone = to_prune(&files, Kind::Preset, &files[0], NOW, Retention::PerSlot(3), false);
    assert_eq!(gone, vec![copy("01A", "Lead", 5), copy("01A", "Lead", 4)]);
    // The slot counts, not the name; at least one is always kept.
    let renamed = vec![copy("01A", "Old name", 9), copy("01A", "New name", 1)];
    assert_eq!(to_prune(&renamed, Kind::Preset, "", NOW, Retention::PerSlot(0), false), vec![renamed[0].clone()]);
    assert!(to_prune(&files, Kind::Preset, "", NOW, Retention::Everything, false).is_empty());
    // The copy just written is never removed, even when the clock makes it look old.
    let gone = to_prune(&files, Kind::Preset, &files[4], NOW, Retention::PerSlot(1), false);
    assert!(!gone.contains(&files[4]), "{gone:?}");
}

#[test]
fn age_mode_removes_old_copies_but_never_a_slots_newest() {
    let files = vec![copy("01A", "Lead", 1), copy("01A", "Lead", 30), copy("01A", "Lead", 31), copy("01B", "Old", 400)];
    let gone = to_prune(&files, Kind::Preset, "", NOW, Retention::Days(30), false);
    assert_eq!(gone, vec![copy("01A", "Lead", 31)]);
    let only_old = vec![copy("01A", "Lead", 100), copy("01A", "Lead", 200)];
    assert_eq!(to_prune(&only_old, Kind::Preset, "", NOW, Retention::Days(0), false), vec![only_old[1].clone()]);
    // A time in the future is not old.
    let future = vec![copy("01A", "Lead", 0), format!("01A Lead - before overwrite {}.hxpreset", NOW + DAY)];
    assert!(to_prune(&future, Kind::Preset, "", NOW, Retention::Days(1), false).is_empty());
}

#[test]
fn setlists_are_counted_apart() {
    let in_setlist = |sl: u32, d: u64| format!("01A Lead - before overwrite {} sl{sl}.hxpreset", NOW - d * DAY);
    let files = vec![copy("01A", "Lead", 1), copy("01A", "Lead", 2), in_setlist(1, 3), in_setlist(1, 4), in_setlist(2, 5)];
    let gone = to_prune(&files, Kind::Preset, "", NOW, Retention::PerSlot(1), false);
    assert_eq!(gone, vec![in_setlist(1, 4), copy("01A", "Lead", 2)]);
    // With several setlists, a copy that does not say which may be from any of them.
    assert_eq!(to_prune(&files, Kind::Preset, "", NOW, Retention::PerSlot(1), true), vec![in_setlist(1, 4)]);
}

#[test]
fn foreign_files_and_folders_are_untouched_and_the_name_file_goes_with_its_copy() {
    for (tag, policy) in [("count", Retention::PerSlot(1)), ("age", Retention::Days(1))] {
        let d = scratch(tag);
        for f in LOOK_ALIKES {
            put(&d, f);
        }
        put(&d, "01A Lead - before overwrite notes.hxpreset.name");
        // A folder named like a copy, a manual backup folder and the self-test's folder, with copies inside.
        let folder_like = "01A Lead - before overwrite 1600000000.hxpreset";
        for sub in [folder_like, "Setlist PRESETS 2026-01-01 0000", "Self-test backups", "IRs"] {
            std::fs::create_dir_all(d.join(sub)).unwrap();
            put(&d.join(sub), "01A Lead - before overwrite 1500000000.hxpreset");
        }
        let old = put(&d, "01A Lead - before overwrite 1700000000.hxpreset");
        crate::files::write_name_sidecar(&old, "Lead").unwrap();
        let new = put(&d, &copy("01A", "Lead", 0));
        crate::files::write_name_sidecar(&new, "Lead").unwrap();
        let mut want = names_in(&d);
        assert!(want.remove("01A Lead - before overwrite 1700000000.hxpreset"));
        assert!(want.remove("01A Lead - before overwrite 1700000000.hxpreset.name"));
        prune_copies(&d, Kind::Preset, &new, NOW, policy, false, &remove_file);
        assert_eq!(names_in(&d), want, "{policy:?}");
        for sub in [folder_like, "Setlist PRESETS 2026-01-01 0000", "Self-test backups", "IRs"] {
            assert_eq!(names_in(&d.join(sub)).len(), 1, "{sub}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[test]
fn nothing_is_removed_from_an_odd_folder_and_one_pass_is_limited() {
    let d = scratch("odd");
    let files: Vec<PathBuf> = (0..30).map(|i| put(&d, &copy("01A", "Lead", i))).collect();
    let called = std::cell::Cell::new(0);
    let count = |_: &Path| -> io::Result<()> {
        called.set(called.get() + 1);
        Ok(())
    };
    let policy = Retention::PerSlot(1);
    // The written copy is not in the folder given.
    prune_copies(&d, Kind::Preset, Path::new("elsewhere.hxpreset"), NOW, policy, false, &count);
    // A path with ".." in it, a relative one, an empty one and a drive's root.
    std::fs::create_dir_all(d.join("sub")).unwrap();
    let dotted = d.join("sub").join("..");
    prune_copies(&dotted, Kind::Preset, &dotted.join(copy("01A", "Lead", 0)), NOW, policy, false, &count);
    assert_eq!(called.get(), 0);
    let root = d.ancestors().last().unwrap();
    for bad in [Path::new(""), Path::new("."), Path::new("Pedal backups"), root] {
        assert!(!safe_folder(bad), "{bad:?}");
    }
    if cfg!(windows) {
        assert!(safe_folder(&d));
        prune_copies(&d, Kind::Preset, &files[0], NOW, policy, false, &count);
        assert_eq!(called.get(), MAX_PER_PASS, "no .name files here, so one call each");
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_copy_is_only_a_duplicate_with_the_same_slot_name_and_bytes() {
    let d = scratch("same");
    let older = put(&d, &copy("01A", "A_B", 2));
    crate::files::write_name_sidecar(&older, "A/B").unwrap();
    assert_eq!(same_as_newest(&d, Kind::Preset, 0, 0, "A/B", b"x"), Some(older.clone()));
    assert_eq!(same_as_newest(&d, Kind::Preset, 0, 0, "A?B", b"x"), None, "another name");
    assert_eq!(same_as_newest(&d, Kind::Preset, 0, 0, "A/B", b"y"), None, "other bytes");
    assert_eq!(same_as_newest(&d, Kind::Preset, 1, 0, "A/B", b"x"), None, "another slot");
    assert_eq!(same_as_newest(&d, Kind::Preset, 0, 1, "A/B", b"x"), None, "another setlist");
    // Only the newest counts.
    let newer = d.join(copy("01A", "A_B", 1));
    std::fs::write(&newer, b"z").unwrap();
    crate::files::write_name_sidecar(&newer, "A/B").unwrap();
    assert_eq!(same_as_newest(&d, Kind::Preset, 0, 0, "A/B", b"x"), None);
    let ir = put(&d, "005 Cab - before overwrite 1700000000.wav");
    assert_eq!(same_as_newest(&d, Kind::Ir, 4, 0, "Cab", b"x"), Some(ir));
    assert_eq!(same_as_newest(&d, Kind::Ir, 4, 0, "Other", b"x"), None);
    let _ = std::fs::remove_dir_all(&d);
}

/// A folder with what a self-test writes.
fn run_folder(base: &Path, name: &str) -> PathBuf {
    let d = base.join(name);
    std::fs::create_dir_all(&d).unwrap();
    let preset = put(&d, "01A Lead.hxpreset");
    crate::files::write_name_sidecar(&preset, "Lead").unwrap();
    put(&d, "01B preset.hxpreset");
    put(&d, "ir-list.txt");
    put(&d, &crate::irs::file_name(3, "Cab"));
    d
}

fn remove_dir(p: &Path) -> io::Result<()> {
    std::fs::remove_dir_all(p)
}

#[test]
fn the_newest_three_self_test_runs_are_kept_and_anything_else_is_left() {
    let base = scratch("runs");
    let runs: Vec<PathBuf> = (1..=6).map(|i| run_folder(&base, &format!("backup-170000000{i}"))).collect();
    // Foreign things: look-alike names, a run with one extra file or folder, no IR list, a file named like a run.
    for name in ["backup-1500000000 copy", "backup-1", "backup-", "backup-15000000001", "Backup-1500000000", "keep"] {
        run_folder(&base, name);
    }
    put(&run_folder(&base, "backup-1500000001"), "notes.txt");
    std::fs::create_dir_all(run_folder(&base, "backup-1500000002").join("more")).unwrap();
    std::fs::remove_file(run_folder(&base, "backup-1500000003").join("ir-list.txt")).unwrap();
    put(&run_folder(&base, "backup-1500000004"), "006 Second IR.wav");
    put(&run_folder(&base, "backup-1500000005"), "01A Lead (my copy).hxpreset");
    put(&run_folder(&base, "backup-1500000006"), "02A Lone.hxpreset.name");
    std::fs::create_dir_all(base.join("backup-1500000007")).unwrap();
    put(&base, "backup-1500000008");
    put(&base, "my notes.txt");
    let mut want = names_in(&base);

    // Without a Recycle Bin nothing goes; nor when the run just made is not whole.
    assert_eq!(prune_self_test_runs(&runs[5], false, &remove_dir).0, 0);
    assert_eq!(prune_self_test_runs(&base.join("backup-1500000001"), true, &remove_dir).0, 0);
    assert_eq!(prune_self_test_runs(&base.join("backup-1999999999"), true, &remove_dir).0, 0);
    assert_eq!(names_in(&base), want);

    let (gone, failed) = prune_self_test_runs(&runs[5], true, &remove_dir);
    assert_eq!((gone, failed.len()), (3, 0));
    for i in 1..=3 {
        assert!(want.remove(&format!("backup-170000000{i}")));
    }
    assert_eq!(names_in(&base), want);

    // The run just made stays even when its time is the oldest (a wrong clock).
    let old = run_folder(&base, "backup-1600000000");
    prune_self_test_runs(&old, true, &remove_dir);
    assert!(old.is_dir() && runs[5].is_dir() && runs[4].is_dir() && !runs[3].exists());

    // A failure is reported, not raised.
    run_folder(&base, "backup-1700000001");
    let (gone, failed) = prune_self_test_runs(&runs[5], true, &|_| Err(io::Error::other("in use")));
    assert_eq!(gone, 0);
    assert!(!failed.is_empty());
    let _ = std::fs::remove_dir_all(&base);
}

/// Junctions need no special rights, unlike symbolic links.
#[cfg(windows)]
#[test]
fn junctions_are_never_followed_or_removed() {
    let d = scratch("junction");
    let outside = d.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let precious = run_folder(&outside, "backup-1500000000");
    let old_copy = put(&precious, &copy("02A", "Mine", 50));
    let new_copy = put(&precious, &copy("02A", "Mine", 1));
    let base = d.join("base");
    std::fs::create_dir_all(&base).unwrap();
    let junction = |link: &Path, to: &Path| {
        let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(to).output().unwrap();
        assert!(ok.status.success(), "{ok:?}");
    };
    // A junction named like a run, and one that is the backup folder itself.
    junction(&base.join("backup-1500000000"), &precious);
    let linked = d.join("linked");
    junction(&linked, &precious);
    let runs: Vec<PathBuf> = (1..=3).map(|i| run_folder(&base, &format!("backup-170000000{i}"))).collect();
    assert_eq!(prune_self_test_runs(&runs[2], true, &remove_dir).0, 0);
    assert!(!safe_folder(&linked));
    let written = linked.join(new_copy.file_name().unwrap());
    prune_copies(&linked, Kind::Preset, &written, NOW, Retention::PerSlot(1), false, &remove_file);
    assert!(old_copy.is_file() && precious.join("ir-list.txt").is_file());
    let _ = std::fs::remove_dir(&linked);
    let _ = std::fs::remove_dir(base.join("backup-1500000000"));
    let _ = std::fs::remove_dir_all(&d);
}

#[cfg(unix)]
#[test]
fn symbolic_links_are_never_followed_or_removed() {
    let d = std::fs::canonicalize(scratch("symlink")).unwrap();
    let target = put(&d, "precious");
    let base = d.join("base");
    std::fs::create_dir_all(&base).unwrap();
    let link = base.join(copy("01A", "Lead", 90));
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let new = put(&base, &copy("01A", "Lead", 0));
    prune_copies(&base, Kind::Preset, &new, NOW, Retention::PerSlot(1), false, &remove_file);
    assert!(std::fs::symlink_metadata(&link).is_ok() && target.is_file());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_tidy_plan_keeps_each_slots_newest_and_only_touches_our_names() {
    let f = |slot: &str, secs: u64| format!("{slot} Lead - before overwrite {secs}.hxpreset");
    let files = vec![
        f("01A", 1_700_000_001),
        f("01A", 1_700_000_002),
        f("01A", 1_700_000_003),
        f("02A", 1_700_000_001),
        "01A My own.hxpreset".to_owned(),
        "notes.txt".to_owned(),
    ];
    let plan = tidy_plan(&files, false, NOW, Retention::PerSlot(2), false);
    assert_eq!(plan, vec![f("01A", 1_700_000_001)]);
    assert!(tidy_plan(&files, false, NOW, Retention::Everything, false).is_empty());
    // By age, the newest of every slot stays however old.
    let by_age = tidy_plan(&files, false, NOW, Retention::Days(30), false);
    assert_eq!(by_age, vec![f("01A", 1_700_000_001), f("01A", 1_700_000_002)]);
}

#[test]
fn a_tidy_removes_what_was_planned_and_leaves_everything_else() {
    let d = std::env::temp_dir().join(format!("tonestrand-tidy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let old = "01A Lead - before overwrite 1700000001.hxpreset";
    let mine = "01A My own.hxpreset";
    std::fs::write(d.join(old), "x").unwrap();
    std::fs::write(d.join(mine), "x").unwrap();
    crate::files::write_name_sidecar(&d.join(old), "Lead").unwrap();
    let (gone, left) = tidy_remove_with(&d, &[old.to_owned(), mine.to_owned(), "../x.hxpreset".to_owned()], false, &remove_file);
    assert_eq!(gone, 1);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(!d.join(old).exists() && d.join(mine).exists());
    assert!(!crate::files::name_sidecar_path(&d.join(old)).exists(), "its kept name goes with it");
    let _ = std::fs::remove_dir_all(&d);
}
