//! Zalo view (`docs/ZALO.md`): how much space Zalo takes and where each folder
//! lives, moving its folders to another drive behind a directory junction, and
//! moving them back. Cleaning Zalo's junk is the Clean pipeline's job (the
//! `zalo.*` rules); the view only picks those rules.
//!
//! Every move is checked again right here, just before it runs (the plan the UI
//! showed may be stale), and is written to the audit log. A move cut short is
//! finished or undone the next time the view loads ([`zalo_status`]).

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nfd_apps::relocate::{Phase, Progress, Recovery};
use nfd_apps::zalo::{
    self, Drive, DriveKind, FolderKind, FolderOutcome, LiveEnv, MovePlan, Roots, ZaloStatus,
};
use nfd_core::exec;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use super::{CmdResult, err};

/// Progress events at most this often.
const EMIT_EVERY: Duration = Duration::from_millis(120);

/// One move at a time; the paths the view may reveal.
#[derive(Debug, Default)]
pub struct ZaloState {
    busy: AtomicBool,
    cancel: AtomicBool,
    shown: Mutex<Vec<PathBuf>>,
}

/// A move finished or undone at load time.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryDto {
    folder: FolderKind,
    #[serde(flatten)]
    recovery: Recovery,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusDto {
    #[serde(flatten)]
    status: ZaloStatus,
    recovered: Vec<RecoveryDto>,
}

/// The checked plan and, when it ran, how each folder ended.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveResult {
    plan: MovePlan,
    outcomes: Vec<FolderOutcome>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressDto {
    folder: FolderKind,
    phase: Phase,
    done: u64,
    total: u64,
    /// Position of the folder in the move (1-based) and how many there are.
    index: usize,
    count: usize,
}

fn journal_dir(app: &AppHandle) -> Option<PathBuf> {
    super::clean::app_local(app).map(|d| d.join("relocate"))
}

fn audit(app: &AppHandle, now: i64, line: &str) {
    if let Some(dir) = super::clean::audit_dir(app) {
        let _ = nfd_history::audit::note(&dir, now, &format!("zalo\t{line}"));
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| err("internal", e))
}

fn parse_kinds(kinds: &[String]) -> CmdResult<Vec<FolderKind>> {
    kinds
        .iter()
        .map(|k| FolderKind::parse(k).ok_or_else(|| err("invalid", k)))
        .collect()
}

fn recovery_line(kind: FolderKind, r: &Recovery) -> String {
    let (what, link, target) = match r {
        Recovery::Finished { link, target, .. } => ("recovered-finished", link, target),
        Recovery::RolledBack { link, target, .. } => ("recovered-undone", link, target),
        Recovery::NeedsAttention { link, target, .. } => ("needs-attention", link, target),
        Recovery::Unreadable { journal } => ("journal-unreadable", journal, journal),
    };
    format!(
        "{what}\t{}\t{}\t{}",
        kind.id(),
        link.display(),
        target.display()
    )
}

/// Zalo's folders, sizes and placement. Finishes or undoes a move that was cut
/// short first (Windows).
#[tauri::command]
pub async fn zalo_status(app: AppHandle, state: State<'_, ZaloState>) -> CmdResult<StatusDto> {
    let busy = state.busy.load(Ordering::Acquire);
    let journals = journal_dir(&app);
    let (status, recovered) = blocking(move || {
        let recovered = match (&journals, cfg!(windows) && !busy) {
            (Some(dir), true) => zalo::recover_all(dir),
            _ => Vec::new(),
        };
        (zalo::status(&Roots::live(), &LiveEnv::new()), recovered)
    })
    .await?;
    let now = exec::unix_now();
    for (kind, r) in &recovered {
        audit(&app, now, &recovery_line(*kind, r));
    }
    if let Ok(mut shown) = state.shown.lock() {
        *shown = status
            .folders
            .iter()
            .flat_map(|f| [Some(f.path.clone()), f.target.clone()])
            .flatten()
            .chain(status.received.as_ref().map(|r| r.path.clone()))
            .collect();
    }
    Ok(StatusDto {
        status,
        recovered: recovered
            .into_iter()
            .map(|(folder, recovery)| RecoveryDto { folder, recovery })
            .collect(),
    })
}

/// Local drives a folder can move to (fixed and removable), with free space.
#[tauri::command]
pub async fn zalo_drives() -> CmdResult<Vec<Drive>> {
    blocking(|| {
        LiveEnv::new()
            .drives()
            .iter()
            .filter(|d| matches!(d.kind, DriveKind::Fixed | DriveKind::Removable))
            .cloned()
            .collect()
    })
    .await
}

