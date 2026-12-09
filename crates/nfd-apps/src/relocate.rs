//! Moving a folder to another drive and leaving a directory junction at its old
//! path, and moving it back (`docs/ZALO.md`). The program that uses the folder
//! keeps opening the old path and lands on the new drive.
//!
//! A move never deletes the only copy of anything:
//!
//! 1. copy the tree to the target (links inside refuse the move);
//! 2. compare every file of both trees (size and BLAKE3 hash);
//! 3. rename the original to `<name>.nfd-moving` in the same folder (atomic);
//! 4. create the junction `<name>` pointing at the target, and check it resolves
//!    to the target;
//! 5. delete the renamed original, which is now a verified duplicate.
//!
//! Any failure or a cancel before step 5 puts everything back as it was: junction
//! removed, original renamed back, the copy deleted, and the copy is deleted only
//! once the original is back in place. Moving back mirrors it: copy the target to
//! `<name>.nfd-moving-back`, verify, remove the junction, rename the copy into
//! place, delete the target.
//!
//! A journal file records the step a move is at, so a move cut short (power loss,
//! crash) is finished or undone by [`recover`] the next time.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use nfd_platform::fsinfo::{self, LinkKind};
use nfd_platform::junction;
use serde::{Deserialize, Serialize};

/// Suffix of the original while the junction takes its place.
pub const MOVING_SUFFIX: &str = ".nfd-moving";
/// Suffix of the copy that comes back before it takes the junction's place.
pub const BACK_SUFFIX: &str = ".nfd-moving-back";
/// Journal format.
const JOURNAL_VERSION: u32 = 1;
/// Bytes hashed per read.
const CHUNK: usize = 1 << 20;

/// Which way a move goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Direction {
    /// From the usual path to another drive, leaving a junction.
    Out,
    /// From the other drive back to the usual path.
    Back,
}

/// What a move is doing, for progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Copy,
    Verify,
    Switch,
    Cleanup,
    Rollback,
}

/// Progress of one folder: bytes of the current phase out of its total.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub phase: Phase,
    pub done: u64,
    pub total: u64,
}

/// The step a move had reached, as the journal records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    /// Copying and verifying: the original is untouched.
    Copying,
    /// Swapping the original and the junction (or the junction and the copy).
    Switching,
    /// The new layout is in place; deleting the old copy.
    Cleanup,
}

/// The journal file of a move in progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Journal {
    pub version: u32,
    pub direction: Direction,
    /// The usual path (a real folder before moving out, a junction after).
    pub link: PathBuf,
    /// The folder on the other drive.
    pub target: PathBuf,
    pub step: Step,
    /// Moving out into a folder that already existed (empty): it stays when the
    /// move is undone.
    #[serde(default)]
    pub target_existed: bool,
    pub started_at: i64,
}

/// Why a move did not start. Nothing was changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A path is not absolute.
    NotAbsolute,
    /// The folder to move is missing or is not a folder.
    NotAFolder(PathBuf),
    /// The folder to move out is already a link.
    IsLink(PathBuf),
    /// Moving back: the usual path is not a link.
    NotALink(PathBuf),
    /// Moving back: the link points at nothing.
    BrokenLink(PathBuf),
    /// Moving back: the link points at a drive's root.
    TargetIsRoot(PathBuf),
    /// The target exists and is not an empty folder.
    TargetNotEmpty(PathBuf),
    /// The target is inside the folder, or the other way round.
    Overlap,
    /// A link (junction, symbolic link) inside the folder.
    ContainsLink(PathBuf),
    /// A `.nfd-moving` folder from an earlier move is in the way.
    StagingExists(PathBuf),
    /// Another move of this folder has not been finished or undone.
    JournalPending(PathBuf),
}

