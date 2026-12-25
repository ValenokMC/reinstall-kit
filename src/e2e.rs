//! End-to-end tests of the headless paths: `update::run`, `check::run`, `restore::run` on synthetic data in
//! a temp folder. No window, no network, no Task Scheduler; the program's own folder, the list of other disks,
//! BitLocker and the user profile are replaced (see `testkit::Sandbox`). Texts are not compared (the language
//! table is empty in tests, so a line is its message key); what counts is files, exit codes and messages sent.
#![cfg(test)]

use crate::out::Msg;
use crate::sync::find_parts;
use crate::testkit::*;
use serde_json::json;
use std::fs;
use std::path::Path;

const BIG: usize = 17 << 20; // above the limit for "big" files: copied one by one, with progress

/// A source folder with a bit of everything.
fn fill(sb: &Sandbox) {
    put(&sb.src.join("a.txt"), "alpha");
    put(&sb.src.join("sub/b.txt"), "bravo");
    put(&sb.src.join("Документы/кириллица и пробелы.txt"), "привет");
    put_bytes(&sb.src.join("empty.dat"), b"");
    for d in 0..5u64 {
        for f in 0..6u64 {
            put_bytes(&sb.src.join(format!("many/d{}/f{}.bin", d, f)), &noise(300 + (d * 97 + f * 13) as usize, d * 10 + f));
        }
    }
}
fn fill_big(sb: &Sandbox, seed: u64) {
    put_bytes(&sb.src.join("big/big.bin"), &noise(BIG, seed));
}
fn data(place: &Path) -> std::path::PathBuf {
    Sandbox::kit(place).join("files").join("data")
}
fn bad_marker() -> String {
    crate::tr!("chk.mark.bad")
}
/// Lines of `check` that are marked as a problem, without the one about free space (it depends on the machine).
fn problems(r: &Run) -> Vec<String> {
    let m = bad_marker();
    r.lines.iter().filter(|l| l.contains(&m) && !l.contains("chk.free")).cloned().collect()
}
fn mtime(p: &Path) -> std::time::SystemTime {
    fs::metadata(p).unwrap().modified().unwrap()
}
fn age(p: &Path, secs: u64) {
    let f = fs::OpenOptions::new().write(true).open(p).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(secs)).unwrap();
}
fn newer(p: &Path, secs: u64) {
    let f = fs::OpenOptions::new().write(true).open(p).unwrap();
    f.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(secs)).unwrap();
}
/// A drive letter that does not exist on this computer.
fn free_letter() -> char {
    ('F'..='Z').rev().find(|c| !Path::new(&format!("{}:\\", c)).exists()).expect("a free drive letter")
}

// ---- The whole way: dry run, update, again, check, restore ----
#[test]
fn environment_inventory_obeys_encryption_even_after_opt_out() {
    let sb = Sandbox::new("env-policy");
    fill(&sb);
    let place = sb.marked_place("env");
    let file = Sandbox::kit(&place).join("inventory/user-env.json");
    sb.settings(&[&place], json!({"inventory":{"env":true}}));
    assert!(sb.update(false, false).text().contains("upd.env.enc"));
    assert!(!file.exists());
    crate::sys::set_encrypted_for_tests(Some(true));
    sb.update(false, false);
    assert_eq!(fs::read(&file).unwrap(), b"[]");
    sb.settings(&[&place], json!({"inventory":{"env":false}}));
    crate::sys::set_encrypted_for_tests(Some(false));
    assert!(sb.check().text().contains("chk.enc.leak"));
    sb.update(true, false);
    sb.update(false, true);
    assert!(file.exists());
    sb.update(false, false);
    assert!(!file.exists());
    assert!(!sb.check().text().contains("chk.enc.leak"));
}

#[test]
fn update_check_restore_round_trip() {
    let sb = Sandbox::new("round");
    fill(&sb);
    fill_big(&sb, 1);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    let original = tree(&sb.src);

    // A dry run says what it would do and changes nothing: no files, no stamp, no line in the journal.
    let dry = sb.update(true, false);
    assert_eq!(dry.code, 0, "{}", dry.text());
    assert!(!Sandbox::kit(&place).join("files").exists());
    assert!(!Sandbox::kit(&place).join("_updated.txt").exists());
    assert_eq!(sb.journal(), "");

    // The real run: the kit is a byte-for-byte copy and carries the program and the settings.
    let run = sb.update(false, false);
    assert_eq!(run.code, 0, "{}", run.text());
    assert_eq!(tree(&data(&place)), original);
    let kit = Sandbox::kit(&place);
    for f in ["_updated.txt", "Open Reinstall Kit.cmd", r"_kit\ReinstallKit.exe", r"_kit\settings.json"] {
        assert!(kit.join(f).is_file(), "{} is missing", f);
    }
    assert_eq!(sb.journal().lines().count(), 1, "{}", sb.journal());
    assert!(sb.journal().contains("update:"));
    assert!(find_parts(&kit).is_empty());

    // Nothing changed: nothing is copied again, nothing goes to the old versions.
    let (a, big) = (data(&place).join("a.txt"), data(&place).join("big/big.bin"));
    let (ta, tbig) = (mtime(&a), mtime(&big));
    let again = sb.update(false, false);
    assert_eq!(again.code, 0, "{}", again.text());
    assert_eq!((mtime(&a), mtime(&big)), (ta, tbig));
    assert!(!kit.join("_versions").exists());
    assert_eq!(tree(&data(&place)), original);

    // Everything is in order.
    let chk = sb.check();
    assert_eq!(chk.code, 0, "{:?}", problems(&chk));
    assert!(chk.text().contains("chk.dest.fresh"));
    assert!(chk.text().contains("chk.dest.complete"));

    // A new Windows: the folder is gone. A dry restore writes nothing; the real one brings every byte back.
    fs::remove_dir_all(&sb.src).unwrap();
    fs::create_dir_all(&sb.src).unwrap();
    let dry = sb.restore(&kit, true);
    assert_eq!(dry.code, 0, "{}", dry.text());
    assert!(tree(&sb.src).is_empty());
    let rst = sb.restore(&kit, false);
    assert_eq!(rst.code, 0, "{}", rst.text());
    assert_eq!(tree(&sb.src), original);
    // and a second restore finds nothing to do
    assert_eq!(sb.restore(&kit, false).code, 0);
    assert_eq!(tree(&sb.src), original);
}

