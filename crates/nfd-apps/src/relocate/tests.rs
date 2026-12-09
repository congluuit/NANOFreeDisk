use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

use super::*;

/// A folder like `ZaloData`: a database, logs, an empty folder, a read-only file
/// and one file bigger than a hash chunk.
fn fixture(root: &Path) -> PathBuf {
    let dir = root.join("src").join("ZaloData");
    fs::create_dir_all(dir.join("Database")).expect("mkdir");
    fs::create_dir_all(dir.join("logs")).expect("mkdir");
    fs::create_dir_all(dir.join("empty")).expect("mkdir");
    fs::write(dir.join("Database").join("chat.db"), b"messages").expect("write");
    fs::write(dir.join("logs").join("a.log"), b"log line").expect("write");
    let big: Vec<u8> = (0..(3 * CHUNK + 17)).map(|i| (i % 251) as u8).collect();
    fs::write(dir.join("big.bin"), big).expect("write");
    let ro = dir.join("readonly.txt");
    fs::write(&ro, b"ro").expect("write");
    let mut perm = fs::metadata(&ro).expect("meta").permissions();
    perm.set_readonly(true);
    fs::set_permissions(&ro, perm).expect("readonly");
    dir
}

/// Relative path → contents of every file under `dir` (sorted).
fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).expect("list").flatten() {
            let p = e.path();
            let rel = p
                .strip_prefix(dir)
                .expect("inside")
                .to_string_lossy()
                .replace('\\', "/");
            if p.is_dir() {
                out.push((format!("{rel}/"), Vec::new()));
                stack.push(p);
            } else {
                out.push((rel, fs::read(&p).expect("read")));
            }
        }
    }
    out.sort();
    out
}

fn journal(root: &Path) -> PathBuf {
    root.join("state").join("zalo-data.json")
}

fn write_j(path: &Path, j: &Journal) {
    write_journal(path, j).expect("journal");
}

fn journal_of(direction: Direction, link: &Path, target: &Path, step: Step) -> Journal {
    Journal {
        version: JOURNAL_VERSION,
        direction,
        link: link.into(),
        target: target.into(),
        step,
        target_existed: false,
        started_at: 1,
    }
}