impl Refusal {
    /// Stable code for the UI.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotAbsolute => "not-absolute",
            Self::NotAFolder(_) => "not-found",
            Self::IsLink(_) => "already-linked",
            Self::NotALink(_) => "not-linked",
            Self::BrokenLink(_) => "broken-link",
            Self::TargetIsRoot(_) => "link-target-root",
            Self::TargetNotEmpty(_) => "dest-not-empty",
            Self::Overlap => "dest-inside-source",
            Self::ContainsLink(_) => "contains-links",
            Self::StagingExists(_) => "staging-exists",
            Self::JournalPending(_) => "journal-pending",
        }
    }

    /// The path the refusal is about, if any.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::NotAbsolute | Self::Overlap => None,
            Self::NotAFolder(p)
            | Self::IsLink(p)
            | Self::NotALink(p)
            | Self::BrokenLink(p)
            | Self::TargetIsRoot(p)
            | Self::TargetNotEmpty(p)
            | Self::ContainsLink(p)
            | Self::StagingExists(p)
            | Self::JournalPending(p) => Some(p),
        }
    }
}

/// Why a move failed.
#[derive(Debug)]
pub enum Error {
    /// Checked before anything changed.
    Refused(Refusal),
    /// The user cancelled; everything was put back.
    Cancelled,
    /// A copied file differs from the original; everything was put back.
    Mismatch(PathBuf),
    /// An I/O step failed. `restored`: everything was put back; when `false` the
    /// journal stays and [`recover`] (or the user) has to finish the job.
    Io {
        step: &'static str,
        error: io::Error,
        restored: bool,
    },
}

impl Error {
    /// Stable code for the UI.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused(r) => r.code(),
            Self::Cancelled => "cancelled",
            Self::Mismatch(_) => "verify-failed",
            Self::Io { restored: true, .. } => "io-restored",
            Self::Io {
                restored: false, ..
            } => "io-needs-attention",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(r) => match r.path() {
                Some(p) => write!(f, "{}: {}", r.code(), p.display()),
                None => f.write_str(r.code()),
            },
            Self::Cancelled => f.write_str("cancelled, nothing changed"),
            Self::Mismatch(p) => write!(f, "the copy of {} differs, nothing changed", p.display()),
            Self::Io {
                step,
                error,
                restored,
            } => write!(
                f,
                "{step}: {error}{}",
                if *restored {
                    ", nothing changed"
                } else {
                    ", the move needs attention"
                }
            ),
        }
    }
}

impl std::error::Error for Error {}

/// A finished move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Done {
    pub bytes: u64,
    pub files: u64,
    /// The old copy could not be deleted completely (the move itself is done and
    /// verified; this folder can be deleted by hand).
    pub leftover: Option<PathBuf>,
}

/// Places a test makes a move fail at (never set outside tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailAt {
    /// After the copy, change a copied file (verification must catch it).
    CorruptCopy,
    /// After renaming the original away.
    AfterRename,
    /// After creating the junction.
    AfterJunction,
    /// Moving back: after removing the junction.
    AfterUnlink,
}

/// Cancel flag and progress callback of a move.
#[derive(Default)]
pub struct Control<'a> {
    pub cancel: Option<&'a AtomicBool>,
    pub progress: Option<&'a (dyn Fn(Progress) + Sync)>,
    #[cfg(test)]
    pub(crate) fail_at: Option<FailAt>,
}

impl std::fmt::Debug for Control<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Control")
            .field("cancel", &self.cancel.map(|c| c.load(Ordering::Relaxed)))
            .field("progress", &self.progress.is_some())
            .finish()
    }
}

