//! DevCache → AI models (`docs/AI_LEFTOVERS.md` §7): downloaded AI models listed one
//! by one with their size and when they were last used, instead of one
//! "Hugging Face cache" or "Ollama models" line.
//!
//! Stores read: the Hugging Face hub (one `models--org--name` folder per model,
//! dataset or space), Ollama (one manifest per `model:tag`, blobs shared between
//! models), LM Studio (`<publisher>/<repo>` folders), GPT4All, Whisper and torch hub
//! checkpoints (one file each), and large model files in Downloads, Desktop and
//! Documents.
//!
//! Safety of the removal ([`prepare`], [`check_before_delete`]):
//! * nothing is pre-selected; picked models go `Planner → SafetyGate → Executor`
//!   into the quarantine (restorable for 7 days);
//! * an Ollama model takes its manifest and only the blobs no other manifest still
//!   names, checked when the plan is made and again right before each blob moves
//!   (manifests move first, so a manifest that could not move keeps its blobs);
//! * apps that own a store must be closed: the plan carries them as
//!   `requires_closed` and the last check refuses an item while one runs;
//! * links are never followed, a folder holding AI conversation history or failing
//!   the SafetyGate is listed but cannot be picked.

pub mod ollama;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use nfd_core::exec::Refusal;
use nfd_core::plan::{self, CleanPlan, DeleteMode, PlanItem, PlanOptions};
use nfd_core::safety::{Origin, SafetyGate, agent_history_entry};
use nfd_platform::fsinfo::{self, LinkKind};
use serde::Serialize;

use crate::artifacts::NEVER_DESCEND;
use crate::fsutil::Totals;
use crate::{norm, within};

/// Loose files smaller than this are not listed.
pub const MIN_LOOSE_BYTES: u64 = 200 << 20;
/// Rule id of an Ollama blob in a plan ([`check_before_delete`] looks for it).
pub const OLLAMA_BLOB: &str = "model:ollama-blob";

/// Where a model was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    HuggingFace,
    Ollama,
    LmStudio,
    Gpt4all,
    Whisper,
    Torch,
    File,
}

impl Source {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::HuggingFace => "hugging-face",
            Self::Ollama => "ollama",
            Self::LmStudio => "lm-studio",
            Self::Gpt4all => "gpt4all",
            Self::Whisper => "whisper",
            Self::Torch => "torch",
            Self::File => "file",
        }
    }

    /// Programs that use the store and must be closed before a model goes.
    #[must_use]
    pub const fn owners(self) -> &'static [&'static str] {
        match self {
            Self::Ollama => &["ollama.exe", "ollama app.exe"],
            Self::LmStudio => &["LM Studio.exe"],
            Self::Gpt4all => &["chat.exe", "GPT4All.exe"],
            _ => &[],
        }
    }
}

/// What kind of entry a Hugging Face folder is (everything else is a model).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Model,
    Dataset,
    Space,
}

/// One file or folder a model removal moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub path: PathBuf,
    pub is_dir: bool,
    /// Bytes on disk.
    pub bytes: u64,
    pub files: u64,
    /// Logical size (files), compared again by the SafetyGate.
    pub size: u64,
    pub mtime: i64,
    /// An Ollama blob (checked against the manifests right before it moves).
    pub blob: bool,
}

/// One installed model.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    /// Stable key: the [`norm`]alized path of its folder, file or manifest.
    pub id: String,
    /// `org/name`, `model:tag`, a file name.
    pub name: String,
    pub source: Source,
    pub kind: Kind,
    /// Shown and revealed in Explorer.
    pub path: PathBuf,
    /// The store it belongs to (Ollama: the `models` folder).
    pub store: PathBuf,
    /// Bytes freed when it goes (shared Ollama layers are not counted).
    pub bytes: u64,
    /// Ollama: bytes of layers other models use too (they stay).
    pub shared_bytes: u64,
    /// Ollama: how many other models share a layer with it.
    pub shared_with: usize,
    pub files: u64,
    /// Newest write of what it holds (Unix seconds).
    pub modified: i64,
    /// Best guess of the last use: Hugging Face `refs` / `snapshots` entries, the
    /// file or manifest time elsewhere.
    pub last_used: i64,
    pub truncated: bool,
    /// Programs that must be closed first, and those of them running at scan time.
    pub owners: Vec<&'static str>,
    pub running: Vec<String>,
    /// Why it cannot be picked: a SafetyGate code, `contains-history`, `too-large`.
    pub blocked: Option<String>,
    #[serde(skip)]
    pub parts: Vec<Part>,
}

