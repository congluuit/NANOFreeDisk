use std::fs;
use std::path::{Path, PathBuf};

use super::*;

fn gate() -> SafetyGate {
    SafetyGate::new(&|_: &str| None)
}

fn write(path: &Path, len: usize) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, vec![7u8; len]).expect("write");
}

fn scan_only(loc: &Locations) -> Report {
    let opts = Options {
        min_loose_bytes: 1000,
        ..Options::default()
    };
    scan(loc, &opts, &gate(), &[], None)
}

fn by_name<'a>(r: &'a Report, name: &str) -> &'a Model {
    r.models
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("{name} not found in {:?}", names(r)))
}

fn names(r: &Report) -> Vec<String> {
    r.models.iter().map(|m| m.name.clone()).collect()
}

#[test]
fn hugging_face_without_symlinks_lists_one_entry_per_repo() {
    let dir = tempfile::tempdir().expect("tmp");
    let hub = dir.path().join("hub");
    let m = hub.join("models--meta-llama--Llama-3-8B");
    fs::create_dir_all(m.join("blobs")).expect("mkdir");
    write(&m.join("refs/main"), 40);
    write(&m.join("snapshots/abc/config.json"), 600);
    write(&m.join("snapshots/abc/model.safetensors"), 50_000);
    write(
        &hub.join("datasets--org--data/snapshots/r1/train.parquet"),
        9_000,
    );
    write(&hub.join("spaces--org--demo/snapshots/r1/app.py"), 100);
    write(&hub.join(".locks/models--meta-llama--Llama-3-8B/x.lock"), 1);
    write(&hub.join("version.txt"), 1);
    let r = scan_only(&Locations {
        hf: vec![hub],
        ..Locations::default()
    });
    assert_eq!(r.models.len(), 3, "{:?}", names(&r));
    let llama = by_name(&r, "meta-llama/Llama-3-8B");
    assert_eq!(llama.kind, Kind::Model);
    assert_eq!(llama.source, Source::HuggingFace);
    assert_eq!(llama.files, 3);
    assert!(llama.bytes >= 50_000);
    assert!(llama.last_used > 0);
    assert!(llama.blocked.is_none());
    assert!(llama.owners.is_empty());
    assert_eq!(by_name(&r, "org/data").kind, Kind::Dataset);
    assert_eq!(by_name(&r, "org/demo").kind, Kind::Space);
    assert_eq!(r.models[0].name, "meta-llama/Llama-3-8B", "largest first");
}

#[test]
fn hugging_face_with_symlinks_counts_blobs_once() {
    let dir = tempfile::tempdir().expect("tmp");
    let m = dir.path().join("hub/models--org--tiny");
    let blob = m.join("blobs/0123abcd");
    write(&blob, 40_000);
    write(&m.join("refs/main"), 40);
    let link = m.join("snapshots/rev/model.safetensors");
    fs::create_dir_all(link.parent().expect("p")).expect("mkdir");
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&blob, &link);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(&blob, &link);
    if made.is_err() {
        eprintln!("symlinks not allowed here (Windows without Developer Mode): skipped");
        return;
    }
    let r = scan_only(&Locations {
        hf: vec![dir.path().join("hub")],
        ..Locations::default()
    });
    let tiny = by_name(&r, "org/tiny");
    assert_eq!(
        tiny.files, 2,
        "blob and ref; the snapshot link is not counted"
    );
    assert!(
        tiny.bytes >= 40_000 && tiny.bytes < 80_000,
        "{}",
        tiny.bytes
    );
}

const HEX: [&str; 5] = ["1", "2", "3", "4", "5"];

fn digest(n: usize) -> String {
    format!("sha256:{}", HEX[n].repeat(64))
}