impl<'a> Control<'a> {
    #[must_use]
    pub fn new(
        cancel: Option<&'a AtomicBool>,
        progress: Option<&'a (dyn Fn(Progress) + Sync)>,
    ) -> Self {
        Self {
            cancel,
            progress,
            #[cfg(test)]
            fail_at: None,
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.is_some_and(|c| c.load(Ordering::Relaxed))
    }

    fn report(&self, phase: Phase, done: u64, total: u64) {
        if let Some(p) = self.progress {
            p(Progress { phase, done, total });
        }
    }

    #[cfg(test)]
    fn fails_at(&self, at: FailAt) -> bool {
        self.fail_at == Some(at)
    }

    #[cfg(not(test))]
    #[allow(clippy::unused_self)]
    const fn fails_at(&self, _at: FailAt) -> bool {
        false
    }
}

fn injected(step: &'static str) -> Error {
    Error::Io {
        step,
        error: io::Error::other("injected failure"),
        restored: false,
    }
}

/// `<path><suffix>` in the same folder.
#[must_use]
pub fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// The lower-case text of `p`, without a trailing separator and with `/` as `\`,
/// for comparing paths the way Windows does.
fn key(p: &Path) -> String {
    let s = junction::plain(p).to_string_lossy().replace('/', "\\");
    s.trim_end_matches('\\').to_lowercase()
}

/// `inner` is `outer` or inside it.
#[must_use]
pub fn is_within(inner: &Path, outer: &Path) -> bool {
    let (i, o) = (key(inner), key(outer));
    i == o || i.starts_with(&format!("{o}\\"))
}

/// What the entry at `p` is, without following links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Missing,
    Folder,
    File,
    Link,
}

fn kind_of(p: &Path) -> Kind {
    match fsinfo::file_info(p) {
        Err(_) => {
            if fs::symlink_metadata(p).is_ok() {
                Kind::File
            } else {
                Kind::Missing
            }
        }
        Ok(i) if i.link != LinkKind::None => Kind::Link,
        Ok(i) if i.is_dir => Kind::Folder,
        Ok(_) => Kind::File,
    }
}

fn is_link_entry(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Size and file count of the tree `dir`; refuses links inside.
fn measure(dir: &Path) -> Result<(u64, u64), Error> {
    let mut bytes = 0;
    let mut files = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let list = fs::read_dir(&d).map_err(|e| io_err("read", e, true))?;
        for entry in list {
            let entry = entry.map_err(|e| io_err("read", e, true))?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| io_err("read", e, true))?;
            if is_link_entry(&meta) {
                return Err(Error::Refused(Refusal::ContainsLink(path)));
            }
            if meta.is_dir() {
                stack.push(path);
            } else {
                bytes += meta.len();
                files += 1;
            }
        }
    }
    Ok((bytes, files))
}

fn io_err(step: &'static str, error: io::Error, restored: bool) -> Error {
    Error::Io {
        step,
        error,
        restored,
    }
}

/// Copy the tree `src` into the existing folder `dst`: files with `CopyFileEx`
/// (attributes, last-write time, alternate streams), then the folders' times.
fn copy_tree(
    src: &Path,
    dst: &Path,
    ctl: &Control<'_>,
    done: &mut u64,
    total: u64,
) -> Result<(), Error> {
    for entry in fs::read_dir(src).map_err(|e| io_err("copy", e, false))? {
        if ctl.cancelled() {
            return Err(Error::Cancelled);
        }
        let entry = entry.map_err(|e| io_err("copy", e, false))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let meta = fs::symlink_metadata(&from).map_err(|e| io_err("copy", e, false))?;
        if is_link_entry(&meta) {
            return Err(Error::Refused(Refusal::ContainsLink(from)));
        }
        if meta.is_dir() {
            fs::create_dir(&to).map_err(|e| io_err("copy", e, false))?;
            copy_tree(&from, &to, ctl, done, total)?;
            copy_folder_times(&meta, &to);
        } else {
            fs::copy(&from, &to).map_err(|e| io_err("copy", e, false))?;
            *done += meta.len();
            ctl.report(Phase::Copy, *done, total);
        }
    }
    Ok(())
}

