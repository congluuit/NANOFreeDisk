//! Zalo PC (`docs/ZALO.md`): where its four folders are, how much each part
//! takes, which folders already live on another drive (a junction or a symbolic
//! link at the usual path), and moving them there and back with [`relocate`].
//!
//! Layout of Zalo PC 26.x on Windows:
//!
//! * `%APPDATA%\ZaloData`: the chat database (`Database`), the search index
//!   (`ftsm_<uid>.db`), the web engine's caches, logs and crash dumps. Older
//!   versions kept downloads here too (`media\<uid>\ZaloDownloads`).
//! * `%LOCALAPPDATA%\ZaloPC`: `<uid>\ZaloDownloads\{video,picture,file,voice,
//!   resource,…}` (photos, videos and files opened in chats), `<uid>\sticker`,
//!   `update` (the next version's package).
//! * `%LOCALAPPDATA%\Programs\Zalo`: the app, one `Zalo-x.y.z` folder per version
//!   (the newest runs).
//! * `%LOCALAPPDATA%\zalo-updater`: the updater's installer.
//! * `Documents\Zalo Received Files`: files the user saved on purpose. Shown with
//!   its size, never moved or cleaned (Zalo's own settings change it).
//!
//! On macOS Zalo keeps `~/Library/Application Support/ZaloData`; it is listed, but
//! moving is Windows-only.
//!
//! Nothing here deletes anything: cleaning Zalo's junk goes through the rule packs
//! (`zalo.*` rules) and the Clean pipeline, moving through [`relocate`].

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use nfd_platform::Platform;
use nfd_platform::fsinfo::{self, LinkKind};
use nfd_platform::junction;
use serde::{Serialize, Serializer};

use crate::relocate::{self, Control, Direction, Progress, Recovery, is_within};

/// Entries visited per folder before the sizes count as a lower bound.
const MAX_ENTRIES: u64 = 5_000_000;
/// Free space kept on the destination besides the folders themselves.
const MARGIN_FIXED: u64 = 512 * 1024 * 1024;

/// One of Zalo's four folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FolderKind {
    /// `%APPDATA%\ZaloData`: chats, search index, caches, logs.
    Data,
    /// `%LOCALAPPDATA%\ZaloPC`: downloaded photos, videos, files, stickers.
    Downloads,
    /// `%LOCALAPPDATA%\Programs\Zalo`: the app.
    App,
    /// `%LOCALAPPDATA%\zalo-updater`: the updater.
    Updater,
}

impl FolderKind {
    pub const ALL: [Self; 4] = [Self::Data, Self::Downloads, Self::App, Self::Updater];

    /// Id used by the UI and in journal file names.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Downloads => "downloads",
            Self::App => "app",
            Self::Updater => "updater",
        }
    }

    /// The folder's own name, kept the same on the destination (the rule packs
    /// find a moved folder by its name, see `nfd_rules::matcher`).
    #[must_use]
    pub const fn dir_name(self) -> &'static str {
        match self {
            Self::Data => "ZaloData",
            Self::Downloads => "ZaloPC",
            Self::App => "Zalo",
            Self::Updater => "zalo-updater",
        }
    }

    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }
}

impl Serialize for FolderKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.id())
    }
}

/// The base folders Zalo's paths hang off.
#[derive(Debug, Clone, Default)]
pub struct Roots {
    /// `%APPDATA%` (macOS: `~/Library/Application Support`).
    pub appdata: Option<PathBuf>,
    /// `%LOCALAPPDATA%`.
    pub local: Option<PathBuf>,
    /// The user's profile folder.
    pub home: Option<PathBuf>,
    /// `%SystemRoot%`: never a destination.
    pub system_root: Option<PathBuf>,
}

impl Roots {
    /// This user's folders.
    #[must_use]
    pub fn live() -> Self {
        let p = nfd_platform::Native;
        Self {
            appdata: p.known_folder("APPDATA"),
            local: p.known_folder("LOCALAPPDATA"),
            home: p.known_folder("HOME"),
            system_root: p.known_folder("SYSTEMROOT"),
        }
    }