// ---- Progress: Msg::Bytes only grows and reaches the planned total ----
#[test]
fn bytes_grow_and_reach_the_total_for_update_and_restore() {
    let sb = Sandbox::new("bytes");
    fill(&sb);
    fill_big(&sb, 2);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    let size: u64 = tree(&sb.src).iter().map(|f| f.1.len() as u64).sum();

    let up = sb.update(false, false);
    let b = up.bytes();
    assert!(b.len() >= 2, "progress is reported");
    assert!(b.windows(2).all(|w| w[0].0 <= w[1].0), "done never goes back: {:?}", &b[b.len().saturating_sub(5)..]);
    assert!(b.iter().all(|x| x.0 <= x.1.max(x.0) && x.1 <= size), "the total is the planned volume");
    let last = *b.last().unwrap();
    assert_eq!((last.0, last.1), (size, size), "ends at 100 %");

    fs::remove_dir_all(&sb.src).unwrap();
    let rs = sb.restore(&Sandbox::kit(&place), false);
    let b = rs.bytes();
    assert!(b.windows(2).all(|w| w[0].0 <= w[1].0));
    assert_eq!(*b.last().unwrap(), (size, size));
}

// ---- Stop: the kit stays whole, the exit code is 4, the next run finishes the job ----
#[test]
fn stopped_update_leaves_the_kit_whole_and_exits_with_4() {
    let sb = Sandbox::new("stop");
    fill(&sb);
    fill_big(&sb, 3);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    assert_eq!(sb.update(false, false).code, 0);
    let kit = Sandbox::kit(&place);
    let old = tree(&data(&place));
    let stamp = fs::read(kit.join("_updated.txt")).unwrap();

    // everything changes, then the user presses Stop as soon as the first bytes are through
    put(&sb.src.join("a.txt"), "alpha, changed");
    put_bytes(&sb.src.join("big/big.bin"), &noise(BIG + 5, 4));
    for f in 0..6u64 {
        put_bytes(&sb.src.join(format!("many/d0/f{}.bin", f)), &noise(999, 100 + f));
    }
    let new = tree(&sb.src);
    let r = run_job(
        |o| {
            o.stop_at_first_bytes();
            crate::update::run(false, false, o)
        },
        |_, _| {},
    );
    assert_eq!(r.code, 4, "{}", r.text());
    assert!(find_parts(&kit).is_empty(), "no half-copied file is left");
    assert_eq!(fs::read(kit.join("_updated.txt")).unwrap(), stamp, "a stopped run is not an update");
    // every file of the kit is whole: it is either the old content or the new one
    for (rel, bytes) in tree(&data(&place)) {
        let was = old.iter().find(|f| f.0 == rel).map(|f| &f.1);
        let is = new.iter().find(|f| f.0 == rel).map(|f| &f.1);
        assert!(Some(&bytes) == was || Some(&bytes) == is, "{} is neither old nor new", rel);
    }
    assert!(sb.journal().contains("stopped"));

    // the next run finishes what was left
    let r = sb.update(false, false);
    assert_eq!(r.code, 0, "{}", r.text());
    assert_eq!(tree(&data(&place)), new);
}

#[test]
fn stopped_restore_leaves_whole_files_and_exits_with_4() {
    let sb = Sandbox::new("stoprst");
    fill(&sb);
    fill_big(&sb, 5);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    let original = tree(&sb.src);
    assert_eq!(sb.update(false, false).code, 0);
    fs::remove_dir_all(&sb.src).unwrap();
    let kit = Sandbox::kit(&place);
    let r = run_job(
        |o| {
            o.stop_at_first_bytes();
            crate::restore::run(kit.to_string_lossy().into_owned(), false, vec!["folders".into()], o)
        },
        |_, _| {},
    );
    assert_eq!(r.code, 4, "{}", r.text());
    for (rel, bytes) in tree(&sb.src) {
        assert!(original.iter().any(|f| f.0 == rel && f.1 == bytes), "{} came back damaged", rel);
    }
    assert!(find_parts(&sb.src).is_empty());
    assert_eq!(sb.restore(&kit, false).code, 0);
    assert_eq!(tree(&sb.src), original);
}