/// Best effort: a folder's last-write time (its children changed it while copying).
fn copy_folder_times(meta: &fs::Metadata, to: &Path) {
    let Ok(modified) = meta.modified() else {
        return;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_WRITE_ATTRIBUTES, FILE_FLAG_BACKUP_SEMANTICS (a folder handle)
        let f = fs::OpenOptions::new()
            .access_mode(0x0100)
            .custom_flags(0x0200_0000)
            .open(to);
        if let Ok(f) = f {
            let _ = f.set_modified(modified);
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(f) = File::open(to) {
            let _ = f.set_modified(modified);
        }
    }
}

fn hash_file(p: &Path, ctl: &Control<'_>, done: &mut u64, total: u64) -> Result<[u8; 32], Error> {
    let mut f = File::open(p).map_err(|e| io_err("verify", e, false))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        if ctl.cancelled() {
            return Err(Error::Cancelled);
        }
        let n = f.read(&mut buf).map_err(|e| io_err("verify", e, false))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        *done += n as u64 / 2;
        ctl.report(Phase::Verify, *done, total);
    }
    Ok(*hasher.finalize().as_bytes())
}

/// Every file and folder of `src` is in `dst` with the same size and contents,
/// and `dst` has nothing more.
fn verify_tree(
    src: &Path,
    dst: &Path,
    ctl: &Control<'_>,
    done: &mut u64,
    total: u64,
) -> Result<(), Error> {
    let mut src_names = Vec::new();
    for entry in fs::read_dir(src).map_err(|e| io_err("verify", e, false))? {
        let entry = entry.map_err(|e| io_err("verify", e, false))?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        src_names.push(entry.file_name());
        let a = fs::symlink_metadata(&from).map_err(|e| io_err("verify", e, false))?;
        let Ok(b) = fs::symlink_metadata(&to) else {
            return Err(Error::Mismatch(from));
        };
        if is_link_entry(&b) || a.is_dir() != b.is_dir() {
            return Err(Error::Mismatch(from));
        }
        if a.is_dir() {
            verify_tree(&from, &to, ctl, done, total)?;
        } else {
            if a.len() != b.len() {
                return Err(Error::Mismatch(from));
            }
            let ha = hash_file(&from, ctl, done, total)?;
            let hb = hash_file(&to, ctl, done, total)?;
            if ha != hb {
                return Err(Error::Mismatch(from));
            }
        }
    }
    let extra = fs::read_dir(dst)
        .map_err(|e| io_err("verify", e, false))?
        .filter_map(Result::ok)
        .any(|e| !src_names.contains(&e.file_name()));
    if extra {
        return Err(Error::Mismatch(dst.to_path_buf()));
    }
    Ok(())
}

/// Delete the tree `path` without following links (a link inside is removed as a
/// link). Read-only files are made writable first.
///
/// # Errors
/// The first entry that could not be removed.
pub fn remove_tree(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if is_link_entry(&meta) {
        return fs::remove_dir(path).or_else(|_| fs::remove_file(path));
    }
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            remove_tree(&entry?.path())?;
        }
        retry_writable(path, &meta, || fs::remove_dir(path))
    } else {
        retry_writable(path, &meta, || fs::remove_file(path))
    }
}

fn retry_writable(
    path: &Path,
    meta: &fs::Metadata,
    op: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    match op() {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && meta.permissions().readonly() => {
            let mut perm = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            fs::set_permissions(path, perm)?;
            op()
        }
        r => r,
    }
}