/// Where the stores are (tests point these into a fixture).
#[derive(Debug, Clone, Default)]
pub struct Locations {
    /// Hugging Face hub folders (`…/huggingface/hub`).
    pub hf: Vec<PathBuf>,
    /// Ollama `models` folders.
    pub ollama: Vec<PathBuf>,
    /// LM Studio `models` folders (`<publisher>/<repo>` inside).
    pub lmstudio: Vec<PathBuf>,
    pub gpt4all: Vec<PathBuf>,
    pub whisper: Vec<PathBuf>,
    /// torch hub `checkpoints` folders.
    pub torch: Vec<PathBuf>,
    /// Folders searched for large model files (Downloads, Desktop, Documents).
    pub loose: Vec<PathBuf>,
}

fn push_unique(list: &mut Vec<PathBuf>, p: PathBuf) {
    let key = norm(&p.to_string_lossy());
    if !list.iter().any(|x| norm(&x.to_string_lossy()) == key) {
        list.push(p);
    }
}

impl Locations {
    /// The real stores on this machine (`HF_HUB_CACHE`, `HUGGINGFACE_HUB_CACHE`,
    /// `HF_HOME` and `OLLAMA_MODELS` honoured); folders that do not exist are left out.
    #[must_use]
    pub fn detect(
        resolve: &dyn Fn(&str) -> Option<String>,
        env: &dyn Fn(&str) -> Option<String>,
    ) -> Self {
        let var = |k: &str| env(k).filter(|v| !v.trim().is_empty()).map(PathBuf::from);
        let home = resolve("HOME").map(PathBuf::from);
        let local = resolve("LOCALAPPDATA").map(PathBuf::from);
        let mut l = Self::default();
        for k in ["HF_HUB_CACHE", "HUGGINGFACE_HUB_CACHE"] {
            if let Some(p) = var(k) {
                push_unique(&mut l.hf, p);
            }
        }
        if let Some(p) = var("HF_HOME") {
            push_unique(&mut l.hf, p.join("hub"));
        }
        if let Some(h) = &home {
            push_unique(&mut l.hf, h.join(".cache").join("huggingface").join("hub"));
        }
        if let Some(p) = var("OLLAMA_MODELS") {
            push_unique(&mut l.ollama, p);
        }
        if let Some(h) = &home {
            push_unique(&mut l.ollama, h.join(".ollama").join("models"));
            push_unique(&mut l.lmstudio, h.join(".lmstudio").join("models"));
            push_unique(
                &mut l.lmstudio,
                h.join(".cache").join("lm-studio").join("models"),
            );
            push_unique(&mut l.whisper, h.join(".cache").join("whisper"));
            push_unique(
                &mut l.torch,
                h.join(".cache")
                    .join("torch")
                    .join("hub")
                    .join("checkpoints"),
            );
            for d in ["Downloads", "Desktop", "Documents"] {
                push_unique(&mut l.loose, h.join(d));
            }
        }
        if let Some(lo) = &local {
            push_unique(&mut l.gpt4all, lo.join("nomic.ai").join("GPT4All"));
        }
        for list in [
            &mut l.hf,
            &mut l.ollama,
            &mut l.lmstudio,
            &mut l.gpt4all,
            &mut l.whisper,
            &mut l.torch,
            &mut l.loose,
        ] {
            list.retain(|d| is_dir(d));
        }
        l
    }

    /// Every store folder (the loose-file search skips them).
    fn stores(&self) -> Vec<PathBuf> {
        [
            &self.hf,
            &self.ollama,
            &self.lmstudio,
            &self.gpt4all,
            &self.whisper,
            &self.torch,
        ]
        .into_iter()
        .flatten()
        .cloned()
        .collect()
    }
}