#[test]
fn paths_compare_like_windows() {
    assert!(is_within(Path::new(r"C:\A\b"), Path::new(r"c:\a")));
    assert!(is_within(Path::new(r"C:\A"), Path::new(r"C:\a\")));
    assert!(!is_within(Path::new(r"C:\Ab"), Path::new(r"C:\A")));
    assert_eq!(
        sibling(Path::new(r"C:\x\ZaloData"), MOVING_SUFFIX),
        Path::new(r"C:\x\ZaloData.nfd-moving")
    );
}

#[test]
fn remove_tree_clears_read_only_files() {
    let dir = tempfile::tempdir().expect("tmp");
    let src = fixture(dir.path());
    remove_tree(&src).expect("removed");
    assert!(!src.exists());
    remove_tree(&src).expect("a missing tree is fine");
}

#[test]
fn copy_and_verify_reproduce_the_tree() {
    let dir = tempfile::tempdir().expect("tmp");
    let src = fixture(dir.path());
    let dst = dir.path().join("dst");
    fs::create_dir(&dst).expect("mkdir");
    let (bytes, files) = measure(&src).expect("measure");
    assert_eq!(files, 4);
    let seen = Mutex::new(Vec::new());
    let progress = |p: Progress| seen.lock().expect("lock").push(p);
    let ctl = Control {
        progress: Some(&progress),
        ..Control::default()
    };
    let mut done = 0;
    copy_tree(&src, &dst, &ctl, &mut done, bytes).expect("copy");
    assert_eq!(done, bytes);
    let mut checked = 0;
    verify_tree(&src, &dst, &ctl, &mut checked, bytes).expect("same");
    assert_eq!(snapshot(&src), snapshot(&dst));
    {
        // release the lock before verify_tree reports progress again
        let seen = seen.lock().expect("lock");
        assert!(
            seen.iter()
                .any(|p| p.phase == Phase::Copy && p.done == bytes)
        );
        assert!(seen.iter().any(|p| p.phase == Phase::Verify));
    }
    // an extra file in the copy is a difference too
    fs::write(dst.join("extra"), b"x").expect("write");
    assert!(matches!(
        verify_tree(&src, &dst, &ctl, &mut 0, bytes),
        Err(Error::Mismatch(_))
    ));
}

#[test]
fn no_journal_nothing_to_recover() {
    let dir = tempfile::tempdir().expect("tmp");
    assert_eq!(recover(&journal(dir.path())), None);
}

#[test]
fn unreadable_journal_is_left_alone() {
    let dir = tempfile::tempdir().expect("tmp");
    let j = journal(dir.path());
    fs::create_dir_all(j.parent().expect("parent")).expect("mkdir");
    fs::write(&j, b"{ not json").expect("write");
    assert!(matches!(recover(&j), Some(Recovery::Unreadable { .. })));
    assert!(j.exists());
}

#[test]
fn recover_while_copying_drops_the_partial_copy() {
    let dir = tempfile::tempdir().expect("tmp");
    let src = fixture(dir.path());
    let before = snapshot(&src);
    let target = dir.path().join("E").join("ZaloData");
    fs::create_dir_all(target.join("Database")).expect("partial copy");
    fs::write(target.join("Database").join("chat.db"), b"mess").expect("partial");
    let j = journal(dir.path());
    write_j(
        &j,
        &journal_of(Direction::Out, &src, &target, Step::Copying),
    );
    assert!(matches!(recover(&j), Some(Recovery::RolledBack { .. })));
    assert!(!target.exists());
    assert_eq!(snapshot(&src), before);
    assert!(!j.exists());
}

#[test]
fn recover_after_rename_without_junction_puts_the_original_back() {
    let dir = tempfile::tempdir().expect("tmp");
    let src = fixture(dir.path());
    let before = snapshot(&src);
    let target = dir.path().join("E").join("ZaloData");
    fs::create_dir_all(target.parent().expect("parent")).expect("mkdir");
    copy_full(&src, &target);
    let staging = sibling(&src, MOVING_SUFFIX);
    fs::rename(&src, &staging).expect("rename");
    let j = journal(dir.path());
    write_j(
        &j,
        &journal_of(Direction::Out, &src, &target, Step::Switching),
    );
    assert!(matches!(recover(&j), Some(Recovery::RolledBack { .. })));
    assert_eq!(snapshot(&src), before);
    assert!(!staging.exists());
    assert!(!target.exists());
}

#[test]
fn recover_never_guesses_when_both_copies_are_real_folders() {
    let dir = tempfile::tempdir().expect("tmp");
    let src = fixture(dir.path());
    let staging = sibling(&src, MOVING_SUFFIX);
    fs::create_dir(&staging).expect("mkdir");
    fs::write(staging.join("x"), b"x").expect("write");
    let target = dir.path().join("E").join("ZaloData");
    fs::create_dir_all(&target).expect("mkdir");
    let j = journal(dir.path());
    write_j(
        &j,
        &journal_of(Direction::Out, &src, &target, Step::Cleanup),
    );
    assert!(matches!(
        recover(&j),
        Some(Recovery::NeedsAttention {
            step: Step::Cleanup,
            ..
        })
    ));
    assert!(staging.join("x").exists() && target.exists() && src.exists());
    assert!(j.exists(), "the journal stays for the next look");
}

#[test]
fn recover_refuses_a_journal_that_overlaps() {
    let dir = tempfile::tempdir().expect("tmp");
    let src = fixture(dir.path());
    let j = journal(dir.path());
    write_j(
        &j,
        &journal_of(Direction::Out, &src, &src.join("inner"), Step::Copying),
    );
    assert!(matches!(recover(&j), Some(Recovery::NeedsAttention { .. })));
    assert!(src.join("Database").join("chat.db").exists());
}

#[test]
fn recover_moving_back_after_unlink_finishes() {
    let dir = tempfile::tempdir().expect("tmp");
    let target = fixture(dir.path());
    let before = snapshot(&target);
    let link = dir.path().join("C").join("ZaloData");
    fs::create_dir_all(link.parent().expect("parent")).expect("mkdir");
    let staging = sibling(&link, BACK_SUFFIX);
    copy_full(&target, &staging);
    let j = journal(dir.path());
    write_j(
        &j,
        &journal_of(Direction::Back, &link, &target, Step::Switching),
    );
    assert!(matches!(recover(&j), Some(Recovery::Finished { .. })));
    assert_eq!(snapshot(&link), before);
    assert!(!target.exists() && !staging.exists() && !j.exists());
}

fn copy_full(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("mkdir");
    let (bytes, _) = measure(src).expect("measure");
    copy_tree(src, dst, &Control::default(), &mut 0, bytes).expect("copy");
}

#[cfg(windows)]
mod windows {
    use super::*;

    fn ctl_failing(at: FailAt) -> Control<'static> {
        Control {
            fail_at: Some(at),
            ..Control::default()
        }
    }

    /// Everything as before a failed move out.
    fn assert_untouched(src: &Path, target: &Path, before: &[(String, Vec<u8>)], j: &Path) {
        assert_eq!(kind_of(src), Kind::Folder, "the original is a real folder");
        assert_eq!(snapshot(src), before);
        assert!(!sibling(src, MOVING_SUFFIX).exists());
        assert!(!target.exists(), "the copy is gone");
        assert!(!j.exists(), "no journal left");
    }

    #[test]
    fn move_out_and_back() {
        let dir = tempfile::tempdir().expect("tmp");
        let src = fixture(dir.path());
        let before = snapshot(&src);
        let target = dir.path().join("E").join("NANOFreeDisk").join("ZaloData");
        let j = journal(dir.path());

        let done = move_out(&src, &target, &j, 1, &Control::default()).expect("moved");
        assert_eq!(done.files, 4);
        assert_eq!(done.leftover, None);
        assert_eq!(kind_of(&src), Kind::Link);
        assert!(junction_points_at(&src, &target));
        assert_eq!(
            snapshot(&src),
            before,
            "the old path still shows everything"
        );
        assert_eq!(snapshot(&target), before);
        assert!(!sibling(&src, MOVING_SUFFIX).exists());
        assert!(!j.exists());
        // writes through the old path land on the new drive
        fs::write(src.join("Database").join("new.db"), b"n").expect("write");
        assert!(target.join("Database").join("new.db").exists());

        let back = move_back(&src, &j, 2, &Control::default()).expect("back");
        assert_eq!(back.files, 5);
        assert_eq!(kind_of(&src), Kind::Folder);
        assert!(!target.exists());
        assert!(src.join("Database").join("new.db").exists());
        assert!(!sibling(&src, BACK_SUFFIX).exists());
        assert!(!j.exists());
    }

    #[test]
    fn move_out_into_an_empty_folder_but_never_a_full_one() {
        let dir = tempfile::tempdir().expect("tmp");
        let src = fixture(dir.path());
        let before = snapshot(&src);
        let target = dir.path().join("E").join("ZaloData");
        fs::create_dir_all(&target).expect("mkdir");
        fs::write(target.join("someone-elses.txt"), b"keep").expect("write");
        let j = journal(dir.path());
        let e = move_out(&src, &target, &j, 1, &Control::default()).expect_err("refused");
        assert_eq!(e.code(), "dest-not-empty");
        assert_eq!(snapshot(&src), before);
        assert!(target.join("someone-elses.txt").exists());

        fs::remove_file(target.join("someone-elses.txt")).expect("rm");
        move_out(&src, &target, &j, 1, &ctl_failing(FailAt::AfterRename)).expect_err("fails");
        assert!(target.is_dir(), "an empty folder that was there stays");
        assert_eq!(snapshot(&src), before);
        move_out(&src, &target, &j, 1, &Control::default()).expect("moved");
    }

    #[test]
    fn refuses_links() {
        let dir = tempfile::tempdir().expect("tmp");
        let src = fixture(dir.path());
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).expect("mkdir");
        let j = journal(dir.path());
        // a link inside: never copied as a folder, never followed
        junction::create(&src.join("inner-link"), &elsewhere).expect("junction");
        let target = dir.path().join("E").join("ZaloData");
        let e = move_out(&src, &target, &j, 1, &Control::default()).expect_err("refused");
        assert_eq!(e.code(), "contains-links");
        assert!(!target.exists() && !j.exists());
        junction::remove(&src.join("inner-link")).expect("rm");
        // the folder itself is a link: already moved
        let link = dir.path().join("linked");
        junction::create(&link, &src).expect("junction");
        let e = move_out(&link, &target, &j, 1, &Control::default()).expect_err("refused");
        assert_eq!(e.code(), "already-linked");
        // moving back a real folder
        let e = move_back(&src, &j, 1, &Control::default()).expect_err("refused");
        assert_eq!(e.code(), "not-linked");
    }

    #[test]
    fn refuses_while_a_journal_is_pending() {
        let dir = tempfile::tempdir().expect("tmp");
        let src = fixture(dir.path());
        let target = dir.path().join("E").join("ZaloData");
        let j = journal(dir.path());
        write_j(
            &j,
            &journal_of(Direction::Out, &src, &target, Step::Copying),
        );
        let e = move_out(&src, &target, &j, 1, &Control::default()).expect_err("refused");
        assert_eq!(e.code(), "journal-pending");
    }

    #[test]
    fn a_differing_copy_undoes_the_move() {
        let dir = tempfile::tempdir().expect("tmp");
        let src = fixture(dir.path());
        let before = snapshot(&src);
        let target = dir.path().join("E").join("ZaloData");
        let j = journal(dir.path());
        let e = move_out(&src, &target, &j, 1, &ctl_failing(FailAt::CorruptCopy)).expect_err("x");
        assert_eq!(e.code(), "verify-failed");
        assert_untouched(&src, &target, &before, &j);
    }

    #[test]
    fn failing_after_rename_or_junction_undoes_the_move() {
        for at in [FailAt::AfterRename, FailAt::AfterJunction] {
            let dir = tempfile::tempdir().expect("tmp");
            let src = fixture(dir.path());
            let before = snapshot(&src);
            let target = dir.path().join("E").join("ZaloData");
            let j = journal(dir.path());
            let e = move_out(&src, &target, &j, 1, &ctl_failing(at)).expect_err("fails");
            assert_eq!(e.code(), "io-restored", "{at:?}");
            assert_untouched(&src, &target, &before, &j);
        }
    }

    #[test]
    fn cancel_undoes_the_move() {
        let dir = tempfile::tempdir().expect("tmp");
        let src = fixture(dir.path());
        let before = snapshot(&src);
        let target = dir.path().join("E").join("ZaloData");
        let j = journal(dir.path());
        let stop = AtomicBool::new(true);
        let ctl = Control {
            cancel: Some(&stop),
            ..Control::default()
        };
        let e = move_out(&src, &target, &j, 1, &ctl).expect_err("cancelled");
        assert_eq!(e.code(), "cancelled");
        assert_untouched(&src, &target, &before, &j);
    }

    #[test]
    fn failing_move_back_keeps_the_junction() {
        for at in [FailAt::CorruptCopy, FailAt::AfterUnlink] {
            let dir = tempfile::tempdir().expect("tmp");
            let src = fixture(dir.path());
            let before = snapshot(&src);
            let target = dir.path().join("E").join("ZaloData");
            let j = journal(dir.path());
            move_out(&src, &target, &j, 1, &Control::default()).expect("moved");
            let e = move_back(&src, &j, 2, &ctl_failing(at)).expect_err("fails");
            assert!(
                matches!(e.code(), "verify-failed" | "io-restored"),
                "{at:?}: {e}"
            );
            assert!(junction_points_at(&src, &target), "{at:?}");
            assert_eq!(snapshot(&target), before);
            assert!(!sibling(&src, BACK_SUFFIX).exists());
            assert!(!j.exists());
        }
    }

    #[test]
    fn broken_link_cannot_move_back() {
        let dir = tempfile::tempdir().expect("tmp");
        let link = dir.path().join("ZaloData");
        junction::create(&link, &dir.path().join("gone")).expect("junction");
        let e = move_back(&link, &journal(dir.path()), 1, &Control::default()).expect_err("x");
        assert_eq!(e.code(), "broken-link");
        assert_eq!(kind_of(&link), Kind::Link);
    }

    #[test]
    fn recover_with_junction_in_place_finishes() {
        let dir = tempfile::tempdir().expect("tmp");
        let src = fixture(dir.path());
        let before = snapshot(&src);
        let target = dir.path().join("E").join("ZaloData");
        copy_full(&src, &target);
        let staging = sibling(&src, MOVING_SUFFIX);
        fs::rename(&src, &staging).expect("rename");
        junction::create(&src, &target).expect("junction");
        let j = journal(dir.path());
        write_j(
            &j,
            &journal_of(Direction::Out, &src, &target, Step::Switching),
        );
        assert!(matches!(recover(&j), Some(Recovery::Finished { .. })));
        assert!(!staging.exists());
        assert_eq!(snapshot(&src), before);
        assert!(!j.exists());
    }

    #[test]
    fn recover_moving_back_with_junction_still_there_rolls_back() {
        let dir = tempfile::tempdir().expect("tmp");
        let target = fixture(dir.path());
        let link = dir.path().join("C").join("ZaloData");
        fs::create_dir_all(link.parent().expect("parent")).expect("mkdir");
        junction::create(&link, &target).expect("junction");
        let staging = sibling(&link, BACK_SUFFIX);
        copy_full(&target, &staging);
        let j = journal(dir.path());
        write_j(
            &j,
            &journal_of(Direction::Back, &link, &target, Step::Copying),
        );
        assert!(matches!(recover(&j), Some(Recovery::RolledBack { .. })));
        assert!(!staging.exists());
        assert!(junction_points_at(&link, &target));
    }
}