    /// The usual path of `kind`.
    #[must_use]
    pub fn path(&self, kind: FolderKind) -> Option<PathBuf> {
        match kind {
            FolderKind::Data => self.appdata.as_ref().map(|a| a.join("ZaloData")),
            FolderKind::Downloads => self.local.as_ref().map(|l| l.join("ZaloPC")),
            FolderKind::App => self.local.as_ref().map(|l| l.join("Programs").join("Zalo")),
            FolderKind::Updater => self.local.as_ref().map(|l| l.join("zalo-updater")),
        }
    }

    /// Where "Zalo Received Files" may be (Documents, or Documents under OneDrive).
    #[must_use]
    pub fn received_candidates(&self) -> Vec<PathBuf> {
        let Some(home) = &self.home else {
            return Vec::new();
        };
        vec![
            home.join("Documents").join("Zalo Received Files"),
            home.join("OneDrive")
                .join("Documents")
                .join("Zalo Received Files"),
        ]
    }
}

/// The kind of drive a folder is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Other,
}

/// A mounted volume, as the checks see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    /// `E:\` (or a mount folder).
    pub root: PathBuf,
    pub label: String,
    /// `NTFS`, `exFAT`, `FAT32`…
    pub fs: String,
    pub kind: DriveKind,
    /// Free bytes this user may use.
    pub available: u64,
    /// Holds Windows.
    pub system: bool,
}

/// A running process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    /// Executable name (`Zalo.exe`).
    pub name: String,
    pub image: Option<PathBuf>,
}

/// What the checks ask the machine (a fake in tests).
pub trait Env {
    /// The volume `path` is on.
    fn volume_of(&self, path: &Path) -> Option<Drive>;
    /// Every running process.
    fn processes(&self) -> Vec<Proc>;
}

/// The real machine: volumes read once, processes on each call.
#[derive(Debug, Clone)]
pub struct LiveEnv {
    drives: Vec<Drive>,
}

impl LiveEnv {
    #[must_use]
    pub fn new() -> Self {
        use nfd_platform::volumes::{self, VolumeKind};
        let drives = volumes::list()
            .into_iter()
            .filter(|v| v.ready)
            .map(|v| Drive {
                kind: match v.kind {
                    VolumeKind::Fixed => DriveKind::Fixed,
                    VolumeKind::Removable => DriveKind::Removable,
                    VolumeKind::Network => DriveKind::Network,
                    _ => DriveKind::Other,
                },
                root: v.root,
                label: v.label,
                fs: v.fs,
                available: v.available,
                system: v.system,
            })
            .collect();
        Self { drives }
    }

    /// The local drives a folder can move to (fixed and removable).
    #[must_use]
    pub fn drives(&self) -> &[Drive] {
        &self.drives
    }
}

impl Default for LiveEnv {
    fn default() -> Self {
        Self::new()
    }
}

/// The drive of `drives` holding `path` (the longest root that contains it).
#[must_use]
pub fn drive_of(drives: &[Drive], path: &Path) -> Option<Drive> {
    drives
        .iter()
        .filter(|d| is_within(path, &d.root))
        .max_by_key(|d| d.root.as_os_str().len())
        .cloned()
}

impl Env for LiveEnv {
    fn volume_of(&self, path: &Path) -> Option<Drive> {
        drive_of(&self.drives, path)
    }

    #[cfg(windows)]
    fn processes(&self) -> Vec<Proc> {
        nfd_tasks::processes()
            .into_iter()
            .map(|p| Proc {
                image: nfd_tasks::image_path_of(p.pid).map(PathBuf::from),
                name: p.name,
            })
            .collect()
    }

    #[cfg(not(windows))]
    fn processes(&self) -> Vec<Proc> {
        Vec::new()
    }
}

/// Where a folder's data is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Placement {
    /// Not on this computer.
    Missing,
    /// A real folder at the usual path.
    Local,
    /// The usual path is a link to a folder elsewhere.
    Linked,
    /// The usual path is a link whose target is gone (Zalo cannot open it).
    Broken,
}

