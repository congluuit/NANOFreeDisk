use std::fs;
use std::path::{Path, PathBuf};

use super::*;

/// Drives rooted at folders of a temp dir: `c` holds Windows, `e` is a second
/// fixed drive, `u` a USB stick, `n` a network share.
struct FakeEnv {
    drives: Vec<Drive>,
    procs: Vec<Proc>,
}

fn drive(root: &Path, kind: DriveKind, available: u64, system: bool) -> Drive {
    Drive {
        root: root.into(),
        label: String::new(),
        fs: "NTFS".into(),
        kind,
        available,
        system,
    }
}

impl FakeEnv {
    fn new(base: &Path) -> Self {
        for d in ["c", "e", "u", "n"] {
            fs::create_dir_all(base.join(d)).expect("mkdir");
        }
        Self {
            drives: vec![
                drive(&base.join("c"), DriveKind::Fixed, 50 << 30, true),
                drive(&base.join("e"), DriveKind::Fixed, 500 << 30, false),
                drive(&base.join("u"), DriveKind::Removable, 64 << 30, false),
                drive(&base.join("n"), DriveKind::Network, 1 << 40, false),
            ],
            procs: Vec::new(),
        }
    }
}

impl Env for FakeEnv {
    fn volume_of(&self, path: &Path) -> Option<Drive> {
        drive_of(&self.drives, path)
    }
    fn processes(&self) -> Vec<Proc> {
        self.procs.clone()
    }
}

fn put(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, vec![1u8; bytes]).expect("write");
}

/// Zalo's four folders under `<base>\c\Users\u`, like Zalo PC 26.x makes them.
fn install(base: &Path) -> Roots {
    let home = base.join("c").join("Users").join("u");
    let appdata = home.join("AppData").join("Roaming");
    let local = home.join("AppData").join("Local");
    let data = appdata.join("ZaloData");
    put(&data.join("Database").join("chat.db"), 4000);
    put(&data.join("ftsm_123.db"), 300);
    put(
        &data
            .join("Partitions")
            .join("zalo")
            .join("Cache")
            .join("f_1"),
        200,
    );
    put(&data.join("Partitions/zalo/Local Storage/x"), 20);
    put(&data.join("GPUCache").join("data_0"), 100);
    put(&data.join("logs").join("main.log"), 50);
    put(&data.join("crash.dmp"), 70);
    put(
        &data.join("Local Storage").join("leveldb").join("x.ldb"),
        10,
    );
    let pc = local.join("ZaloPC");
    let dl = pc.join("123").join("ZaloDownloads");
    put(&dl.join("video").join("v.mp4"), 9000);
    put(&dl.join("picture").join("p.jpg"), 800);
    put(&dl.join("richThumb").join("t.jpg"), 30);
    put(&pc.join("123").join("sticker").join("s.png"), 40);
    put(&pc.join("update").join("ZaloModule-1.zip"), 600);
    let app = local.join("Programs").join("Zalo");
    put(&app.join("Zalo.exe"), 2000);
    put(&app.join("Zalo-26.9.10").join("app.asar"), 5000);
    put(&app.join("Zalo-26.11.12").join("app.asar"), 7000);
    put(&app.join("Zalo-26.10.20").join("app.asar"), 6000);
    put(&local.join("zalo-updater").join("installer.exe"), 5000);
    put(
        &home
            .join("Documents")
            .join("Zalo Received Files")
            .join("doc.pdf"),
        25,
    );
    Roots {
        appdata: Some(appdata),
        local: Some(local),
        home: Some(home),
        system_root: Some(base.join("c").join("Windows")),
    }
}

fn part(f: &ZaloFolder, id: &str) -> Option<u64> {
    f.parts.iter().find(|p| p.id == id).map(|p| p.files)
}

fn folder(s: &ZaloStatus, kind: FolderKind) -> &ZaloFolder {
    s.folders.iter().find(|f| f.kind == kind).expect("folder")
}

fn issue_codes(list: &[Issue]) -> Vec<&'static str> {
    list.iter().map(|i| i.code).collect()
}

#[test]
fn ids_round_trip() {
    for k in FolderKind::ALL {
        assert_eq!(FolderKind::parse(k.id()), Some(k));
    }
    assert_eq!(FolderKind::parse("ZaloData"), None);
    assert_eq!(
        serde_json::to_string(&FolderKind::Downloads).expect("json"),
        "\"downloads\""
    );
}