fn write_journal(path: &Path, j: &Journal) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(j).map_err(io::Error::other)?;
    // write, flush to disk, then rename over the old one: a power loss leaves the
    // old journal or the new one, never half of one
    let tmp = sibling(path, ".tmp");
    {
        use std::io::Write;
        let mut f = File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

fn set_step(path: &Path, j: &mut Journal, step: Step) -> Result<(), Error> {
    j.step = step;
    write_journal(path, j).map_err(|e| io_err("journal", e, false))
}

/// Read the journal at `path` (`None`: no move pending there).
///
/// # Errors
/// The file exists but cannot be read or parsed.
pub fn read_journal(path: &Path) -> io::Result<Option<Journal>> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// The junction at `link` resolves to `target`.
fn junction_points_at(link: &Path, target: &Path) -> bool {
    kind_of(link) == Kind::Link
        && junction::target(link).is_ok_and(|t| key(&t) == key(target))
        && match (fs::canonicalize(link), fs::canonicalize(target)) {
            (Ok(a), Ok(b)) => key(&a) == key(&b),
            _ => false,
        }
}

/// Remove the copy at `target` (moving out), keeping an empty folder that was
/// there before the move.
fn drop_copy(target: &Path, existed: bool) -> io::Result<()> {
    remove_tree(target)?;
    if existed {
        fs::create_dir_all(target)?;
    }
    Ok(())
}

/// Move the folder `link` to `target` (absent or an empty folder) and leave a
/// junction at `link`. `journal` is the file that records the move while it runs.
///
/// # Errors
/// See [`Error`]; on every error but `Io { restored: false }` nothing changed.
pub fn move_out(
    link: &Path,
    target: &Path,
    journal: &Path,
    now: i64,
    ctl: &Control<'_>,
) -> Result<Done, Error> {
    // checks (nothing changes until they pass)
    if !link.is_absolute() || !target.is_absolute() {
        return Err(Error::Refused(Refusal::NotAbsolute));
    }
    if journal.exists() {
        return Err(Error::Refused(Refusal::JournalPending(journal.into())));
    }
    match kind_of(link) {
        Kind::Folder => {}
        Kind::Link => return Err(Error::Refused(Refusal::IsLink(link.into()))),
        _ => return Err(Error::Refused(Refusal::NotAFolder(link.into()))),
    }
    if is_within(target, link) || is_within(link, target) {
        return Err(Error::Refused(Refusal::Overlap));
    }
    let staging = sibling(link, MOVING_SUFFIX);
    if kind_of(&staging) != Kind::Missing {
        return Err(Error::Refused(Refusal::StagingExists(staging)));
    }
    let target_existed = match kind_of(target) {
        Kind::Missing => false,
        Kind::Folder
            if fs::read_dir(target)
                .map(|mut d| d.next().is_none())
                .unwrap_or(false) =>
        {
            true
        }
        _ => return Err(Error::Refused(Refusal::TargetNotEmpty(target.into()))),
    };
    let (bytes, files) = measure(link)?;

    let mut j = Journal {
        version: JOURNAL_VERSION,
        direction: Direction::Out,
        link: link.into(),
        target: target.into(),
        step: Step::Copying,
        target_existed,
        started_at: now,
    };
    write_journal(journal, &j).map_err(|e| io_err("journal", e, true))?;

    // 1-2: copy and verify; the original is untouched
    let copied = (|| {
        fs::create_dir_all(target).map_err(|e| io_err("copy", e, false))?;
        let mut done = 0;
        copy_tree(link, target, ctl, &mut done, bytes)?;
        if ctl.fails_at(FailAt::CorruptCopy) {
            corrupt_one(target);
        }
        let mut checked = 0;
        verify_tree(link, target, ctl, &mut checked, bytes)
    })();
    if let Err(e) = copied {
        ctl.report(Phase::Rollback, 0, 0);
        let restored = drop_copy(target, target_existed).is_ok();
        if restored {
            let _ = fs::remove_file(journal);
        }
        return Err(restored_as(e, restored));
    }

    // 3-4: swap the original and the junction
    set_step(journal, &mut j, Step::Switching)?;
    ctl.report(Phase::Switch, 0, 1);
    if ctl.cancelled() {
        return Err(undo_out(
            link,
            target,
            &staging,
            journal,
            target_existed,
            Error::Cancelled,
        ));
    }
    if let Err(e) = fs::rename(link, &staging) {
        return Err(undo_out(
            link,
            target,
            &staging,
            journal,
            target_existed,
            io_err("rename", e, false),
        ));
    }
    if ctl.fails_at(FailAt::AfterRename) {
        return Err(undo_out(
            link,
            target,
            &staging,
            journal,
            target_existed,
            injected("junction"),
        ));
    }
    if let Err(e) = junction::create(link, target) {
        return Err(undo_out(
            link,
            target,
            &staging,
            journal,
            target_existed,
            io_err("junction", e, false),
        ));
    }
    if ctl.fails_at(FailAt::AfterJunction) || !junction_points_at(link, target) {
        let e = if ctl.fails_at(FailAt::AfterJunction) {
            injected("check")
        } else {
            io_err(
                "check",
                io::Error::other("the junction does not reach the copy"),
                false,
            )
        };
        return Err(undo_out(link, target, &staging, journal, target_existed, e));
    }
    ctl.report(Phase::Switch, 1, 1);

    // 5: the original is a verified duplicate now
    set_step(journal, &mut j, Step::Cleanup)?;
    ctl.report(Phase::Cleanup, 0, 1);
    let leftover = remove_tree(&staging).err().map(|_| staging.clone());
    let _ = fs::remove_file(journal);
    ctl.report(Phase::Cleanup, 1, 1);
    Ok(Done {
        bytes,
        files,
        leftover,
    })
}

fn restored_as(e: Error, restored: bool) -> Error {
    match e {
        Error::Io { step, error, .. } => Error::Io {
            step,
            error,
            restored,
        },
        other if restored => other,
        other => Error::Io {
            step: "rollback",
            error: io::Error::other(other.to_string()),
            restored: false,
        },
    }
}

/// Put a move out back as it was: junction removed, original renamed back, and
/// only then the copy deleted.
fn undo_out(
    link: &Path,
    target: &Path,
    staging: &Path,
    journal: &Path,
    target_existed: bool,
    cause: Error,
) -> Error {
    let restored = restore_original(link, staging)
        && kind_of(link) == Kind::Folder
        && drop_copy(target, target_existed).is_ok();
    if restored {
        let _ = fs::remove_file(journal);
    }
    restored_as(cause, restored)
}

/// The original back at `link` (from `staging` if it was renamed away).
fn restore_original(link: &Path, staging: &Path) -> bool {
    match kind_of(link) {
        Kind::Folder => true,
        Kind::Link => junction::remove(link).is_ok() && fs::rename(staging, link).is_ok(),
        Kind::Missing => fs::rename(staging, link).is_ok(),
        Kind::File => false,
    }
}

#[cfg(test)]
fn corrupt_one(dir: &Path) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(mut bytes) = fs::read(&p) {
                if let Some(b) = bytes.first_mut() {
                    *b ^= 0xFF;
                    let _ = fs::write(&p, bytes);
                    return;
                }
            }
        }
    }
}