fn fresh_plan(kinds: &[FolderKind], dest: Option<&str>, back: bool) -> CmdResult<MovePlan> {
    let roots = Roots::live();
    let env = LiveEnv::new();
    let status = zalo::status(&roots, &env);
    if back {
        Ok(zalo::plan_back(&status, kinds, &env))
    } else {
        let dest = dest
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .ok_or_else(|| err("invalid", "no destination"))?;
        Ok(zalo::plan_out(
            &status,
            kinds,
            &PathBuf::from(dest),
            &roots,
            &env,
        ))
    }
}

/// Check a move without doing it: out to `dest` (each folder goes to
/// `<dest>\<its name>`), or `back` to the usual paths.
#[tauri::command]
pub async fn zalo_plan(
    kinds: Vec<String>,
    dest: Option<String>,
    back: bool,
) -> CmdResult<MovePlan> {
    let kinds = parse_kinds(&kinds)?;
    blocking(move || fresh_plan(&kinds, dest.as_deref(), back)).await?
}

/// Check again and carry out a move. `accept_removable`: the user said yes to a
/// removable destination. When the check fails the plan comes back with no
/// outcomes. Progress: `zalo-progress` events.
#[tauri::command]
pub async fn zalo_move(
    app: AppHandle,
    state: State<'_, ZaloState>,
    kinds: Vec<String>,
    dest: Option<String>,
    back: bool,
    accept_removable: bool,
) -> CmdResult<MoveResult> {
    if cfg!(not(windows)) {
        return Err(err("unsupported", "moving Zalo is Windows-only"));
    }
    let kinds = parse_kinds(&kinds)?;
    if state.busy.swap(true, Ordering::AcqRel) {
        return Err(err("busy", "a move is already running"));
    }
    state.cancel.store(false, Ordering::Release);
    let Some(journals) = journal_dir(&app) else {
        state.busy.store(false, Ordering::Release);
        return Err(err("internal", "no app data folder"));
    };
    let now = exec::unix_now();
    let handle = app.clone();
    let result = blocking(move || -> CmdResult<MoveResult> {
        for (kind, r) in zalo::recover_all(&journals) {
            audit(&handle, now, &recovery_line(kind, &r));
        }
        let plan = fresh_plan(&kinds, dest.as_deref(), back)?;
        if !plan.ready() || (!plan.warnings.is_empty() && !accept_removable) {
            return Ok(MoveResult {
                plan,
                outcomes: Vec::new(),
            });
        }
        let state = tauri::Manager::state::<ZaloState>(&handle);
        let count = plan.items.len();
        let last: Mutex<Option<Instant>> = Mutex::new(None);
        let emitter = handle.clone();
        let order: Vec<FolderKind> = plan.items.iter().map(|i| i.kind).collect();
        let progress = move |folder: FolderKind, p: Progress| {
            let edge = p.done == 0 || p.done >= p.total;
            if let Ok(mut at) = last.lock() {
                if !edge && at.is_some_and(|t| t.elapsed() < EMIT_EVERY) {
                    return;
                }
                *at = Some(Instant::now());
            }
            let index = order.iter().position(|k| *k == folder).map_or(0, |i| i + 1);
            let _ = emitter.emit(
                "zalo-progress",
                ProgressDto {
                    folder,
                    phase: p.phase,
                    done: p.done,
                    total: p.total,
                    index,
                    count,
                },
            );
        };
        for item in &plan.items {
            audit(
                &handle,
                now,
                &format!(
                    "{}-start\t{}\t{}\t{}\t{}",
                    if back { "move-back" } else { "move" },
                    item.kind.id(),
                    item.path.display(),
                    item.target.display(),
                    item.bytes
                ),
            );
        }
        let outcomes = zalo::run(&plan, &journals, now, &state.cancel, &progress);
        for o in &outcomes {
            audit(
                &handle,
                exec::unix_now(),
                &format!(
                    "{}\t{}\t{}\t{}{}",
                    if back { "move-back" } else { "move" },
                    o.kind.id(),
                    if o.ok {
                        "done"
                    } else {
                        o.code.unwrap_or("failed")
                    },
                    o.bytes,
                    o.message
                        .as_deref()
                        .map(|m| format!("\t{m}"))
                        .unwrap_or_default(),
                ),
            );
        }
        Ok(MoveResult { plan, outcomes })
    })
    .await;
    state.busy.store(false, Ordering::Release);
    result?
}

/// Stop the running move (it is undone).
#[tauri::command]
pub fn zalo_cancel(state: State<'_, ZaloState>) {
    state.cancel.store(true, Ordering::Release);
}

/// Show a folder the view listed in Explorer.
#[tauri::command]
pub fn zalo_reveal(app: AppHandle, state: State<'_, ZaloState>, path: String) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    let p = PathBuf::from(&path);
    let known = state
        .shown
        .lock()
        .map_err(|e| err("internal", e))?
        .iter()
        .any(|s| s == &p);
    if !known {
        return Err(err("not-found", path));
    }
    app.opener()
        .reveal_item_in_dir(&p)
        .map_err(|e| err("os", e))
}