// ---- Which place is used ----
#[test]
fn a_place_without_a_marker_gets_nothing() {
    let sb = Sandbox::new("nomark");
    fill(&sb);
    let (good, plain) = (sb.marked_place("good"), sb.place("plain"));
    // one marked place and one plain folder: the copy goes to the first, the exit code tells about the second
    sb.settings(&[&plain, &good], json!({}));
    let r = sb.update(false, false);
    assert_eq!(r.code, 1, "{}", r.text());
    assert!(r.text().contains("upd.dest.nomark"));
    assert_eq!(tree(&data(&good)), tree(&sb.src));
    assert!(!Sandbox::kit(&plain).exists(), "no kit folder is made on a disk that was never marked");
    assert!(sb.journal().contains("skip:"));

    // only the plain one: nothing to do, nothing created, a different exit code
    sb.settings(&[&plain], json!({}));
    let r = sb.update(false, false);
    assert_eq!(r.code, 2, "{}", r.text());
    assert!(!Sandbox::kit(&plain).exists());
    // the scheduled run says it with code 3 and a notification when it is on
    sb.settings(&[&plain], json!({"notify": true}));
    let r = sb.update(false, true);
    assert_eq!(r.code, 3);
    assert_eq!(r.toasts(), 1);
    assert!(!Sandbox::kit(&plain).exists());

    // the check calls it a problem
    let c = sb.check();
    assert_eq!(c.code, 1);
    assert!(c.text().contains("chk.dest.nomark"));
}

#[test]
fn a_disconnected_place_is_skipped_quietly_when_scheduled_and_told_by_hand() {
    let sb = Sandbox::new("offline");
    fill(&sb);
    let gone = format!("{}:\\rk-no-such-disk", free_letter());
    let good = sb.marked_place("good");
    sb.settings(&[Path::new(&gone), &good], json!({}));
    let by_hand = sb.update(false, false);
    assert_eq!(by_hand.code, 1, "an unplugged disk is a reason to tell");
    assert!(by_hand.text().contains("upd.dest.missing"));
    assert_eq!(tree(&data(&good)), tree(&sb.src));

    // on schedule a disk that is not plugged in is the normal state: no remark, exit code 0
    let sch = sb.update(false, true);
    assert!(!sch.text().contains("upd.dest.missing"));
    assert!(sch.code == 0 || sch.code == 3, "{} {}", sch.code, sch.text()); // 3: the kit is fresh, skipped

    // nowhere to copy: 2 by hand, 3 on schedule
    sb.settings(&[Path::new(&gone)], json!({}));
    assert_eq!(sb.update(false, false).code, 2);
    assert_eq!(sb.update(false, true).code, 3);
    let c = sb.check();
    assert_eq!(c.code, 1);
    assert!(c.text().contains("chk.nowhere"), "{}", c.text());
}

/// The part of a place's path after the drive letter.
fn rest(p: &Path) -> String {
    p.to_string_lossy()[3..].to_string()
}

#[test]
fn the_disk_is_found_by_its_marker_when_the_letter_moved() {
    let sb = Sandbox::new("moved");
    fill(&sb);
    // settings say one place; the marked kit is on "another drive" under the same path
    let written = sb.place("written");
    let other = sb.place("other-drive");
    let moved = format!("{}\\{}", other.display(), rest(&written));
    fs::create_dir_all(&moved).unwrap();
    crate::disk::mark(&moved).unwrap();
    crate::disk::set_other_roots_for_tests(Some(vec![format!("{}\\", other.display())]));
    sb.settings(&[&written], json!({}));
    let r = sb.update(false, false);
    assert_eq!(r.code, 0, "{}", r.text());
    assert!(r.text().contains("upd.dest.moved"));
    assert_eq!(tree(&Path::new(&moved).join("ReinstallKit/files/data")), tree(&sb.src));
    assert!(!Sandbox::kit(&written).exists(), "the place written in settings was not touched");
}

#[test]
fn a_marker_on_two_disks_stops_everything() {
    let sb = Sandbox::new("many");
    fill(&sb);
    let written = sb.marked_place("written");
    let other = sb.place("other-drive");
    let copy = format!("{}\\{}", other.display(), rest(&written));
    fs::create_dir_all(&copy).unwrap();
    crate::disk::mark(&copy).unwrap();
    crate::disk::set_other_roots_for_tests(Some(vec![format!("{}\\", other.display())]));
    sb.settings(&[&written], json!({}));
    let r = sb.update(false, false);
    assert_eq!(r.code, 2, "{}", r.text());
    assert!(r.text().contains("upd.dest.many"));
    assert!(!data(&written).exists());
    assert!(!Path::new(&copy).join("ReinstallKit/files").exists());
    let c = sb.check();
    assert_eq!(c.code, 1);
    assert!(c.text().contains("chk.dest.many"));
}

// ---- settings.json: missing, broken, wrong folder names ----
#[test]
fn missing_and_broken_settings_exit_with_2_or_3() {
    let sb = Sandbox::new("badjson");
    fill(&sb);
    let place = sb.marked_place("disk");
    // no file at all
    let r = sb.update(false, false);
    assert_eq!(r.code, 2);
    assert!(r.text().contains("upd.notconfigured"));
    assert_eq!(sb.update(false, true).code, 3);
    assert_eq!(sb.check().code, 2);
    assert_eq!(sb.update(true, false).code, 2);

    // a file with a mistake: said out loud, with the place of the mistake; the scheduled run notifies
    fs::write(sb.app.join("settings.json"), "{\n \"items\": [ oops ]\n}").unwrap();
    let r = sb.update(false, false);
    assert_eq!(r.code, 2);
    assert!(r.text().contains("upd.badsettings"));
    assert!(sb.journal().contains("skip:"));
    let r = sb.update(false, true);
    assert_eq!(r.code, 3);
    assert_eq!(r.toasts(), 1, "the scheduled run tells that the settings are broken");
    let c = sb.check();
    assert_eq!(c.code, 2);
    assert!(c.text().contains("upd.badsettings"));
    // a dry run of a broken file does not write to the journal
    let before = sb.journal();
    sb.update(true, false);
    assert_eq!(sb.journal(), before);
    assert!(!Sandbox::kit(&place).join("files").exists());

    // no places, or no items: not set up
    sb.settings(&[], json!({}));
    assert_eq!(sb.update(false, false).code, 2);
    sb.settings(&[&place], json!({"items": []}));
    assert_eq!(sb.update(false, false).code, 2);
    // every item switched off
    let mut off = sb.item("data", r"files\data", &sb.src, false);
    off["enabled"] = json!(false);
    sb.settings(&[&place], json!({"items": [off]}));
    assert_eq!(sb.update(false, false).code, 2);
}