#[cfg(not(test))]
const fn corrupt_one(_dir: &Path) {}

/// Move the folder a junction (or directory symbolic link) at `link` points to
/// back to `link`, then delete it on the other drive.
///
/// # Errors
/// See [`Error`]; on every error but `Io { restored: false }` nothing changed.
pub fn move_back(link: &Path, journal: &Path, now: i64, ctl: &Control<'_>) -> Result<Done, Error> {
    if !link.is_absolute() {
        return Err(Error::Refused(Refusal::NotAbsolute));
    }
    if journal.exists() {
        return Err(Error::Refused(Refusal::JournalPending(journal.into())));
    }
    if kind_of(link) != Kind::Link {
        return Err(Error::Refused(Refusal::NotALink(link.into())));
    }
    let target = junction::target(link).map_err(|e| io_err("read link", e, true))?;
    if !target.is_absolute() {
        return Err(Error::Refused(Refusal::NotAbsolute));
    }
    if target.parent().is_none_or(|p| p.as_os_str().is_empty()) {
        return Err(Error::Refused(Refusal::TargetIsRoot(target)));
    }
    match kind_of(&target) {
        Kind::Folder => {}
        Kind::Link => return Err(Error::Refused(Refusal::ContainsLink(target))),
        _ => return Err(Error::Refused(Refusal::BrokenLink(target))),
    }
    if is_within(&target, link) || is_within(link, &target) {
        return Err(Error::Refused(Refusal::Overlap));
    }
    let staging = sibling(link, BACK_SUFFIX);
    if kind_of(&staging) != Kind::Missing {
        return Err(Error::Refused(Refusal::StagingExists(staging)));
    }
    let (bytes, files) = measure(&target)?;

    let mut j = Journal {
        version: JOURNAL_VERSION,
        direction: Direction::Back,
        link: link.into(),
        target: target.clone(),
        step: Step::Copying,
        target_existed: false,
        started_at: now,
    };
    write_journal(journal, &j).map_err(|e| io_err("journal", e, true))?;

    let copied = (|| {
        fs::create_dir(&staging).map_err(|e| io_err("copy", e, false))?;
        let mut done = 0;
        copy_tree(&target, &staging, ctl, &mut done, bytes)?;
        if ctl.fails_at(FailAt::CorruptCopy) {
            corrupt_one(&staging);
        }
        let mut checked = 0;
        verify_tree(&target, &staging, ctl, &mut checked, bytes)
    })();
    if let Err(e) = copied {
        ctl.report(Phase::Rollback, 0, 0);
        let restored = remove_tree(&staging).is_ok();
        if restored {
            let _ = fs::remove_file(journal);
        }
        return Err(restored_as(e, restored));
    }

    set_step(journal, &mut j, Step::Switching)?;
    ctl.report(Phase::Switch, 0, 1);
    if ctl.cancelled() {
        return Err(undo_back(
            link,
            &target,
            &staging,
            journal,
            Error::Cancelled,
        ));
    }
    if let Err(e) = junction::remove(link) {
        return Err(undo_back(
            link,
            &target,
            &staging,
            journal,
            io_err("unlink", e, false),
        ));
    }
    if ctl.fails_at(FailAt::AfterUnlink) {
        return Err(undo_back(
            link,
            &target,
            &staging,
            journal,
            injected("rename"),
        ));
    }
    if let Err(e) = fs::rename(&staging, link) {
        return Err(undo_back(
            link,
            &target,
            &staging,
            journal,
            io_err("rename", e, false),
        ));
    }
    ctl.report(Phase::Switch, 1, 1);

    set_step(journal, &mut j, Step::Cleanup)?;
    ctl.report(Phase::Cleanup, 0, 1);
    let leftover = remove_tree(&target).err().map(|_| target.clone());
    let _ = fs::remove_file(journal);
    ctl.report(Phase::Cleanup, 1, 1);
    Ok(Done {
        bytes,
        files,
        leftover,
    })
}