#[test]
fn names_map_to_parts() {
    assert_eq!(data_part("Database"), "chats");
    assert_eq!(data_part("ftsm_42.db-wal"), "search-index");
    assert_eq!(data_part("Code Cache"), "cache");
    assert_eq!(data_part("Databases"), "chats");
    assert_eq!(data_part("zalo.log"), "logs");
    assert_eq!(data_part("crash.dmp"), "logs");
    assert_eq!(data_part("IndexedDB"), "other");
    assert_eq!(download_part("Video"), "video");
    assert_eq!(download_part("fileThumb"), "thumbnails");
    assert_eq!(download_part("fileNoise"), "file");
    assert_eq!(version_of("Zalo-26.11.12"), Some(vec![26, 11, 12]));
    assert_eq!(version_of("Zalo-beta"), None);
    assert_eq!(version_of("resources"), None);
    assert!(version_of("Zalo-26.11.12") > version_of("Zalo-26.9.10"));
}

#[test]
fn status_breaks_every_folder_down() {
    let dir = tempfile::tempdir().expect("tmp");
    let roots = install(dir.path());
    let env = FakeEnv::new(dir.path());
    let s = status(&roots, &env);
    assert!(s.found);
    assert_eq!(s.folders.len(), 4);
    assert!(s.running.is_empty());
    assert_eq!(
        s.system_drive.as_deref(),
        Some(dir.path().join("c").as_path())
    );

    let data = folder(&s, FolderKind::Data);
    assert_eq!(data.placement, Placement::Local);
    assert!(data.on_system_drive);
    assert_eq!(data.files, 8);
    assert_eq!(part(data, "chats"), Some(1));
    assert_eq!(part(data, "search-index"), Some(1));
    assert_eq!(part(data, "cache"), Some(2));
    assert_eq!(part(data, "logs"), Some(2));
    // Local Storage, also the one inside a partition
    assert_eq!(part(data, "other"), Some(2));
    assert!(!data.has_links);

    let pc = folder(&s, FolderKind::Downloads);
    assert_eq!(part(pc, "video"), Some(1));
    assert_eq!(part(pc, "picture"), Some(1));
    assert_eq!(part(pc, "thumbnails"), Some(1));
    assert_eq!(part(pc, "stickers"), Some(1));
    assert_eq!(part(pc, "update"), Some(1));
    assert_eq!(pc.parts[0].id, "video", "largest first");

    let app = folder(&s, FolderKind::App);
    assert_eq!(part(app, "current-version"), Some(1));
    assert_eq!(part(app, "old-versions"), Some(2));
    assert_eq!(part(app, "app-files"), Some(1));

    assert_eq!(part(folder(&s, FolderKind::Updater), "updater"), Some(1));
    let r = s.received.expect("received files");
    assert_eq!(r.files, 1);
}

#[test]
fn nothing_installed() {
    let dir = tempfile::tempdir().expect("tmp");
    let env = FakeEnv::new(dir.path());
    let roots = Roots {
        appdata: Some(dir.path().join("c").join("a")),
        local: Some(dir.path().join("c").join("l")),
        home: Some(dir.path().join("c").join("h")),
        system_root: None,
    };
    let s = status(&roots, &env);
    assert!(!s.found);
    assert!(s.folders.iter().all(|f| f.placement == Placement::Missing));
    assert!(s.received.is_none());
}

#[test]
fn zalo_processes_by_name_or_folder() {
    let dirs = vec![
        PathBuf::from(r"C:\L\Programs\Zalo"),
        PathBuf::from(r"E:\Z\ZaloPC"),
    ];
    let procs = vec![
        Proc {
            name: "Zalo.exe".into(),
            image: None,
        },
        Proc {
            name: "zalo.exe".into(),
            image: None,
        },
        Proc {
            name: "ZaloCall.exe".into(),
            image: None,
        },
        Proc {
            name: "installer.exe".into(),
            image: Some(PathBuf::from(r"e:\z\zalopc\update\installer.exe")),
        },
        Proc {
            name: "notepad.exe".into(),
            image: Some(PathBuf::from(r"C:\Windows\notepad.exe")),
        },
    ];
    assert_eq!(
        zalo_processes(&procs, &dirs),
        vec!["installer.exe", "Zalo.exe", "ZaloCall.exe"]
    );
}