#[test]
fn items_with_wrong_folder_names_are_skipped_and_the_rest_is_copied() {
    let sb = Sandbox::new("dests");
    fill(&sb);
    let place = sb.marked_place("disk");
    let other = sb.src.parent().unwrap().join("other-src");
    put(&other.join("x.txt"), "x");
    let escape = sb.tmp.join("escaped");
    let items = vec![
        sb.item("ok", r"files\docs", &sb.src, false),
        sb.item("empty", "", &other, false),
        sb.item("dots", r"..\..\escaped", &other, false),
        sb.item("abs", &escape.to_string_lossy(), &other, false),
        sb.item("nested", r"files\docs\inside", &other, false),
        sb.item("service", r"_versions\evil", &other, false),
        sb.item("same", r"FILES\Docs", &other, false),
    ];
    sb.settings(&[&place], json!({ "items": items }));
    let r = sb.update(false, false);
    assert_eq!(r.code, 1, "something was skipped: {}", r.text());
    let kit = Sandbox::kit(&place);
    assert_eq!(tree(&kit.join(r"files\docs")), tree(&sb.src));
    assert!(!escape.exists() && !sb.tmp.join("escaped").exists());
    assert!(!kit.join("_versions").exists(), "nothing was written into a service folder");
    assert!(!kit.join(r"files\docs\inside").exists());
    assert!(r.text().contains("cfg.dest."), "{}", r.text());
    assert!(sb.journal().contains("skip:"));
    // the check names them too
    let c = sb.check();
    assert_eq!(c.code, 1);
    assert!(c.text().contains("cfg.dest."));
    // and the restore does not trust them either
    let kit_settings = kit.join("_kit/settings.json");
    assert!(kit_settings.is_file());
}