/// Put a move back as it was: the junction at `link` again, the copy deleted.
fn undo_back(link: &Path, target: &Path, staging: &Path, journal: &Path, cause: Error) -> Error {
    let linked = match kind_of(link) {
        Kind::Link => true,
        Kind::Missing => junction::create(link, target).is_ok(),
        _ => false,
    };
    let restored = linked && remove_tree(staging).is_ok();
    if restored {
        let _ = fs::remove_file(journal);
    }
    restored_as(cause, restored)
}

/// What [`recover`] did with a move that was cut short.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "result")]
pub enum Recovery {
    /// The move was far enough to finish it.
    Finished {
        direction: Direction,
        link: PathBuf,
        target: PathBuf,
    },
    /// The move was undone; everything is where it was before.
    RolledBack {
        direction: Direction,
        link: PathBuf,
        target: PathBuf,
    },
    /// The folders are in a state the journal does not explain: nothing was
    /// touched, the journal stays.
    NeedsAttention {
        direction: Direction,
        link: PathBuf,
        target: PathBuf,
        step: Step,
    },
    /// The journal file cannot be read; it stays.
    Unreadable { journal: PathBuf },
}

/// Finish or undo the move recorded in `journal`, if any. Each rule only acts when
/// the folders are exactly in a state the step can leave behind.
#[must_use]
pub fn recover(journal: &Path) -> Option<Recovery> {
    let j = match read_journal(journal) {
        Ok(Some(j)) => j,
        Ok(None) => return None,
        Err(_) => {
            return Some(Recovery::Unreadable {
                journal: journal.into(),
            });
        }
    };
    let (link, target) = (j.link.clone(), j.target.clone());
    // a hand-edited journal must not make this delete a drive or the link itself
    let sane = link.is_absolute()
        && target.is_absolute()
        && target.parent().is_some()
        && link.parent().is_some()
        && !is_within(&target, &link)
        && !is_within(&link, &target);
    let outcome = if sane {
        match j.direction {
            Direction::Out => recover_out(&j),
            Direction::Back => recover_back(&j),
        }
    } else {
        None
    };
    Some(match outcome {
        Some(true) => {
            let _ = fs::remove_file(journal);
            Recovery::Finished {
                direction: j.direction,
                link,
                target,
            }
        }
        Some(false) => {
            let _ = fs::remove_file(journal);
            Recovery::RolledBack {
                direction: j.direction,
                link,
                target,
            }
        }
        None => Recovery::NeedsAttention {
            direction: j.direction,
            link,
            target,
            step: j.step,
        },
    })
}