#[test]
fn plan_out_ready_to_another_fixed_drive() {
    let dir = tempfile::tempdir().expect("tmp");
    let roots = install(dir.path());
    let env = FakeEnv::new(dir.path());
    let s = status(&roots, &env);
    let dest = dir.path().join("e").join("NANOFreeDisk").join("Zalo");
    let kinds = [FolderKind::Data, FolderKind::Downloads];
    let plan = plan_out(&s, &kinds, &dest, &roots, &env);
    assert!(plan.ready(), "{:?}", plan.blockers);
    assert!(plan.warnings.is_empty());
    assert_eq!(plan.items.len(), 2);
    assert_eq!(plan.items[0].target, dest.join("ZaloData"));
    assert_eq!(plan.items[1].target, dest.join("ZaloPC"));
    assert_eq!(
        plan.bytes,
        folder(&s, FolderKind::Data).bytes + folder(&s, FolderKind::Downloads).bytes
    );
    assert_eq!(plan.drive.as_ref().map(|d| d.kind), Some(DriveKind::Fixed));
}

#[test]
fn plan_out_blockers() {
    let dir = tempfile::tempdir().expect("tmp");
    let roots = install(dir.path());
    let mut env = FakeEnv::new(dir.path());
    let s = status(&roots, &env);
    let kinds = [FolderKind::Data];
    let codes = |s: &ZaloStatus, dest: &Path, env: &FakeEnv| {
        issue_codes(&plan_out(s, &kinds, dest, &roots, env).blockers)
    };

    // same drive, the Windows folder, inside Zalo's own folders
    assert!(codes(&s, &dir.path().join("c").join("Moved"), &env).contains(&"dest-same-drive"));
    assert!(
        codes(&s, &dir.path().join("c").join("Windows").join("x"), &env)
            .contains(&"dest-system-folder")
    );
    let inside = roots.path(FolderKind::Downloads).expect("pc").join("x");
    assert!(codes(&s, &inside, &env).contains(&"dest-inside-zalo"));
    // network, unknown drive, relative path
    assert!(codes(&s, &dir.path().join("n").join("Z"), &env).contains(&"dest-network"));
    assert!(codes(&s, &dir.path().join("nowhere"), &env).contains(&"dest-unknown-drive"));
    assert_eq!(
        codes(&s, Path::new("relative"), &env),
        vec!["dest-not-absolute"]
    );
    // a folder with something in it already
    let dest = dir.path().join("e").join("Z");
    put(&dest.join("ZaloData").join("mine.txt"), 1);
    assert!(codes(&s, &dest, &env).contains(&"dest-not-empty"));
    // nothing picked
    assert_eq!(
        issue_codes(&plan_out(&s, &[], &dest, &roots, &env).blockers),
        vec!["nothing-picked"]
    );
    // too little space
    env.drives[1].available = 10;
    let dest = dir.path().join("e").join("Free");
    let plan = plan_out(&s, &kinds, &dest, &roots, &env);
    let space = plan
        .blockers
        .iter()
        .find(|i| i.code == "not-enough-space")
        .expect("space");
    assert_eq!(space.need, Some(space_needed(plan.bytes)));
    assert_eq!(space.have, Some(10));
    // FAT32 cannot hold files over 4 GB
    env.drives[1].available = 500 << 30;
    env.drives[1].fs = "FAT32".into();
    assert!(codes(&s, &dest, &env).contains(&"dest-fat32"));
    env.drives[1].fs = "NTFS".into();
    // Zalo is running
    env.procs.push(Proc {
        name: "Zalo.exe".into(),
        image: None,
    });
    let s = status(&roots, &env);
    let plan = plan_out(&s, &kinds, &dest, &roots, &env);
    let run = plan
        .blockers
        .iter()
        .find(|i| i.code == "zalo-running")
        .expect("running");
    assert_eq!(run.names, vec!["Zalo.exe"]);
    // not on Windows
    let mut mac = s.clone();
    mac.can_move = false;
    assert_eq!(
        issue_codes(&plan_out(&mac, &kinds, &dest, &roots, &env).blockers),
        vec!["unsupported"]
    );
}

#[test]
fn plan_out_to_a_usb_stick_needs_a_yes() {
    let dir = tempfile::tempdir().expect("tmp");
    let roots = install(dir.path());
    let env = FakeEnv::new(dir.path());
    let s = status(&roots, &env);
    let plan = plan_out(
        &s,
        &[FolderKind::Updater],
        &dir.path().join("u").join("Z"),
        &roots,
        &env,
    );
    assert!(plan.ready());
    assert_eq!(issue_codes(&plan.warnings), vec!["dest-removable"]);
}