/// Options of [`scan`].
#[derive(Debug, Clone)]
pub struct Options {
    /// Entries visited per model folder.
    pub max_entries: u64,
    /// Folder levels searched below Downloads / Desktop / Documents.
    pub loose_depth: usize,
    /// Folders visited per loose root at most.
    pub loose_dirs: usize,
    pub min_loose_bytes: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_entries: 2_000_000,
            loose_depth: 4,
            loose_dirs: 20_000,
            min_loose_bytes: MIN_LOOSE_BYTES,
        }
    }
}

/// A store that was searched.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Store {
    pub source: Source,
    pub path: PathBuf,
}

/// Everything [`scan`] returns.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// Largest first.
    pub models: Vec<Model>,
    pub stores: Vec<Store>,
    /// Bytes of the models that can be picked.
    pub total_bytes: u64,
    pub cancelled: bool,
}

fn is_dir(path: &Path) -> bool {
    fsinfo::file_info(path).is_ok_and(|i| i.is_dir && i.link == LinkKind::None)
}

/// A folder walk: totals, the newest entry of any kind (links included, never
/// followed) and whether AI conversation history sits inside.
#[derive(Debug, Default)]
struct Walk {
    totals: Totals,
    newest_any: i64,
    history: bool,
}

fn walk(root: &Path, max_entries: u64) -> Walk {
    let mut w = Walk::default();
    let Ok(info) = fsinfo::file_info(root) else {
        return w;
    };
    if info.link != LinkKind::None {
        return w;
    }
    if !info.is_dir {
        w.totals = Totals {
            bytes: info.on_disk,
            files: 1,
            newest: info.mtime,
            truncated: false,
        };
        w.newest_any = info.mtime;
        return w;
    }
    let mut seen = 0u64;
    let root_name = root.file_name().map(|n| n.to_string_lossy().into_owned());
    let mut stack = vec![(root.to_path_buf(), root_name)];
    while let Some((dir, name)) = stack.pop() {
        let Ok(items) = fsinfo::read_dir(&dir, false) else {
            continue;
        };
        for item in items {
            seen += 1;
            if seen > max_entries {
                w.totals.truncated = true;
                return w;
            }
            let child = item.name.to_string_lossy().into_owned();
            if agent_history_entry(name.as_deref(), &child).is_some() {
                w.history = true;
            }
            let Ok(info) = item.info else { continue };
            w.newest_any = w.newest_any.max(info.mtime);
            if info.link != LinkKind::None {
                continue;
            }
            if info.is_dir {
                stack.push((dir.join(&child), Some(child)));
            } else {
                w.totals.bytes += info.on_disk;
                w.totals.files += 1;
                w.totals.newest = w.totals.newest.max(info.mtime);
            }
        }
    }
    w
}

struct Found {
    name: String,
    source: Source,
    kind: Kind,
    path: PathBuf,
    store: PathBuf,
    walk: Walk,
    last_used: i64,
}

fn model_of(f: Found, gate: &SafetyGate, running: &[String]) -> Model {
    let owners = f.source.owners().to_vec();
    let blocked = gate
        .check_path(&f.path, Origin::Manual)
        .err()
        .map(|b| b.code().to_owned())
        .or_else(|| f.walk.history.then(|| "contains-history".to_owned()))
        .or_else(|| f.walk.totals.truncated.then(|| "too-large".to_owned()));
    let is_dir = is_dir(&f.path);
    let size = if is_dir {
        0
    } else {
        fsinfo::file_info(&f.path).map_or(0, |i| i.logical)
    };
    let t = f.walk.totals;
    Model {
        id: norm(&f.path.to_string_lossy()),
        name: f.name,
        source: f.source,
        kind: f.kind,
        running: owners
            .iter()
            .filter(|o| nfd_platform::locks::is_running(running, o))
            .map(|o| (*o).to_owned())
            .collect(),
        owners,
        parts: vec![Part {
            path: f.path.clone(),
            is_dir,
            bytes: t.bytes,
            files: t.files,
            size,
            mtime: t.newest,
            blob: false,
        }],
        path: f.path,
        store: f.store,
        bytes: t.bytes,
        shared_bytes: 0,
        shared_with: 0,
        files: t.files,
        modified: t.newest,
        last_used: if f.last_used > 0 {
            f.last_used
        } else {
            t.newest
        },
        truncated: t.truncated,
        blocked,
    }
}