/// One part of a folder (chats, videos, caches…), for the breakdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    /// `chats`, `search-index`, `cache`, `logs`, `video`, `picture`, `file`,
    /// `voice`, `resource`, `thumbnails`, `stickers`, `update`, `current-version`,
    /// `old-versions`, `app-files`, `updater`, `other`.
    pub id: &'static str,
    pub bytes: u64,
    pub files: u64,
}

/// One of Zalo's folders as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZaloFolder {
    pub kind: FolderKind,
    /// The usual path.
    pub path: PathBuf,
    pub placement: Placement,
    /// `junction` or `symlink` when linked.
    pub link_kind: Option<&'static str>,
    /// Where the link points.
    pub target: Option<PathBuf>,
    /// Root of the drive the data is on (`C:\`, `E:\`).
    pub drive: Option<PathBuf>,
    /// The data is on the Windows drive.
    pub on_system_drive: bool,
    /// Bytes on disk.
    pub bytes: u64,
    pub files: u64,
    /// The walk stopped early: the numbers are a lower bound.
    pub truncated: bool,
    /// A link inside (moving refuses it).
    pub has_links: bool,
    pub parts: Vec<Part>,
}

impl ZaloFolder {
    /// Where the data actually is.
    #[must_use]
    pub fn real_path(&self) -> Option<&Path> {
        match self.placement {
            Placement::Local => Some(&self.path),
            Placement::Linked => self.target.as_deref(),
            Placement::Missing | Placement::Broken => None,
        }
    }
}

/// "Zalo Received Files": the user's own files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Received {
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u64,
    pub on_system_drive: bool,
}

/// Everything the Zalo page shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZaloStatus {
    /// At least one folder exists.
    pub found: bool,
    pub folders: Vec<ZaloFolder>,
    pub received: Option<Received>,
    /// Zalo processes running now.
    pub running: Vec<String>,
    /// Moving is possible on this system (Windows).
    pub can_move: bool,
    /// Root of the Windows drive.
    pub system_drive: Option<PathBuf>,
}

/// Size of a tree, never following links.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Walk {
    bytes: u64,
    files: u64,
    truncated: bool,
    has_links: bool,
}

impl Walk {
    fn add(&mut self, o: Self) {
        self.bytes += o.bytes;
        self.files += o.files;
        self.truncated |= o.truncated;
        self.has_links |= o.has_links;
    }
}

fn walk(path: &Path, budget: &mut u64) -> Walk {
    let mut w = Walk::default();
    let Ok(info) = fsinfo::file_info(path) else {
        return w;
    };
    if info.link != LinkKind::None {
        w.has_links = true;
        return w;
    }
    if !info.is_dir {
        w.bytes = info.on_disk;
        w.files = 1;
        return w;
    }
    let mut stack = vec![path.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(items) = fsinfo::read_dir(&d, false) else {
            continue;
        };
        for item in items {
            if *budget == 0 {
                w.truncated = true;
                return w;
            }
            *budget -= 1;
            let Ok(i) = item.info else { continue };
            if i.link != LinkKind::None {
                w.has_links = true;
            } else if i.is_dir {
                stack.push(d.join(&item.name));
            } else {
                w.bytes += i.on_disk;
                w.files += 1;
            }
        }
    }
    w
}