#[test]
fn moving_back_needs_a_link() {
    let dir = tempfile::tempdir().expect("tmp");
    let roots = install(dir.path());
    let env = FakeEnv::new(dir.path());
    let s = status(&roots, &env);
    let plan = plan_back(&s, &[FolderKind::Data], &env);
    assert_eq!(issue_codes(&plan.blockers), vec!["not-linked"]);
}

#[test]
fn recover_all_without_journals_is_quiet() {
    let dir = tempfile::tempdir().expect("tmp");
    assert!(recover_all(dir.path()).is_empty());
    assert_eq!(
        journal_path(dir.path(), FolderKind::App),
        dir.path().join("zalo-app.json")
    );
}

#[cfg(windows)]
mod windows {
    use std::sync::atomic::AtomicBool;

    use super::*;

    /// The four folders already moved by hand: links to `e\ChatSoftware\Zalo`.
    fn moved_by_hand(base: &Path, roots: &Roots) {
        let to = base.join("e").join("ChatSoftware").join("Zalo");
        fs::create_dir_all(&to).expect("mkdir");
        for k in FolderKind::ALL {
            let p = roots.path(k).expect("path");
            let t = to.join(k.dir_name());
            fs::rename(&p, &t).expect("move");
            junction::create(&p, &t).expect("junction");
        }
    }

    #[test]
    fn folders_moved_by_hand_show_as_linked_and_cannot_move_again() {
        let dir = tempfile::tempdir().expect("tmp");
        let roots = install(dir.path());
        moved_by_hand(dir.path(), &roots);
        let env = FakeEnv::new(dir.path());
        let s = status(&roots, &env);
        for f in &s.folders {
            assert_eq!(f.placement, Placement::Linked, "{:?}", f.kind);
            assert_eq!(f.link_kind, Some("junction"));
            assert!(!f.on_system_drive);
            assert_eq!(f.drive.as_deref(), Some(dir.path().join("e").as_path()));
            assert!(f.bytes > 0);
        }
        assert_eq!(part(folder(&s, FolderKind::Data), "chats"), Some(1));
        let plan = plan_out(
            &s,
            &FolderKind::ALL,
            &dir.path().join("u").join("Z"),
            &roots,
            &env,
        );
        assert_eq!(plan.blockers.len(), 4);
        assert!(plan.blockers.iter().all(|i| i.code == "already-linked"));
    }

    #[test]
    fn broken_link_is_reported() {
        let dir = tempfile::tempdir().expect("tmp");
        let roots = install(dir.path());
        let data = roots.path(FolderKind::Data).expect("data");
        relocate::remove_tree(&data).expect("rm");
        junction::create(&data, &dir.path().join("e").join("gone")).expect("junction");
        let env = FakeEnv::new(dir.path());
        let s = status(&roots, &env);
        let f = folder(&s, FolderKind::Data);
        assert_eq!(f.placement, Placement::Broken);
        assert!(f.target.is_some());
        assert_eq!(
            issue_codes(&plan_back(&s, &[FolderKind::Data], &env).blockers),
            vec!["broken-link"]
        );
    }

    #[test]
    fn run_moves_out_and_back() {
        let dir = tempfile::tempdir().expect("tmp");
        let roots = install(dir.path());
        let env = FakeEnv::new(dir.path());
        let journals = dir.path().join("state");
        let dest = dir.path().join("e").join("NANOFreeDisk").join("Zalo");
        let s = status(&roots, &env);
        let plan = plan_out(&s, &FolderKind::ALL, &dest, &roots, &env);
        assert!(plan.ready(), "{:?}", plan.blockers);
        let cancel = AtomicBool::new(false);
        let out = run(&plan, &journals, 1, &cancel, &|_, _| {});
        assert_eq!(out.len(), 4);
        assert!(out.iter().all(|o| o.ok), "{out:?}");

        let s = status(&roots, &env);
        assert!(s.folders.iter().all(|f| f.placement == Placement::Linked));
        assert!(s.folders.iter().all(|f| !f.on_system_drive));
        assert!(
            dest.join("ZaloData")
                .join("Database")
                .join("chat.db")
                .exists()
        );

        let plan = plan_back(&s, &FolderKind::ALL, &env);
        assert!(plan.ready(), "{:?}", plan.blockers);
        let back = run(&plan, &journals, 2, &cancel, &|_, _| {});
        assert!(back.iter().all(|o| o.ok), "{back:?}");
        let s = status(&roots, &env);
        assert!(s.folders.iter().all(|f| f.placement == Placement::Local));
        assert!(!dest.join("ZaloData").exists());
        assert!(recover_all(&journals).is_empty());
    }
}