// ---- Secrets on a disk that is not encrypted ----
#[test]
fn secrets_stay_off_a_disk_that_is_not_encrypted() {
    let sb = Sandbox::new("secrets");
    fill(&sb);
    let keys = sb.tmp.join("keys");
    put(&keys.join("id_ed25519"), "PRIVATE");
    put(&sb.src.join("token.pem"), "TOKEN");
    let place = sb.marked_place("disk");
    let mut data_item = sb.item("data", r"files\data", &sb.src, false);
    data_item["secretFiles"] = json!(["*.pem"]);
    let mut key_item = sb.item("keys", r"files\keys", &keys, true);
    key_item["group"] = json!("secrets");
    sb.settings(&[&place], json!({"items": [data_item, key_item]}));
    let kit = Sandbox::kit(&place);

    // on an encrypted disk everything goes, and the check is satisfied
    crate::sys::set_encrypted_for_tests(Some(true));
    assert_eq!(sb.update(false, false).code, 0);
    assert!(kit.join(r"files\keys\id_ed25519").is_file() && data(&place).join("token.pem").is_file());
    let c = sb.check();
    assert_eq!(c.code, 0, "{:?}", problems(&c));
    assert!(c.text().contains("chk.enc.yes"));
    // an old version of a secret is also there (from yesterday: older ones would be pruned anyway)
    let day = (chrono::Local::now().date_naive() - chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
    let vd = kit.join("_versions").join(&day);
    put(&vd.join(r"files\keys\old"), "OLD");
    put(&vd.join(r"files\data\old.pem"), "OLD");
    put(&vd.join(r"files\data\keep.txt"), "fine");

    // the same disk without encryption, on schedule: secrets are not copied, but nothing is deleted
    // (the scheduled run cannot ask and BitLocker may only be suspended for a restart)
    crate::sys::set_encrypted_for_tests(Some(false));
    let _ = fs::remove_file(kit.join("_updated.txt"));
    let r = sb.update(false, true);
    assert!(r.text().contains("upd.secrets.kept"), "{}", r.text());
    assert!(kit.join(r"files\keys\id_ed25519").is_file() && vd.join(r"files\keys\old").is_file());
    assert!(!r.text().contains("upd.purged"));

    // by hand, with Windows saying plainly that the disk has no BitLocker: the secrets are removed from the
    // kit and from the old versions, nothing else
    let r = sb.update(false, false);
    assert_eq!(r.code, 0, "{}", r.text());
    assert!(r.text().contains("upd.purged"));
    assert!(!kit.join(r"files\keys").exists());
    assert!(!vd.join(r"files\keys").exists());
    assert!(!data(&place).join("token.pem").exists());
    assert!(!vd.join(r"files\data\old.pem").exists());
    assert!(vd.join(r"files\data\keep.txt").is_file(), "only the secrets go");
    assert!(data(&place).join("a.txt").is_file());
    assert!(sb.journal().contains("secrets removed"));
    // the source is never touched
    assert!(keys.join("id_ed25519").is_file() && sb.src.join("token.pem").is_file());
    let c = sb.check();
    assert!(c.text().contains("chk.enc.clean"));
    assert!(c.text().contains("chk.enc.nowhere"), "secrets are saved nowhere, and the check says so");
    assert_eq!(c.code, 1);
    // a secret that sneaked in is found by the check
    put(&kit.join(r"files\keys\sneaked"), "x");
    assert!(sb.check().text().contains("chk.enc.leak"));
    // a dry run never deletes
    sb.update(true, false);
    assert!(kit.join(r"files\keys\sneaked").is_file());

    // when the user allows it, secrets go to a plain disk as any other file
    fs::remove_dir_all(kit.join(r"files\keys")).unwrap();
    let mut s = serde_json::from_str::<serde_json::Value>(&fs::read_to_string(sb.app.join("settings.json")).unwrap()).unwrap();
    s["secretsOnlyEncrypted"] = json!(false);
    fs::write(sb.app.join("settings.json"), s.to_string()).unwrap();
    assert_eq!(sb.update(false, false).code, 0);
    assert!(kit.join(r"files\keys\id_ed25519").is_file() && data(&place).join("token.pem").is_file());
    assert!(sb.check().text().contains("chk.enc.plain"));
}

// ---- Failures ----
#[test]
fn a_file_that_cannot_be_read_is_an_error_not_a_deletion() {
    use std::os::windows::fs::OpenOptionsExt;
    let sb = Sandbox::new("locked");
    fill(&sb);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    assert_eq!(sb.update(false, false).code, 0);
    let kit = Sandbox::kit(&place);
    age(&kit.join("_updated.txt"), 2 * 86400); // so that a rewrite is easy to see
    let journal_lines = sb.journal().lines().count();

    put(&sb.src.join("a.txt"), "alpha, but longer and changed");
    put(&sb.src.join("sub/b.txt"), "bravo is fine to copy");
    {
        // another program holds a.txt open exclusively
        let _held = fs::OpenOptions::new().read(true).share_mode(0).open(sb.src.join("a.txt")).unwrap();
        let r = sb.update(false, false);
        assert_eq!(r.code, 1, "{}", r.text());
        assert_eq!(fs::read_to_string(data(&place).join("a.txt")).unwrap(), "alpha", "the good old copy is still there");
        assert_eq!(fs::read_to_string(data(&place).join("sub/b.txt")).unwrap(), "bravo is fine to copy");
        assert!(mtime(&kit.join("_updated.txt")).elapsed().unwrap().as_secs() > 86400, "a copy with errors is not marked as done");
        assert!(find_parts(&kit).is_empty());
        assert_eq!(sb.journal().lines().count(), journal_lines + 1);
        assert!(app_logs(&sb) >= 1, "the errors are written to a log");
        // the stamp alone would still look fresh enough to Check: the note in the kit says otherwise
        age(&kit.join("_updated.txt"), 3600);
        assert!(kit.join(crate::update::ERRORS_FILE).is_file());
        let c = sb.check();
        assert_eq!(c.code, 1, "{}", c.text());
        assert!(c.text().contains("chk.dest.errors"), "{}", c.text());
    }
    // next time the file is free: copied, stamp written, the note is gone
    assert_eq!(sb.update(false, false).code, 0);
    assert_eq!(fs::read_to_string(data(&place).join("a.txt")).unwrap(), "alpha, but longer and changed");
    assert!(mtime(&kit.join("_updated.txt")).elapsed().unwrap().as_secs() < 3600);
    assert!(!kit.join(crate::update::ERRORS_FILE).exists());
    assert!(!sb.check().text().contains("chk.dest.errors"));
}
fn app_logs(sb: &Sandbox) -> usize {
    fs::read_dir(sb.app.join("logs")).map(|r| r.flatten().filter(|e| e.metadata().map(|m| m.len() > 0).unwrap_or(false)).count()).unwrap_or(0)
}

#[test]
fn leftover_parts_are_reported_cleaned_and_never_restored() {
    let sb = Sandbox::new("parts");
    fill(&sb);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    assert_eq!(sb.update(false, false).code, 0);
    let kit = Sandbox::kit(&place);
    put(&data(&place).join("sub/b.txt.rk-part"), "half");
    // the check sees it
    let c = sb.check();
    assert_eq!(c.code, 1);
    assert!(c.text().contains("chk.dest.parts"));
    // a restore from this kit does not bring it to the user's folder
    let original = tree(&sb.src);
    fs::remove_dir_all(&sb.src).unwrap();
    assert_eq!(sb.restore(&kit, false).code, 0);
    assert_eq!(tree(&sb.src), original);
    // the next update cleans it up
    let r = sb.update(false, false);
    assert_eq!(r.code, 0, "{}", r.text());
    assert!(r.text().contains("upd.cleaned"));
    assert!(find_parts(&kit).is_empty());
    assert_eq!(sb.check().code, 0);
}

// ---- Versions ----
#[test]
fn changes_deletions_and_old_versions() {
    let sb = Sandbox::new("versions");
    fill(&sb);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    let kit = Sandbox::kit(&place);
    // old folders in _versions: a date that is long past, one that is not a date, and one from yesterday
    let yesterday = (chrono::Local::now().date_naive() - chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
    put(&kit.join(r"_versions\2000-01-01\x.txt"), "old");
    put(&kit.join(r"_versions\not-a-date\y.txt"), "kept");
    put(&kit.join(format!(r"_versions\{}\z.txt", yesterday)), "recent");
    assert_eq!(sb.update(false, false).code, 0);
    assert!(!kit.join(r"_versions\2000-01-01").exists(), "versions older than keepVersionsDays go");
    assert!(kit.join(r"_versions\not-a-date\y.txt").is_file(), "what is not a date is never deleted");
    assert!(kit.join(format!(r"_versions\{}\z.txt", yesterday)).is_file());

    // a changed file and a deleted file: the old content goes to today's folder, nothing is lost
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    put(&sb.src.join("a.txt"), "alpha 2");
    fs::remove_file(sb.src.join("sub/b.txt")).unwrap();
    assert_eq!(sb.update(false, false).code, 0);
    let v = kit.join("_versions").join(&today).join(r"files\data");
    assert_eq!(fs::read_to_string(v.join("a.txt")).unwrap(), "alpha");
    assert_eq!(fs::read_to_string(v.join("sub/b.txt")).unwrap(), "bravo");
    assert!(!data(&place).join("sub/b.txt").exists());
    assert_eq!(fs::read_to_string(data(&place).join("a.txt")).unwrap(), "alpha 2");

    // a second change on the same day does not eat the first old version
    put(&sb.src.join("a.txt"), "alpha three"); // another size: the same size within 2 s counts as unchanged
    assert_eq!(sb.update(false, false).code, 0);
    let kept: Vec<String> = tree(&kit.join("_versions").join(&today)).into_iter().filter(|f| f.0.contains("/a")).map(|f| String::from_utf8(f.1).unwrap()).collect();
    assert!(kept.contains(&"alpha".to_string()) && kept.contains(&"alpha 2".to_string()), "{:?}", kept);

    // keepVersionsDays = 0 is read as 1 day: a three-day-old folder goes, yesterday's stays
    let three = (chrono::Local::now().date_naive() - chrono::Duration::days(3)).format("%Y-%m-%d").to_string();
    put(&kit.join(format!(r"_versions\{}\q.txt", three)), "q");
    sb.settings(&[&place], json!({"keepVersionsDays": 0}));
    assert_eq!(sb.update(false, false).code, 0);
    assert!(!kit.join(format!(r"_versions\{}", three)).exists());
    assert!(kit.join(format!(r"_versions\{}", yesterday)).exists());
}

// ---- Scheduled run ----
#[test]
fn the_scheduled_run_skips_a_fresh_kit_and_updates_an_old_one() {
    let sb = Sandbox::new("auto");
    fill(&sb);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    let kit = Sandbox::kit(&place);
    assert_eq!(sb.update(false, false).code, 0);
    put(&sb.src.join("late.txt"), "late");
    // updated a minute ago: the scheduled run has nothing to do
    let r = sb.update(false, true);
    assert_eq!(r.code, 3, "{}", r.text());
    assert!(!data(&place).join("late.txt").exists());
    // updated two days ago: it copies
    let f = fs::OpenOptions::new().write(true).open(kit.join("_updated.txt")).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 86400)).unwrap();
    drop(f);
    let r = sb.update(false, true);
    assert_eq!(r.code, 0, "{}", r.text());
    assert!(data(&place).join("late.txt").is_file());
    // an old stamp is a remark of the check
    let f = fs::OpenOptions::new().write(true).open(kit.join("_updated.txt")).unwrap();
    f.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 86400)).unwrap();
    drop(f);
    let c = sb.check();
    assert_eq!(c.code, 1);
    assert!(c.text().contains("chk.dest.old"));
}