/// `models--org--name` → (`org/name`, kind).
#[must_use]
pub fn hf_name(folder: &str) -> Option<(String, Kind)> {
    let (prefix, rest) = folder.split_once("--")?;
    let kind = match prefix {
        "models" => Kind::Model,
        "datasets" => Kind::Dataset,
        "spaces" => Kind::Space,
        _ => return None,
    };
    (!rest.is_empty()).then(|| (rest.replace("--", "/"), kind))
}

fn scan_hf(hub: &Path, max: u64) -> Vec<Found> {
    let mut out = Vec::new();
    for name in crate::fsutil::subdirs(hub) {
        let Some((model, kind)) = hf_name(&name) else {
            continue;
        };
        let path = hub.join(&name);
        let w = walk(&path, max);
        // snapshot links are counted once (as the blob); their own times say
        // when a revision was last fetched
        let last_used = ["refs", "snapshots"]
            .iter()
            .map(|d| walk(&path.join(d), max).newest_any)
            .max()
            .unwrap_or(0);
        out.push(Found {
            name: model,
            source: Source::HuggingFace,
            kind,
            path,
            store: hub.to_path_buf(),
            walk: w,
            last_used,
        });
    }
    out
}

fn scan_lmstudio(models: &Path, max: u64) -> Vec<Found> {
    let mut out = Vec::new();
    let Ok(publishers) = fsinfo::read_dir(models, false) else {
        return out;
    };
    for p in publishers {
        let Ok(info) = p.info else { continue };
        if info.link != LinkKind::None {
            continue;
        }
        let publisher = p.name.to_string_lossy().into_owned();
        let ppath = models.join(&publisher);
        if !info.is_dir {
            if is_model_file(&publisher) {
                out.push(file_found(ppath, publisher, Source::LmStudio, models, max));
            }
            continue;
        }
        let Ok(repos) = fsinfo::read_dir(&ppath, false) else {
            continue;
        };
        for r in repos {
            let Ok(info) = r.info else { continue };
            if info.link != LinkKind::None {
                continue;
            }
            let repo = r.name.to_string_lossy().into_owned();
            let path = ppath.join(&repo);
            if info.is_dir {
                let w = walk(&path, max);
                out.push(Found {
                    name: format!("{publisher}/{repo}"),
                    source: Source::LmStudio,
                    kind: Kind::Model,
                    last_used: w.newest_any,
                    path,
                    store: models.to_path_buf(),
                    walk: w,
                });
            } else if is_model_file(&repo) {
                out.push(file_found(
                    path,
                    format!("{publisher}/{repo}"),
                    Source::LmStudio,
                    models,
                    max,
                ));
            }
        }
    }
    out
}

fn file_found(path: PathBuf, name: String, source: Source, store: &Path, max: u64) -> Found {
    let w = walk(&path, max);
    Found {
        name,
        source,
        kind: Kind::Model,
        last_used: w.totals.newest,
        path,
        store: store.to_path_buf(),
        walk: w,
    }
}

/// Model files directly inside `dir` with one of `exts` (no size limit: the store
/// only holds models).
fn scan_files(dir: &Path, source: Source, exts: &[&str], max: u64) -> Vec<Found> {
    let Ok(items) = fsinfo::read_dir(dir, false) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter(|i| {
            i.info
                .as_ref()
                .is_ok_and(|f| !f.is_dir && f.link == LinkKind::None)
        })
        .map(|i| i.name.to_string_lossy().into_owned())
        .filter(|n| exts.is_empty() || exts.contains(&ext(n).as_str()))
        .map(|n| {
            let shown = if source == Source::Whisper {
                n.rsplit_once('.').map_or(n.clone(), |(s, _)| s.to_owned())
            } else {
                n.clone()
            };
            file_found(dir.join(&n), shown, source, dir, max)
        })
        .collect()
}