fn manifest(store: &Path, rel: &str, digests: &[usize]) -> PathBuf {
    let layers: Vec<String> = digests[1..]
        .iter()
        .map(|d| format!(r#"{{"mediaType":"x","digest":"{}","size":1}}"#, digest(*d)))
        .collect();
    let body = format!(
        r#"{{"schemaVersion":2,"config":{{"digest":"{}","size":1}},"layers":[{}]}}"#,
        digest(digests[0]),
        layers.join(",")
    );
    let path = store.join("manifests").join(rel);
    fs::create_dir_all(path.parent().expect("p")).expect("mkdir");
    fs::write(&path, body).expect("w");
    path
}

/// Two models sharing blob 0 (the weights of a base model); 1 and 2 are their own
/// config blobs, 3 belongs to the first only.
fn ollama_store(dir: &Path) -> PathBuf {
    let store = dir.join("models");
    for (n, len) in [(0, 30_000), (1, 100), (2, 100), (3, 8_000)] {
        write(&ollama::blob_path(&store, &digest(n)), len);
    }
    manifest(
        &store,
        "registry.ollama.ai/library/llama3/latest",
        &[1, 0, 3],
    );
    manifest(
        &store,
        "registry.ollama.ai/library/llama3/instruct",
        &[2, 0],
    );
    // not a manifest: ignored
    write(
        &store.join("manifests/registry.ollama.ai/library/junk/README"),
        10,
    );
    store
}

#[test]
fn ollama_lists_tags_and_counts_shared_layers_apart() {
    let dir = tempfile::tempdir().expect("tmp");
    let store = ollama_store(dir.path());
    let r = scan_only(&Locations {
        ollama: vec![store.clone()],
        ..Locations::default()
    });
    assert_eq!(names(&r).len(), 2, "{:?}", names(&r));
    let latest = by_name(&r, "llama3:latest");
    assert_eq!(latest.shared_with, 1);
    assert!(latest.shared_bytes >= 30_000);
    assert!(
        latest.bytes >= 8_100 && latest.bytes < 30_000,
        "{}",
        latest.bytes
    );
    assert_eq!(latest.files, 3, "manifest, config, own layer");
    assert_eq!(latest.owners, ["ollama.exe", "ollama app.exe"]);
    let instruct = by_name(&r, "llama3:instruct");
    assert_eq!(instruct.shared_with, 1);
    assert_eq!(instruct.files, 2);
}

#[test]
fn removing_one_ollama_model_keeps_shared_blobs() {
    let dir = tempfile::tempdir().expect("tmp");
    let store = ollama_store(dir.path());
    let r = scan_only(&Locations {
        ollama: vec![store.clone()],
        ..Locations::default()
    });
    let id = by_name(&r, "llama3:latest").id.clone();
    let p = prepare(&r, std::slice::from_ref(&id));
    assert_eq!(p.models, 1);
    let paths: Vec<&Path> = p.plan.items.iter().map(|i| i.path.as_path()).collect();
    assert_eq!(paths.len(), 3, "{paths:?}");
    assert!(
        paths[0].starts_with(store.join("manifests")),
        "manifest first"
    );
    assert!(!paths.contains(&ollama::blob_path(&store, &digest(0)).as_path()));
    assert!(paths.contains(&ollama::blob_path(&store, &digest(3)).as_path()));
    assert!(p.kept_shared >= 30_000);
    assert!(
        p.plan
            .items
            .iter()
            .all(|i| i.mode == DeleteMode::Quarantine)
    );
    assert!(
        p.plan
            .items
            .iter()
            .all(|i| i.requires_closed.contains(&"ollama.exe".to_owned()))
    );
    assert_eq!(p.owners, ["ollama app.exe", "ollama.exe"]);
}

#[test]
fn removing_every_user_of_a_blob_takes_it_once() {
    let dir = tempfile::tempdir().expect("tmp");
    let store = ollama_store(dir.path());
    let r = scan_only(&Locations {
        ollama: vec![store.clone()],
        ..Locations::default()
    });
    let ids: Vec<String> = r.models.iter().map(|m| m.id.clone()).collect();
    let p = prepare(&r, &ids);
    assert_eq!(p.models, 2);
    assert_eq!(p.kept_shared, 0);
    let shared = ollama::blob_path(&store, &digest(0));
    assert_eq!(p.plan.items.iter().filter(|i| i.path == shared).count(), 1);
    assert_eq!(p.plan.items.len(), 6, "2 manifests and 4 blobs");
}

#[test]
fn a_model_pulled_after_the_scan_protects_its_blobs() {
    let dir = tempfile::tempdir().expect("tmp");
    let store = ollama_store(dir.path());
    let r = scan_only(&Locations {
        ollama: vec![store.clone()],
        ..Locations::default()
    });
    // a third tag pulled since the scan uses blob 3 as well
    manifest(&store, "registry.ollama.ai/library/llama3/q8", &[4, 3]);
    let id = by_name(&r, "llama3:latest").id.clone();
    let p = prepare(&r, &[id]);
    let own = ollama::blob_path(&store, &digest(3));
    assert!(p.plan.items.iter().all(|i| i.path != own));
}

#[test]
fn the_last_check_refuses_blobs_still_named_and_running_owners() {
    let dir = tempfile::tempdir().expect("tmp");
    let store = ollama_store(dir.path());
    let blob = ollama::blob_path(&store, &digest(0));
    let mut item = PlanItem::manual(blob, false, 1, 1, 0);
    item.rule_id = Some(OLLAMA_BLOB.to_owned());
    let refused = check_before_delete(&item, &[]).expect_err("still named");
    assert_eq!(refused.code, "model-shared");
    fs::remove_dir_all(store.join("manifests")).expect("rm");
    assert!(check_before_delete(&item, &[]).is_ok());
    item.requires_closed = vec!["ollama app.exe".into()];
    let up = check_before_delete(&item, &["ollama app.exe".into()]).expect_err("running");
    assert_eq!(up.code, "app-running");
}

#[test]
fn running_owner_is_reported_by_the_scan() {
    let dir = tempfile::tempdir().expect("tmp");
    let store = ollama_store(dir.path());
    let loc = Locations {
        ollama: vec![store],
        ..Locations::default()
    };
    let r = scan(
        &loc,
        &Options::default(),
        &gate(),
        &["ollama.exe".into()],
        None,
    );
    assert!(r.models.iter().all(|m| m.running == ["ollama.exe"]));
}

#[test]
fn lm_studio_whisper_and_torch_entries() {
    let dir = tempfile::tempdir().expect("tmp");
    let lm = dir.path().join("lm");
    write(&lm.join("lmstudio-community/Qwen-GGUF/qwen-q4.gguf"), 5_000);
    write(&lm.join("lmstudio-community/Qwen-GGUF/README.md"), 50);
    let whisper = dir.path().join("whisper");
    write(&whisper.join("large-v3.pt"), 3_000);
    write(&whisper.join("notes.txt"), 3_000);
    let torch = dir.path().join("checkpoints");
    write(&torch.join("resnet50-0676ba61.pth"), 2_000);
    let r = scan_only(&Locations {
        lmstudio: vec![lm],
        whisper: vec![whisper],
        torch: vec![torch],
        ..Locations::default()
    });
    let qwen = by_name(&r, "lmstudio-community/Qwen-GGUF");
    assert_eq!(qwen.files, 2);
    assert_eq!(qwen.owners, ["LM Studio.exe"]);
    assert_eq!(by_name(&r, "large-v3").source, Source::Whisper);
    assert_eq!(by_name(&r, "resnet50-0676ba61.pth").source, Source::Torch);
    assert_eq!(r.models.len(), 3, "{:?}", names(&r));
    let ids: Vec<String> = r.models.iter().map(|m| m.id.clone()).collect();
    let p = prepare(&r, &ids);
    assert_eq!(p.plan.items.len(), 3);
    let whisper_item = p
        .plan
        .items
        .iter()
        .find(|i| i.rule_id.as_deref() == Some("model:whisper"))
        .expect("whisper");
    assert!(!whisper_item.is_dir);
    assert_eq!(whisper_item.size, 3_000, "logical size for the gate");
}

#[test]
fn loose_files_need_size_and_a_model_signal() {
    let dir = tempfile::tempdir().expect("tmp");
    let root = dir.path().join("Downloads");
    write(&root.join("mistral-7b.Q4_K_M.gguf"), 5_000);
    write(&root.join("tiny.gguf"), 500);
    write(&root.join("firmware.bin"), 5_000);
    write(&root.join("bert/pytorch_model.bin"), 5_000);
    write(&root.join("bert/config.json"), 10);
    write(&root.join("my-models/detector.onnx"), 5_000);
    write(&root.join("node_modules/pkg/w.gguf"), 5_000);
    write(&root.join(".hidden/w.safetensors"), 5_000);
    // a store configured inside Downloads is listed as a store, not as loose files
    let ollama = root.join("ollama-models");
    write(&ollama.join("blobs/x.gguf"), 5_000);
    let r = scan_only(&Locations {
        loose: vec![root],
        ollama: vec![ollama],
        ..Locations::default()
    });
    let mut got = names(&r);
    got.sort();
    assert_eq!(
        got,
        [
            "detector.onnx",
            "mistral-7b.Q4_K_M.gguf",
            "pytorch_model.bin"
        ]
    );
    assert!(r.models.iter().all(|m| m.source == Source::File));
}

#[test]
fn blocked_models_are_never_planned() {
    let dir = tempfile::tempdir().expect("tmp");
    let hub = dir.path().join("hub");
    write(&hub.join("models--a--b/snapshots/r/w.safetensors"), 100);
    let mut r = scan_only(&Locations {
        hf: vec![hub],
        ..Locations::default()
    });
    r.models[0].blocked = Some("contains-history".into());
    let id = r.models[0].id.clone();
    let p = prepare(&r, std::slice::from_ref(&id));
    assert!(p.plan.items.is_empty());
    assert_eq!(p.refused, [id]);
    assert!(
        prepare(&r, &[]).plan.items.is_empty(),
        "nothing pre-selected"
    );
}

#[test]
fn the_gate_blocks_protected_locations() {
    let dir = tempfile::tempdir().expect("tmp");
    let home = dir.path().to_string_lossy().replace('\\', "/");
    let hub = dir.path().join(".claude/projects");
    write(&hub.join("models--x--y/snapshots/r/w.bin"), 100);
    let gate = SafetyGate::new(&move |v: &str| (v == "HOME").then(|| home.clone()));
    let r = scan(
        &Locations {
            hf: vec![hub],
            ..Locations::default()
        },
        &Options::default(),
        &gate,
        &[],
        None,
    );
    assert_eq!(r.models[0].blocked.as_deref(), Some("protected"));
    assert_eq!(r.total_bytes, 0);
}

#[test]
fn detect_honours_environment_variables() {
    let dir = tempfile::tempdir().expect("tmp");
    let hf = dir.path().join("hfhome");
    fs::create_dir_all(hf.join("hub")).expect("mkdir");
    let om = dir.path().join("om");
    fs::create_dir_all(&om).expect("mkdir");
    let home = dir.path().join("home");
    fs::create_dir_all(home.join(".cache/whisper")).expect("mkdir");
    let (h, hf2, om2) = (
        home.to_string_lossy().into_owned(),
        hf.to_string_lossy().into_owned(),
        om.to_string_lossy().into_owned(),
    );
    let loc = Locations::detect(
        &move |v: &str| (v == "HOME").then(|| h.clone()),
        &move |k: &str| match k {
            "HF_HOME" => Some(hf2.clone()),
            "OLLAMA_MODELS" => Some(om2.clone()),
            _ => None,
        },
    );
    assert_eq!(loc.hf, [hf.join("hub")]);
    assert_eq!(loc.ollama, [om]);
    assert_eq!(loc.whisper, [home.join(".cache").join("whisper")]);
    assert!(loc.lmstudio.is_empty(), "missing folders are left out");
}

#[test]
fn hf_names() {
    assert_eq!(
        hf_name("models--openai--whisper-large-v3"),
        Some(("openai/whisper-large-v3".into(), Kind::Model))
    );
    assert_eq!(hf_name("models--gpt2"), Some(("gpt2".into(), Kind::Model)));
    assert_eq!(hf_name(".locks"), None);
    assert_eq!(hf_name("other--x"), None);
}