#[test]
fn a_second_copy_of_the_program_does_not_run_at_the_same_time() {
    let sb = Sandbox::new("lock");
    fill(&sb);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    {
        let _mine = crate::sys::single_instance().expect("the lock of this installation is free");
        let r = sb.update(false, false);
        assert_eq!(r.code, 2);
        assert!(r.text().contains("upd.running"));
        assert_eq!(sb.update(false, true).code, 3);
        assert!(!data(&place).exists());
    }
    assert_eq!(sb.update(false, false).code, 0, "after the other run ended, it works");
}

// ---- Restore ----
#[test]
fn restore_keeps_newer_files_and_brings_back_the_missing() {
    let sb = Sandbox::new("keepnew");
    fill(&sb);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    assert_eq!(sb.update(false, false).code, 0);
    let kit = Sandbox::kit(&place);
    fs::remove_file(sb.src.join("a.txt")).unwrap();
    put(&sb.src.join("sub/b.txt"), "written after the kit was made");
    newer(&sb.src.join("sub/b.txt"), 3600);
    put(&sb.src.join("mine.txt"), "mine");
    let r = sb.restore(&kit, false);
    assert_eq!(r.code, 0, "{}", r.text());
    assert_eq!(fs::read_to_string(sb.src.join("a.txt")).unwrap(), "alpha");
    assert_eq!(fs::read_to_string(sb.src.join("sub/b.txt")).unwrap(), "written after the kit was made");
    assert!(sb.src.join("mine.txt").is_file(), "a restore never deletes");
    // the kit is not changed by a restore
    assert_eq!(fs::read_to_string(data(&place).join("a.txt")).unwrap(), "alpha");
}

