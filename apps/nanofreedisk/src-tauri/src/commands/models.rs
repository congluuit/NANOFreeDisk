//! DevCache → AI models: downloaded models one by one (Hugging Face, Ollama,
//! LM Studio, GPT4All, Whisper, torch hub, large model files), removed through
//! `Planner → SafetyGate → Executor` into the quarantine (kind `ai-models`).
//!
//! The app never closes a program: while Ollama, LM Studio or GPT4All runs, the
//! removal of their models is refused, and the executor checks again per item
//! ([`models::check_before_delete`]).

use std::sync::Mutex;

use nfd_core::safety::SafetyGate;
use nfd_devtools::models::{self, Locations, Options, Report};
use nfd_platform::Platform;
use serde::Serialize;
use tauri::{AppHandle, State, WebviewWindow};

use super::clean::{self, OperationDto};
use super::devcache::DevState;
use super::{AppState, CmdResult, err};

/// The last AI models scan.
#[derive(Debug, Default)]
pub struct ModelsState {
    report: Mutex<Option<Report>>,
}

fn running() -> Vec<String> {
    nfd_platform::locks::running_processes().unwrap_or_default()
}

/// Find the installed models (read-only).
#[tauri::command]
pub async fn models_scan(
    dev: State<'_, DevState>,
    models: State<'_, ModelsState>,
) -> CmdResult<Report> {
    let cancel = dev.start()?;
    let report = tauri::async_runtime::spawn_blocking(move || {
        let resolve = nfd_platform::Native.resolver();
        let env = |k: &str| std::env::var(k).ok();
        let loc = Locations::detect(&resolve, &env);
        let gate = SafetyGate::new(&resolve);
        models::scan(&loc, &Options::default(), &gate, &running(), Some(&cancel))
    })
    .await
    .map_err(|e| err("internal", e))?;
    dev.stop();
    dev.show(report.models.iter().map(|m| m.path.as_path()));
    *models.report.lock().map_err(|e| err("internal", e))? = Some(report.clone());
    Ok(report)
}

/// What removing the picked models does (shown in the confirmation).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelPlanDto {
    models: usize,
    items: usize,
    bytes: u64,
    kept_shared: u64,
    refused: Vec<String>,
    /// Owning programs that are running now (the removal is refused until closed).
    running: Vec<String>,
}

#[tauri::command]
pub async fn models_plan(
    models: State<'_, ModelsState>,
    ids: Vec<String>,
) -> CmdResult<ModelPlanDto> {
    let report = models
        .report
        .lock()
        .map_err(|e| err("internal", e))?
        .clone()
        .ok_or_else(|| err("no-models-scan", "no AI models scan yet"))?;
    tauri::async_runtime::spawn_blocking(move || {
        let p = models::prepare(&report, &ids);
        ModelPlanDto {
            models: p.models,
            items: p.plan.items.len(),
            bytes: p.bytes,
            kept_shared: p.kept_shared,
            refused: p.refused,
            running: models::running_owners(&p.owners, &running()),
        }
    })
    .await
    .map_err(|e| err("internal", e))
}

/// Move the picked models of the last scan to the quarantine. Progress streams as
/// `clean-progress`.
#[tauri::command]
pub async fn models_clean(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    dev: State<'_, DevState>,
    models: State<'_, ModelsState>,
    ids: Vec<String>,
) -> CmdResult<OperationDto> {
    let report = models
        .report
        .lock()
        .map_err(|e| err("internal", e))?
        .clone()
        .ok_or_else(|| err("no-models-scan", "no AI models scan yet"))?;
    let prepared = tauri::async_runtime::spawn_blocking(move || models::prepare(&report, &ids))
        .await
        .map_err(|e| err("internal", e))?;
    if prepared.plan.items.is_empty() {
        return Err(err("nothing-to-clean", "nothing to remove"));
    }
    let up = models::running_owners(&prepared.owners, &running());
    if !up.is_empty() {
        return Err(err("app-running", up.join(", ")));
    }
    let cancel = dev.start()?;
    let result = clean::execute_plan_returning(
        &app,
        &window,
        &state,
        prepared.plan,
        "ai-models",
        cancel,
        Box::new(|item| {
            let apps = if item.requires_closed.is_empty() {
                Vec::new()
            } else {
                running()
            };
            models::check_before_delete(item, &apps)
        }),
    )
    .await;
    dev.stop();
    *models.report.lock().map_err(|e| err("internal", e))? = None;
    result.map(|(dto, _)| dto)
}