/// Children of `dir` as `(name, is_dir, path)`, links left out.
fn children(dir: &Path) -> Vec<(String, bool, PathBuf)> {
    fsinfo::read_dir(dir, false)
        .map(|items| {
            items
                .into_iter()
                .filter_map(|it| {
                    let info = it.info.ok()?;
                    let name = it.name.to_string_lossy().into_owned();
                    Some((
                        name.clone(),
                        info.is_dir && info.link == LinkKind::None,
                        dir.join(&it.name),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Web engine caches Zalo (Electron) rebuilds by itself.
const CACHE_NAMES: &[&str] = &[
    "cache",
    "code cache",
    "gpucache",
    "dawncache",
    "dawngraphitecache",
    "dawnwebgpucache",
    "grshadercache",
    "shadercache",
    "service worker",
    "blob_storage",
    "crashpad",
];

/// The part a child of `ZaloData` belongs to.
#[must_use]
pub fn data_part(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if n == "database" || n == "databases" {
        "chats"
    } else if n.starts_with("ftsm_") {
        "search-index"
    } else if CACHE_NAMES.contains(&n.as_str()) {
        "cache"
    } else if n == "logs" || n.ends_with(".log") || n.ends_with(".dmp") {
        "logs"
    } else {
        "other"
    }
}

/// The part a child of `<uid>\ZaloDownloads` belongs to.
#[must_use]
pub fn download_part(name: &str) -> &'static str {
    match name.to_lowercase().as_str() {
        "video" => "video",
        "picture" => "picture",
        "file" | "filenoise" => "file",
        "voice" => "voice",
        "resource" => "resource",
        _ => "thumbnails",
    }
}

/// `26.11.12` of a `Zalo-26.11.12` folder.
#[must_use]
pub fn version_of(name: &str) -> Option<Vec<u32>> {
    let v = name
        .strip_prefix("Zalo-")
        .or_else(|| name.strip_prefix("zalo-"))?;
    let parts: Option<Vec<u32>> = v.split('.').map(|p| p.parse().ok()).collect();
    parts.filter(|p| !p.is_empty())
}

/// Sizes of the parts of `<uid>` folders (ZaloPC, or ZaloData\media).
fn account_parts(dir: &Path, budget: &mut u64, add: &mut dyn FnMut(&'static str, Walk)) {
    for (name, is_dir, path) in children(dir) {
        if !is_dir {
            add("other", walk(&path, budget));
            continue;
        }
        match name.to_lowercase().as_str() {
            "zalodownloads" => {
                for (sub, _, p) in children(&path) {
                    add(download_part(&sub), walk(&p, budget));
                }
            }
            "sticker" => add("stickers", walk(&path, budget)),
            _ => add("other", walk(&path, budget)),
        }
    }
}

/// Walk the real folder of `kind` and split it into parts.
fn breakdown(kind: FolderKind, real: &Path) -> (Walk, Vec<Part>) {
    let mut budget = MAX_ENTRIES;
    let mut total = Walk::default();
    let mut parts: Vec<Part> = Vec::new();
    let mut add = |id: &'static str, w: Walk| {
        total.add(w);
        if w.bytes == 0 && w.files == 0 {
            return;
        }
        match parts.iter_mut().find(|p| p.id == id) {
            Some(p) => {
                p.bytes += w.bytes;
                p.files += w.files;
            }
            None => parts.push(Part {
                id,
                bytes: w.bytes,
                files: w.files,
            }),
        }
    };
    let kids = children(real);
    match kind {
        FolderKind::Data => {
            for (name, is_dir, path) in kids {
                if is_dir && name.eq_ignore_ascii_case("partitions") {
                    // one web profile per partition: caches, and sign-in data
                    for (_, sub_dir, partition) in children(&path) {
                        if sub_dir {
                            for (child, _, p) in children(&partition) {
                                add(data_part(&child), walk(&p, &mut budget));
                            }
                        } else {
                            add("other", walk(&partition, &mut budget));
                        }
                    }
                } else if is_dir && name.eq_ignore_ascii_case("media") {
                    for (_, sub_dir, uid) in children(&path) {
                        if sub_dir {
                            account_parts(&uid, &mut budget, &mut add);
                        } else {
                            add("other", walk(&uid, &mut budget));
                        }
                    }
                } else {
                    add(data_part(&name), walk(&path, &mut budget));
                }
            }
        }
        FolderKind::Downloads => {
            for (name, is_dir, path) in kids {
                if name.eq_ignore_ascii_case("update") {
                    add("update", walk(&path, &mut budget));
                } else if is_dir {
                    account_parts(&path, &mut budget, &mut add);
                } else {
                    add("other", walk(&path, &mut budget));
                }
            }
        }
        FolderKind::App => {
            let newest = kids
                .iter()
                .filter(|(_, d, _)| *d)
                .filter_map(|(n, _, _)| version_of(n))
                .max();
            for (name, is_dir, path) in kids {
                let id = match version_of(&name) {
                    Some(v) if is_dir && Some(&v) == newest.as_ref() => "current-version",
                    Some(_) if is_dir => "old-versions",
                    _ => "app-files",
                };
                add(id, walk(&path, &mut budget));
            }
        }
        FolderKind::Updater => {
            for (_, _, path) in kids {
                add("updater", walk(&path, &mut budget));
            }
        }
    }
    parts.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.id.cmp(b.id)));
    (total, parts)
}

/// Look at one folder.
#[must_use]
pub fn inspect(kind: FolderKind, path: &Path, env: &dyn Env) -> ZaloFolder {
    let mut f = ZaloFolder {
        kind,
        path: path.to_path_buf(),
        placement: Placement::Missing,
        link_kind: None,
        target: None,
        drive: None,
        on_system_drive: false,
        bytes: 0,
        files: 0,
        truncated: false,
        has_links: false,
        parts: Vec::new(),
    };
    let Ok(info) = fsinfo::file_info(path) else {
        return f;
    };
    let real = match info.link {
        LinkKind::None if info.is_dir => {
            f.placement = Placement::Local;
            path.to_path_buf()
        }
        LinkKind::None => return f,
        LinkKind::Junction | LinkKind::Symlink | LinkKind::MountPoint => {
            f.link_kind = Some(if info.link == LinkKind::Symlink {
                "symlink"
            } else {
                "junction"
            });
            let target = junction::target(path).ok();
            let target = target.map(|t| {
                if t.is_absolute() {
                    t
                } else {
                    path.parent().map_or(t.clone(), |p| p.join(&t))
                }
            });
            f.target.clone_from(&target);
            match target {
                Some(t) if std::fs::metadata(&t).is_ok_and(|m| m.is_dir()) => {
                    f.placement = Placement::Linked;
                    t
                }
                _ => {
                    f.placement = Placement::Broken;
                    return f;
                }
            }
        }
    };
    if let Some(d) = env.volume_of(&real) {
        f.on_system_drive = d.system;
        f.drive = Some(d.root);
    }
    let (w, parts) = breakdown(kind, &real);
    f.bytes = w.bytes;
    f.files = w.files;
    f.truncated = w.truncated;
    f.has_links = w.has_links;
    f.parts = parts;
    f
}

/// Names of the Zalo processes in `procs`: `Zalo*.exe` (the app, `ZaloCall`…),
/// and any program running from inside one of `dirs`.
#[must_use]
pub fn zalo_processes(procs: &[Proc], dirs: &[PathBuf]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in procs {
        let lc = p.name.to_lowercase();
        let named = lc.starts_with("zalo") && lc.ends_with(".exe");
        let inside = p
            .image
            .as_ref()
            .is_some_and(|img| dirs.iter().any(|d| is_within(img, d)));
        if (named || inside) && !out.iter().any(|n| n.eq_ignore_ascii_case(&p.name)) {
            out.push(p.name.clone());
        }
    }
    out.sort_by_key(|n| n.to_lowercase());
    out
}

/// Every folder whose processes count as Zalo's (usual paths and link targets).
fn zalo_dirs(folders: &[ZaloFolder]) -> Vec<PathBuf> {
    folders
        .iter()
        .flat_map(|f| [Some(f.path.clone()), f.target.clone()])
        .flatten()
        .collect()
}

/// The Zalo page's data.
#[must_use]
pub fn status(roots: &Roots, env: &dyn Env) -> ZaloStatus {
    let folders: Vec<ZaloFolder> = FolderKind::ALL
        .into_iter()
        .filter_map(|k| roots.path(k).map(|p| inspect(k, &p, env)))
        .collect();
    let received = roots
        .received_candidates()
        .into_iter()
        .find(|p| p.is_dir())
        .map(|p| {
            let mut budget = MAX_ENTRIES;
            let w = walk(&p, &mut budget);
            let on_system_drive = std::fs::canonicalize(&p)
                .ok()
                .and_then(|real| env.volume_of(&junction::plain(&real)))
                .is_some_and(|d| d.system);
            Received {
                path: p,
                bytes: w.bytes,
                files: w.files,
                on_system_drive,
            }
        });
    let running = zalo_processes(&env.processes(), &zalo_dirs(&folders));
    let system_drive = roots
        .system_root
        .as_ref()
        .and_then(|s| env.volume_of(s))
        .map(|d| d.root);
    ZaloStatus {
        found: folders.iter().any(|f| f.placement != Placement::Missing),
        folders,
        received,
        running,
        can_move: cfg!(windows),
        system_drive,
    }
}

/// Something that stops a move, or that the user has to accept first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub code: &'static str,
    pub folder: Option<FolderKind>,
    pub path: Option<PathBuf>,
    /// Bytes needed / free (`not-enough-space`).
    pub need: Option<u64>,
    pub have: Option<u64>,
    /// Programs to close (`zalo-running`).
    pub names: Vec<String>,
}

impl Issue {
    fn new(code: &'static str) -> Self {
        Self {
            code,
            folder: None,
            path: None,
            need: None,
            have: None,
            names: Vec::new(),
        }
    }

    fn folder(code: &'static str, kind: FolderKind, path: Option<&Path>) -> Self {
        Self {
            folder: Some(kind),
            path: path.map(Path::to_path_buf),
            ..Self::new(code)
        }
    }
}

/// One folder of a move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub kind: FolderKind,
    /// The usual path (moving out: the folder; moving back: the link).
    pub path: PathBuf,
    /// The folder on the other drive.
    pub target: PathBuf,
    pub bytes: u64,
}

/// A move, checked: what goes where, and what stops it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovePlan {
    pub direction: Direction,
    pub items: Vec<PlanItem>,
    pub bytes: u64,
    /// Moving out: the destination drive.
    pub drive: Option<Drive>,
    /// Any of these: no move.
    pub blockers: Vec<Issue>,
    /// The user accepts these explicitly (a removable drive).
    pub warnings: Vec<Issue>,
}

impl MovePlan {
    /// Nothing stops it (warnings aside).
    #[must_use]
    pub fn ready(&self) -> bool {
        self.blockers.is_empty() && !self.items.is_empty()
    }
}

/// Free space a move of `bytes` needs on the receiving drive.
#[must_use]
pub const fn space_needed(bytes: u64) -> u64 {
    bytes + bytes / 20 + MARGIN_FIXED
}

fn running_issue(status: &ZaloStatus) -> Option<Issue> {
    (!status.running.is_empty()).then(|| Issue {
        names: status.running.clone(),
        ..Issue::new("zalo-running")
    })
}

/// Check moving `kinds` into `dest_root` (each folder goes to
/// `<dest_root>\<its name>`).
#[must_use]
pub fn plan_out(
    status: &ZaloStatus,
    kinds: &[FolderKind],
    dest_root: &Path,
    roots: &Roots,
    env: &dyn Env,
) -> MovePlan {
    let mut plan = MovePlan {
        direction: Direction::Out,
        items: Vec::new(),
        bytes: 0,
        drive: None,
        blockers: Vec::new(),
        warnings: Vec::new(),
    };
    if !status.can_move {
        plan.blockers.push(Issue::new("unsupported"));
        return plan;
    }
    if kinds.is_empty() {
        plan.blockers.push(Issue::new("nothing-picked"));
        return plan;
    }
    if !dest_root.is_absolute() || !relocate_target_ok(dest_root) {
        plan.blockers.push(Issue {
            path: Some(dest_root.into()),
            ..Issue::new("dest-not-absolute")
        });
        return plan;
    }
    let drive = env.volume_of(dest_root);
    match &drive {
        None => plan.blockers.push(Issue {
            path: Some(dest_root.into()),
            ..Issue::new("dest-unknown-drive")
        }),
        Some(d) => match d.kind {
            DriveKind::Fixed => {}
            DriveKind::Removable => plan.warnings.push(Issue {
                path: Some(d.root.clone()),
                ..Issue::new("dest-removable")
            }),
            DriveKind::Network => plan.blockers.push(Issue::new("dest-network")),
            DriveKind::Other => plan.blockers.push(Issue::new("dest-unsupported-drive")),
        },
    }
    if drive
        .as_ref()
        .is_some_and(|d| d.fs.eq_ignore_ascii_case("FAT32") || d.fs.eq_ignore_ascii_case("FAT"))
    {
        plan.blockers.push(Issue::new("dest-fat32"));
    }
    if roots
        .system_root
        .as_ref()
        .is_some_and(|s| is_within(dest_root, s))
    {
        plan.blockers.push(Issue::new("dest-system-folder"));
    }
    let all_dirs = zalo_dirs(&status.folders);
    if all_dirs.iter().any(|d| is_within(dest_root, d)) {
        plan.blockers.push(Issue::new("dest-inside-zalo"));
    }
    for &kind in kinds {
        let Some(f) = status.folders.iter().find(|f| f.kind == kind) else {
            plan.blockers.push(Issue::folder("not-found", kind, None));
            continue;
        };
        match f.placement {
            Placement::Missing => {
                plan.blockers
                    .push(Issue::folder("not-found", kind, Some(&f.path)));
                continue;
            }
            Placement::Linked | Placement::Broken => {
                plan.blockers
                    .push(Issue::folder("already-linked", kind, f.target.as_deref()));
                continue;
            }
            Placement::Local => {}
        }
        if f.has_links {
            plan.blockers
                .push(Issue::folder("contains-links", kind, Some(&f.path)));
        }
        if let (Some(src), Some(d)) = (&f.drive, &drive) {
            // the same root both ways: the same drive
            if is_within(src, &d.root) && is_within(&d.root, src) {
                plan.blockers
                    .push(Issue::folder("dest-same-drive", kind, None));
            }
        }
        let target = dest_root.join(kind.dir_name());
        if !empty_or_missing(&target) {
            plan.blockers
                .push(Issue::folder("dest-not-empty", kind, Some(&target)));
        }
        plan.bytes += f.bytes;
        plan.items.push(PlanItem {
            kind,
            path: f.path.clone(),
            target,
            bytes: f.bytes,
        });
    }
    if let Some(d) = &drive {
        let need = space_needed(plan.bytes);
        if d.available < need {
            plan.blockers.push(Issue {
                need: Some(need),
                have: Some(d.available),
                ..Issue::new("not-enough-space")
            });
        }
    }
    plan.blockers.extend(running_issue(status));
    plan.drive = drive;
    plan
}

/// A destination path a junction can hold (a drive-letter path).
fn relocate_target_ok(p: &Path) -> bool {
    let s = junction::plain(p);
    let b = s.as_os_str().as_encoded_bytes();
    cfg!(not(windows)) || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

fn empty_or_missing(p: &Path) -> bool {
    match fsinfo::file_info(p) {
        Err(_) => std::fs::symlink_metadata(p).is_err(),
        Ok(i) if i.link == LinkKind::None && i.is_dir => {
            std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_none())
        }
        Ok(_) => false,
    }
}

/// Check moving `kinds` back to their usual paths.
#[must_use]
pub fn plan_back(status: &ZaloStatus, kinds: &[FolderKind], env: &dyn Env) -> MovePlan {
    let mut plan = MovePlan {
        direction: Direction::Back,
        items: Vec::new(),
        bytes: 0,
        drive: None,
        blockers: Vec::new(),
        warnings: Vec::new(),
    };
    if !status.can_move {
        plan.blockers.push(Issue::new("unsupported"));
        return plan;
    }
    if kinds.is_empty() {
        plan.blockers.push(Issue::new("nothing-picked"));
        return plan;
    }
    // bytes coming back per receiving drive
    let mut per_drive: Vec<(Drive, u64)> = Vec::new();
    for &kind in kinds {
        let Some(f) = status.folders.iter().find(|f| f.kind == kind) else {
            plan.blockers.push(Issue::folder("not-found", kind, None));
            continue;
        };
        let target = match (f.placement, &f.target) {
            (Placement::Linked, Some(t)) => t.clone(),
            (Placement::Broken, _) => {
                plan.blockers
                    .push(Issue::folder("broken-link", kind, f.target.as_deref()));
                continue;
            }
            (Placement::Missing, _) => {
                plan.blockers
                    .push(Issue::folder("not-found", kind, Some(&f.path)));
                continue;
            }
            _ => {
                plan.blockers
                    .push(Issue::folder("not-linked", kind, Some(&f.path)));
                continue;
            }
        };
        if target.parent().is_none_or(|p| p.as_os_str().is_empty()) {
            plan.blockers
                .push(Issue::folder("link-target-root", kind, Some(&target)));
            continue;
        }
        if f.has_links {
            plan.blockers
                .push(Issue::folder("contains-links", kind, Some(&target)));
        }
        let home = f.path.parent().and_then(|p| env.volume_of(p));
        match home {
            Some(d) => match per_drive.iter_mut().find(|(x, _)| x.root == d.root) {
                Some((_, b)) => *b += f.bytes,
                None => per_drive.push((d, f.bytes)),
            },
            None => plan
                .blockers
                .push(Issue::folder("dest-unknown-drive", kind, None)),
        }
        plan.bytes += f.bytes;
        plan.items.push(PlanItem {
            kind,
            path: f.path.clone(),
            target,
            bytes: f.bytes,
        });
    }
    for (d, bytes) in &per_drive {
        let need = space_needed(*bytes);
        if d.available < need {
            plan.blockers.push(Issue {
                path: Some(d.root.clone()),
                need: Some(need),
                have: Some(d.available),
                ..Issue::new("not-enough-space")
            });
        }
    }
    plan.drive = per_drive.into_iter().next().map(|(d, _)| d);
    plan.blockers.extend(running_issue(status));
    plan
}

/// How moving one folder ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderOutcome {
    pub kind: FolderKind,
    pub ok: bool,
    /// Error code ([`relocate::Error::code`]) when it failed.
    pub code: Option<&'static str>,
    pub message: Option<String>,
    pub bytes: u64,
    /// The old copy that could not be deleted (the move itself succeeded).
    pub leftover: Option<PathBuf>,
}