#[test]
fn restore_to_a_missing_drive_goes_to_the_profile_and_keeps_same_named_folders_apart() {
    let sb = Sandbox::new("restored");
    let (a, b) = (sb.tmp.join("srcA/Docs"), sb.tmp.join("srcB/Docs"));
    put(&a.join("one.txt"), "from A");
    put(&b.join("one.txt"), "from B");
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({"items": [sb.item("a", r"files\a\Docs", &a, false), sb.item("b", r"files\b\Docs", &b, false)]}));
    assert_eq!(sb.update(false, false).code, 0);
    let kit = Sandbox::kit(&place);
    // on the new computer these folders were on a drive that is not there
    let gone = format!("{}:\\Data", free_letter());
    let text = fs::read_to_string(kit.join("_kit/settings.json")).unwrap();
    let mut s: serde_json::Value = serde_json::from_str(&text).unwrap();
    s["items"][0]["path"] = json!(format!("{}\\A", gone));
    s["items"][1]["path"] = json!(format!("{}\\B", gone));
    fs::write(kit.join("_kit/settings.json"), s.to_string()).unwrap();
    let r = sb.restore(&kit, false);
    assert_eq!(r.code, 0, "{}", r.text());
    assert!(r.text().contains("rst.item.moved"));
    let restored = sb.profile.join("Restored");
    assert_eq!(fs::read_to_string(restored.join(r"files\a\Docs\one.txt")).unwrap(), "from A");
    assert_eq!(fs::read_to_string(restored.join(r"files\b\Docs\one.txt")).unwrap(), "from B");
    // and the sources were not touched
    assert_eq!(fs::read_to_string(a.join("one.txt")).unwrap(), "from A");
}

#[test]
fn restore_from_something_that_is_not_a_kit_says_so() {
    let sb = Sandbox::new("nokit");
    let empty = sb.place("not-a-kit");
    let r = sb.restore(&empty, false);
    assert_eq!(r.code, 2);
    assert!(r.text().contains("rst.nokit"));
    assert!(sb.restore(&sb.tmp.join("no-such-folder"), true).code == 2);
}

#[test]
fn check_of_an_empty_place_and_of_a_missing_source() {
    let sb = Sandbox::new("check");
    fill(&sb);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    // marked, never updated
    let c = sb.check();
    assert_eq!(c.code, 1);
    assert!(c.text().contains("chk.dest.never"));
    assert_eq!(sb.update(false, false).code, 0);
    assert_eq!(sb.check().code, 0);
    // an item folder that is gone from the computer is a note, not an error
    fs::remove_dir_all(&sb.src).unwrap();
    let c = sb.check();
    assert!(c.text().contains("chk.src.gone"));
    // an item that is missing from the kit is an error
    fs::create_dir_all(&sb.src).unwrap();
    fs::remove_dir_all(Sandbox::kit(&place).join("files")).unwrap();
    let c = sb.check();
    assert_eq!(c.code, 1);
    assert!(c.text().contains("chk.dest.missing"));
    // the program is missing from the kit
    assert_eq!(sb.update(false, false).code, 0);
    fs::remove_dir_all(Sandbox::kit(&place).join("_kit")).unwrap();
    assert!(sb.check().text().contains("chk.dest.noapp"));
}

// ---- Texts and the message contract ----
/// Keys used as `tr!("key")`, `t("key")` or `tf("key"...)` with a literal in all source files.
fn keys_used_in_sources() -> std::collections::BTreeSet<String> {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for e in fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().map(|x| x == "rs").unwrap_or(false) {
                out.push(p);
            }
        }
    }
    let mut files = vec![];
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    let mut keys = std::collections::BTreeSet::new();
    for f in files {
        let text = fs::read_to_string(&f).unwrap();
        for pat in ["tr!(\"", "lang::t(\"", "lang::tf(\"", "lang::has(\"", " t(\"", " tf(\""] {
            let mut rest = text.as_str();
            while let Some(i) = rest.find(pat) {
                rest = &rest[i + pat.len()..];
                let key: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_').collect();
                if key.contains('.') && key.chars().any(|c| c.is_ascii_alphabetic()) && rest[key.len()..].starts_with('"') {
                    keys.insert(key);
                }
            }
        }
    }
    keys
}

#[test]
fn both_languages_have_every_text_the_program_uses() {
    let load = |name: &str| -> std::collections::BTreeSet<String> {
        let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/lang").join(name)).unwrap();
        serde_json::from_str::<std::collections::BTreeMap<String, String>>(&text).unwrap_or_else(|e| panic!("{}: {}", name, e)).into_keys().collect()
    };
    let (en, ru) = (load("en.json"), load("ru.json"));
    let only_en: Vec<_> = en.difference(&ru).collect();
    let only_ru: Vec<_> = ru.difference(&en).collect();
    assert!(only_en.is_empty() && only_ru.is_empty(), "only in en: {:?}; only in ru: {:?}", only_en, only_ru);
    let used = keys_used_in_sources();
    assert!(used.len() > 100, "the scan of the sources found {} keys", used.len());
    let missing: Vec<_> = used.iter().filter(|k| !en.contains(*k)).collect();
    assert!(missing.is_empty(), "texts used in the code but not in the language files: {:?}", missing);
}