/// `Some(true)` finished, `Some(false)` rolled back, `None` left alone.
fn recover_out(j: &Journal) -> Option<bool> {
    let staging = sibling(&j.link, MOVING_SUFFIX);
    let link = kind_of(&j.link);
    let staged = kind_of(&staging);
    match j.step {
        // the original was never touched: drop the (partial) copy
        Step::Copying | Step::Switching if link == Kind::Folder && staged == Kind::Missing => {
            drop_copy(&j.target, j.target_existed).ok().map(|()| false)
        }
        // the junction is in place and the copy was verified before the swap:
        // finish (the program may already have written to the new place)
        Step::Switching | Step::Cleanup if junction_points_at(&j.link, &j.target) => match staged {
            Kind::Folder => remove_tree(&staging).ok().map(|()| true),
            Kind::Missing => Some(true),
            _ => None,
        },
        // renamed away, no junction yet: rename back, drop the copy
        Step::Switching if link == Kind::Missing && staged == Kind::Folder => {
            fs::rename(&staging, &j.link).ok()?;
            drop_copy(&j.target, j.target_existed).ok().map(|()| false)
        }
        _ => None,
    }
}

fn recover_back(j: &Journal) -> Option<bool> {
    let staging = sibling(&j.link, BACK_SUFFIX);
    let link = kind_of(&j.link);
    let staged = kind_of(&staging);
    let target = kind_of(&j.target);
    match j.step {
        // the junction still stands: drop the copy coming back
        Step::Copying | Step::Switching if link == Kind::Link && target == Kind::Folder => {
            match staged {
                Kind::Folder => remove_tree(&staging).ok().map(|()| false),
                Kind::Missing => Some(false),
                _ => None,
            }
        }
        // junction removed, verified copy not renamed yet: finish
        Step::Switching if link == Kind::Missing && staged == Kind::Folder => {
            fs::rename(&staging, &j.link).ok()?;
            remove_tree(&j.target).ok().map(|()| true)
        }
        // the copy is in place: delete the one on the other drive
        Step::Switching | Step::Cleanup if link == Kind::Folder && staged == Kind::Missing => {
            remove_tree(&j.target).ok().map(|()| true)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