/// The journal file of `kind`'s move in `dir`.
#[must_use]
pub fn journal_path(dir: &Path, kind: FolderKind) -> PathBuf {
    dir.join(format!("zalo-{}.json", kind.id()))
}

/// Carry out a checked plan, one folder after the other; stops at the first
/// failure or a cancel (folders already done stay done: each one is complete on
/// its own). `progress` gets the folder and its progress.
pub fn run(
    plan: &MovePlan,
    journal_dir: &Path,
    now: i64,
    cancel: &AtomicBool,
    progress: &(dyn Fn(FolderKind, Progress) + Sync),
) -> Vec<FolderOutcome> {
    let mut out = Vec::new();
    for item in &plan.items {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let kind = item.kind;
        let report = |p: Progress| progress(kind, p);
        let ctl = Control::new(Some(cancel), Some(&report));
        let journal = journal_path(journal_dir, kind);
        let result = match plan.direction {
            Direction::Out => relocate::move_out(&item.path, &item.target, &journal, now, &ctl),
            Direction::Back => relocate::move_back(&item.path, &journal, now, &ctl),
        };
        let failed = result.is_err();
        out.push(match result {
            Ok(done) => FolderOutcome {
                kind,
                ok: true,
                code: None,
                message: None,
                bytes: done.bytes,
                leftover: done.leftover,
            },
            Err(e) => FolderOutcome {
                kind,
                ok: false,
                code: Some(e.code()),
                message: Some(e.to_string()),
                bytes: 0,
                leftover: None,
            },
        });
        if failed {
            break;
        }
    }
    out
}

/// Finish or undo Zalo moves cut short earlier (one journal per folder).
#[must_use]
pub fn recover_all(journal_dir: &Path) -> Vec<(FolderKind, Recovery)> {
    FolderKind::ALL
        .into_iter()
        .filter_map(|k| relocate::recover(&journal_path(journal_dir, k)).map(|r| (k, r)))
        .collect()
}

#[cfg(test)]
mod tests;