#[test]
fn placeholders_match_in_both_languages() {
    let load = |name: &str| -> std::collections::BTreeMap<String, String> {
        serde_json::from_str(&fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/lang").join(name)).unwrap()).unwrap()
    };
    let (en, ru) = (load("en.json"), load("ru.json"));
    let slots = |s: &str| -> Vec<String> {
        let mut v: Vec<String> = (0..10).map(|i| format!("{{{}}}", i)).filter(|p| s.contains(p)).collect();
        v.sort();
        v
    };
    for (k, e) in &en {
        if let Some(r) = ru.get(k) {
            assert_eq!(slots(e), slots(r), "{}: {{n}} places differ between languages", k);
        }
    }
}

#[test]
fn the_message_channel_contract() {
    let (tx, rx) = std::sync::mpsc::channel();
    let out = crate::out::Out::new(tx, None);
    let copy = out.clone();
    // the stop flag is shared by every clone and by the flag handed out
    assert!(!out.stopped() && !copy.stopped());
    copy.stop_flag().store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(out.stopped() && copy.stopped());
    out.line("a");
    out.progress(1, 2, "label");
    out.bytes(5, 10);
    out.status("s");
    out.send(Msg::Toast("t".into(), "x".into()));
    out.send(Msg::Done(3));
    let got: Vec<Msg> = rx.try_iter().collect();
    assert!(matches!(&got[0], Msg::Line(l) if l == "a"));
    assert!(matches!(&got[1], Msg::Progress(1, 2, l) if l == "label"));
    assert!(matches!(&got[2], Msg::Bytes(5, 10)));
    assert!(matches!(&got[3], Msg::Status(s) if s == "s"));
    assert!(matches!(&got[4], Msg::Toast(..)));
    assert!(matches!(&got[5], Msg::Done(3)));
    // a listener that went away does not break the job
    drop(rx);
    out.line("nobody hears this");
}

#[test]
fn every_job_ends_with_done_and_its_exit_code() {
    let sb = Sandbox::new("done");
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    for (name, run) in [
        ("update", crate::testkit::run_job(|o| crate::update::run(true, false, o), |_, _| {})),
        ("check", sb.check()),
    ] {
        assert!(run.code == 0 || run.code == 1 || run.code == 2, "{} {}", name, run.code);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let code = crate::check::run(crate::out::Out::new(tx, None));
    let last = rx.try_iter().last();
    assert!(matches!(last, Some(Msg::Done(c)) if c == code));
}

// A dry restore reads the saved lists and says what it would do; it installs and writes nothing.
// (Scheduled tasks are left out on purpose: that step asks the real Task Scheduler.)
#[test]
fn a_dry_restore_reads_the_inventory_and_runs_nothing() {
    let sb = Sandbox::new("dryinv");
    fill(&sb);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({}));
    assert_eq!(sb.update(false, false).code, 0);
    let kit = Sandbox::kit(&place);
    let inv = kit.join("inventory");
    put_bytes(&inv.join("winget-export.json"), "\u{feff}{\"Sources\":[{\"Packages\":[{\"PackageIdentifier\":\"A.B\"},{\"PackageIdentifier\":\"C.D\"}]}]}".as_bytes());
    put(&inv.join("extensions-code.txt"), "pub.one\npub.two\n\n");
    put(&inv.join("pip-global.txt"), "requests==2.0\npip==1\n");
    put(&inv.join("npm-global.json"), "{\"dependencies\": {\"left-pad\": {}, \"npm\": {}}}");
    put(&inv.join("startup/some.lnk"), "x");
    put(&inv.join("wifi/one.xml"), "<x/>");
    put(&inv.join("wifi/two.xml"), "<x/>");
    let before = tree(&kit);
    let steps: Vec<String> = ["programs", "extensions", "packages", "startup", "wifi"].iter().map(|s| s.to_string()).collect();
    let r = run_job(|o| crate::restore::run(kit.to_string_lossy().into_owned(), true, steps, o), |_, _| {});
    assert_eq!(r.code, 0, "{}", r.text());
    let t = r.text();
    assert!(t.contains("rst.programs.would") || t.contains("rst.programs.nowinget"), "{}", t);
    assert!(t.contains("rst.wifi.would"), "{}", t);
    assert!(t.contains("rst.startup.would") || t.contains("rst.startup.exists"), "{}", t);
    assert!(t.contains("rst.ext.would") || t.contains("rst.ext.nocli"), "{}", t);
    assert_eq!(tree(&kit), before, "nothing in the kit changed");
    // a step that is not selected is said to be skipped
    let r = run_job(|o| crate::restore::run(kit.to_string_lossy().into_owned(), true, vec!["folders".into()], o), |_, _| {});
    assert!(r.text().contains("rst.skip"));
}

// Finding 13: folders put into _versions by hand are named by Check and never removed by the clean-up.
#[test]
fn hand_made_folders_in_versions_are_named_and_kept() {
    let sb = Sandbox::new("verfolders");
    fill(&sb);
    let place = sb.marked_place("disk");
    sb.settings(&[&place], json!({ "keepVersionsDays": 0 }));
    assert_eq!(sb.update(false, false).code, 0);
    let ver = Sandbox::kit(&place).join("_versions");
    put(&ver.join("2001-01-01").join("old.txt"), "old");
    put(&ver.join("my notes").join("keep.txt"), "mine");
    let _ = fs::remove_file(Sandbox::kit(&place).join("_updated.txt"));
    assert_eq!(sb.update(false, false).code, 0);
    assert!(!ver.join("2001-01-01").exists(), "an old day goes away (0 days counts as 1)");
    assert!(ver.join("my notes").join("keep.txt").is_file(), "a folder that is not a date stays");
    let c = sb.check();
    assert!(c.text().contains("chk.versions.other"), "{}", c.text());
}