fn ext(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Weights files that are models on their own.
const STRONG: &[&str] = &["gguf", "safetensors", "ckpt"];
/// Extensions other files use too: only next to a `config.json` or below a folder
/// whose name says "model".
const WEAK: &[&str] = &["pt", "pth", "onnx", "bin"];

fn is_model_file(name: &str) -> bool {
    let e = ext(name);
    STRONG.contains(&e.as_str()) || WEAK.contains(&e.as_str())
}

fn scan_loose(root: &Path, stores: &[String], opts: &Options) -> Vec<Found> {
    let mut out = Vec::new();
    let mut visited = 0usize;
    let mut stack = vec![(root.to_path_buf(), 0usize, false)];
    while let Some((dir, depth, model_dir)) = stack.pop() {
        visited += 1;
        if visited > opts.loose_dirs {
            break;
        }
        let Ok(items) = fsinfo::read_dir(&dir, false) else {
            continue;
        };
        let has_config = items
            .iter()
            .any(|i| i.name.to_string_lossy().eq_ignore_ascii_case("config.json"));
        for item in items {
            let Ok(info) = item.info else { continue };
            if info.link != LinkKind::None {
                continue;
            }
            let name = item.name.to_string_lossy().into_owned();
            let path = dir.join(&name);
            if info.is_dir {
                let lower = name.to_lowercase();
                if depth + 1 > opts.loose_depth
                    || name.starts_with('.')
                    || NEVER_DESCEND.contains(&lower.as_str())
                    || stores
                        .iter()
                        .any(|s| within(&norm(&path.to_string_lossy()), s))
                {
                    continue;
                }
                stack.push((path, depth + 1, model_dir || lower.contains("model")));
                continue;
            }
            let e = ext(&name);
            let wanted = STRONG.contains(&e.as_str())
                || (WEAK.contains(&e.as_str()) && (has_config || model_dir));
            if wanted && info.logical >= opts.min_loose_bytes {
                out.push(Found {
                    name: name.clone(),
                    source: Source::File,
                    kind: Kind::Model,
                    last_used: info.mtime,
                    store: root.to_path_buf(),
                    walk: Walk {
                        totals: Totals {
                            bytes: info.on_disk,
                            files: 1,
                            newest: info.mtime,
                            truncated: false,
                        },
                        newest_any: info.mtime,
                        history: false,
                    },
                    path,
                });
            }
        }
    }
    out
}

/// One `model:tag` per manifest: its own layers are what removing it frees, layers
/// other manifests name too are shared and stay.
fn scan_ollama(store: &Path, gate: &SafetyGate, running: &[String]) -> Vec<Model> {
    let manifests = ollama::manifests(store);
    let mut users: HashMap<&str, Vec<usize>> = HashMap::new();
    for (n, m) in manifests.iter().enumerate() {
        for d in &m.digests {
            users.entry(d.as_str()).or_default().push(n);
        }
    }
    let mut blobs: HashMap<&str, Option<(PathBuf, fsinfo::FileInfo)>> = HashMap::new();
    let owners = Source::Ollama.owners().to_vec();
    let up: Vec<String> = owners
        .iter()
        .filter(|o| nfd_platform::locks::is_running(running, o))
        .map(|o| (*o).to_owned())
        .collect();
    manifests
        .iter()
        .enumerate()
        .map(|(n, m)| {
            let mut parts = vec![Part {
                path: m.path.clone(),
                is_dir: false,
                bytes: m.info.on_disk,
                files: 1,
                size: m.info.logical,
                mtime: m.info.mtime,
                blob: false,
            }];
            let mut shared_bytes = 0;
            let mut others: HashSet<usize> = HashSet::new();
            let mut newest = m.info.mtime;
            for d in &m.digests {
                let Some((path, info)) = blobs
                    .entry(d.as_str())
                    .or_insert_with(|| ollama::blob_info(store, d))
                    .clone()
                else {
                    continue;
                };
                newest = newest.max(info.mtime);
                let sharing: Vec<usize> = users[d.as_str()]
                    .iter()
                    .copied()
                    .filter(|&o| o != n)
                    .collect();
                if sharing.is_empty() {
                    parts.push(Part {
                        path,
                        is_dir: false,
                        bytes: info.on_disk,
                        files: 1,
                        size: info.logical,
                        mtime: info.mtime,
                        blob: true,
                    });
                } else {
                    shared_bytes += info.on_disk;
                    others.extend(sharing);
                }
            }
            let blocked = parts.iter().find_map(|p| {
                gate.check_path(&p.path, Origin::Manual)
                    .err()
                    .map(|b| b.code().to_owned())
            });
            let bytes = parts.iter().map(|p| p.bytes).sum();
            Model {
                id: norm(&m.path.to_string_lossy()),
                name: m.name.clone(),
                source: Source::Ollama,
                kind: Kind::Model,
                path: m.path.clone(),
                store: store.to_path_buf(),
                bytes,
                shared_bytes,
                shared_with: others.len(),
                files: u64::try_from(parts.len()).unwrap_or(u64::MAX),
                modified: newest,
                last_used: m.info.mtime,
                truncated: false,
                owners: owners.clone(),
                running: up.clone(),
                blocked,
                parts,
            }
        })
        .collect()
}

/// Find the models in `loc`. `running` are the running exe names
/// (`nfd_platform::locks::running_processes`); `cancel` stops between stores.
#[must_use]
pub fn scan(
    loc: &Locations,
    opts: &Options,
    gate: &SafetyGate,
    running: &[String],
    cancel: Option<&AtomicBool>,
) -> Report {
    let stopped = || cancel.is_some_and(|c| c.load(Ordering::Relaxed));
    let max = opts.max_entries;
    let mut report = Report::default();
    let mut found: Vec<Found> = Vec::new();
    let mut models: Vec<Model> = Vec::new();
    let mut store = |source: Source, path: &Path| {
        report.stores.push(Store {
            source,
            path: path.to_path_buf(),
        });
    };
    for hub in &loc.hf {
        store(Source::HuggingFace, hub);
        found.extend(scan_hf(hub, max));
    }
    for s in &loc.ollama {
        if stopped() {
            break;
        }
        store(Source::Ollama, s);
        models.extend(scan_ollama(s, gate, running));
    }
    for s in &loc.lmstudio {
        store(Source::LmStudio, s);
        found.extend(scan_lmstudio(s, max));
    }
    for s in &loc.gpt4all {
        store(Source::Gpt4all, s);
        found.extend(scan_files(s, Source::Gpt4all, &["gguf", "bin"], max));
    }
    for s in &loc.whisper {
        store(Source::Whisper, s);
        found.extend(scan_files(s, Source::Whisper, &["pt"], max));
    }
    for s in &loc.torch {
        store(Source::Torch, s);
        found.extend(scan_files(s, Source::Torch, &[], max));
    }
    let stores: Vec<String> = loc
        .stores()
        .iter()
        .map(|s| norm(&s.to_string_lossy()))
        .collect();
    for root in &loc.loose {
        if stopped() {
            break;
        }
        store(Source::File, root);
        found.extend(scan_loose(root, &stores, opts));
    }
    report.cancelled = stopped();
    models.extend(found.into_iter().map(|f| model_of(f, gate, running)));
    // the same folder reached through two configured stores is listed once
    let mut seen = HashSet::new();
    models.retain(|m| seen.insert(m.id.clone()));
    models.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    report.total_bytes = models
        .iter()
        .filter(|m| m.blocked.is_none())
        .map(|m| m.bytes)
        .sum();
    report.models = models;
    report
}

/// What removing the picked models does.
#[derive(Debug, Clone, Default)]
pub struct Prepared {
    pub plan: CleanPlan,
    /// Models in the plan.
    pub models: usize,
    pub bytes: u64,
    /// Ollama layers the picked models use that other models still need (kept).
    pub kept_shared: u64,
    /// Picked models that cannot go (blocked, gone): their ids.
    pub refused: Vec<String>,
    /// Programs that must be closed (exe names, sorted).
    pub owners: Vec<String>,
}

fn item_of(p: &Part, model: &Model) -> PlanItem {
    let mut item = PlanItem::manual(p.path.clone(), p.is_dir, p.bytes, p.files, p.mtime);
    item.size = if p.is_dir { 0 } else { p.size };
    item.rule_id = Some(if p.blob {
        OLLAMA_BLOB.to_owned()
    } else {
        format!("model:{}", model.source.as_str())
    });
    item.requires_closed = model.owners.iter().map(|o| (*o).to_owned()).collect();
    item
}

/// Plan the removal of the models `ids` of `report`. Ollama stores are read again:
/// a blob goes only when no manifest outside the picked ones names it now.
#[must_use]
pub fn prepare(report: &Report, ids: &[String]) -> Prepared {
    let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let mut out = Prepared::default();
    let mut items = Vec::new();
    let mut owners: Vec<String> = Vec::new();
    let mut ollama_picked: BTreeMap<PathBuf, Vec<&Model>> = BTreeMap::new();
    for m in report
        .models
        .iter()
        .filter(|m| wanted.contains(m.id.as_str()))
    {
        if m.blocked.is_some() {
            out.refused.push(m.id.clone());
            continue;
        }
        owners.extend(m.owners.iter().map(|o| (*o).to_owned()));
        if m.source == Source::Ollama {
            ollama_picked.entry(m.store.clone()).or_default().push(m);
            continue;
        }
        out.models += 1;
        items.extend(m.parts.iter().map(|p| item_of(p, m)));
    }
    for (store, picked) in ollama_picked {
        let now = ollama::manifests(&store);
        let picked_keys: HashSet<String> = picked.iter().map(|m| m.id.clone()).collect();
        let still_used: HashSet<&str> = now
            .iter()
            .filter(|m| !picked_keys.contains(&norm(&m.path.to_string_lossy())))
            .flat_map(|m| m.digests.iter().map(String::as_str))
            .collect();
        let mut taken: HashSet<&str> = HashSet::new();
        for model in picked {
            let Some(man) = now
                .iter()
                .find(|x| norm(&x.path.to_string_lossy()) == model.id)
            else {
                out.refused.push(model.id.clone());
                continue;
            };
            out.models += 1;
            items.push(item_of(
                &Part {
                    path: man.path.clone(),
                    is_dir: false,
                    bytes: man.info.on_disk,
                    files: 1,
                    size: man.info.logical,
                    mtime: man.info.mtime,
                    blob: false,
                },
                model,
            ));
            for d in &man.digests {
                let Some((path, info)) = ollama::blob_info(&store, d) else {
                    continue;
                };
                if still_used.contains(d.as_str()) {
                    if taken.insert(d.as_str()) {
                        out.kept_shared += info.on_disk;
                    }
                    continue;
                }
                if !taken.insert(d.as_str()) {
                    continue;
                }
                items.push(item_of(
                    &Part {
                        path,
                        is_dir: false,
                        bytes: info.on_disk,
                        files: 1,
                        size: info.logical,
                        mtime: info.mtime,
                        blob: true,
                    },
                    model,
                ));
            }
        }
    }
    let mut plan = plan::build(items, PlanOptions::default());
    for item in &mut plan.items {
        item.mode = DeleteMode::Quarantine;
    }
    // manifests before blobs: a blob is only checked once its manifest is gone
    plan.items
        .sort_by_key(|i| i.rule_id.as_deref() == Some(OLLAMA_BLOB));
    out.bytes = plan.selected_bytes();
    owners.sort();
    owners.dedup();
    out.owners = owners;
    out.plan = plan;
    out
}

/// Programs of `owners` that are running.
#[must_use]
pub fn running_owners(owners: &[String], running: &[String]) -> Vec<String> {
    owners
        .iter()
        .filter(|o| nfd_platform::locks::is_running(running, o))
        .cloned()
        .collect()
}

/// The last check right before `item` moves (after the SafetyGate): its owning
/// app must be closed, and an Ollama blob must not be named by any manifest that is
/// still on disk.
///
/// # Errors
/// `app-running` or `model-shared`.
pub fn check_before_delete(item: &PlanItem, running: &[String]) -> Result<(), Refusal> {
    let up = running_owners(&item.requires_closed, running);
    if !up.is_empty() {
        return Err(Refusal {
            code: "app-running",
            message: format!("close {} first", up.join(", ")),
        });
    }
    if item.rule_id.as_deref() == Some(OLLAMA_BLOB) {
        let store = item.path.parent().and_then(Path::parent);
        let digest = ollama::digest_of(&item.path);
        let (Some(store), Some(digest)) = (store, digest) else {
            return Err(Refusal {
                code: "model-shared",
                message: "not an Ollama blob".into(),
            });
        };
        if ollama::referenced(store, &[]).contains(&digest) {
            return Err(Refusal {
                code: "model-shared",
                message: format!("{digest} is still used by another model"),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
