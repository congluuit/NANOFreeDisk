//! Ollama's model store: `manifests/<registry>/<namespace>/<model>/<tag>` are small
//! JSON files naming a config blob and layer blobs by digest; the blobs live once in
//! `blobs/sha256-<hex>` and are shared by every model that uses them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use nfd_platform::fsinfo::{self, FileInfo, LinkKind};
use serde::Deserialize;

/// Largest manifest read (real ones are a few KB).
const MAX_MANIFEST: u64 = 1 << 20;
/// Folder levels below `manifests` searched (registry, namespace, model, tag and
/// one spare for registries with deeper names).
const MAX_DEPTH: usize = 6;
/// Manifest files read per store at most.
const MAX_MANIFESTS: usize = 5_000;

#[derive(Deserialize)]
struct Layer {
    digest: String,
}

#[derive(Deserialize)]
struct Raw {
    config: Option<Layer>,
    #[serde(default)]
    layers: Vec<Layer>,
}

/// One `model:tag` of the store.
#[derive(Debug, Clone)]
pub struct Manifest {
    pub path: PathBuf,
    pub name: String,
    /// Valid digests (`sha256:<64 hex>`), config first, without repeats.
    pub digests: Vec<String>,
    pub info: FileInfo,
}

/// `sha256:` and 64 lower-case hex digits: anything else could name a path outside
/// `blobs` and is ignored.
#[must_use]
pub fn valid_digest(digest: &str) -> bool {
    digest.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// Where the blob of `digest` lives in the store `models`.
#[must_use]
pub fn blob_path(models: &Path, digest: &str) -> PathBuf {
    models.join("blobs").join(digest.replacen(':', "-", 1))
}

/// The digest a blob file stands for (`sha256-<hex>` → `sha256:<hex>`).
#[must_use]
pub fn digest_of(blob: &Path) -> Option<String> {
    let name = blob.file_name()?.to_str()?;
    let digest = name.replacen('-', ":", 1);
    valid_digest(&digest).then_some(digest)
}

/// The name `ollama list` shows for a manifest `rel`ative to `manifests`.
fn display_name(rel: &[String]) -> String {
    let n = rel.len();
    if n < 3 {
        return rel.join("/");
    }
    let (prefix, model, tag) = (&rel[..n - 2], &rel[n - 2], &rel[n - 1]);
    let prefix: Vec<&str> = match prefix {
        [registry, ns] if registry == "registry.ollama.ai" && ns == "library" => Vec::new(),
        [registry, rest @ ..] if registry == "registry.ollama.ai" => {
            rest.iter().map(String::as_str).collect()
        }
        _ => prefix.iter().map(String::as_str).collect(),
    };
    if prefix.is_empty() {
        format!("{model}:{tag}")
    } else {
        format!("{}/{model}:{tag}", prefix.join("/"))
    }
}

fn read(path: &Path, info: &FileInfo) -> Option<Vec<String>> {
    if info.logical > MAX_MANIFEST {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let raw: Raw = serde_json::from_slice(&bytes).ok()?;
    let mut out: Vec<String> = Vec::new();
    for l in raw.config.into_iter().chain(raw.layers) {
        if valid_digest(&l.digest) && !out.contains(&l.digest) {
            out.push(l.digest);
        }
    }
    Some(out)
}

/// Every readable manifest of the store `models` (links are not followed; files
/// that are not manifests are left out).
#[must_use]
pub fn manifests(models: &Path) -> Vec<Manifest> {
    let mut out = Vec::new();
    let mut stack = vec![(models.join("manifests"), Vec::<String>::new())];
    while let Some((dir, rel)) = stack.pop() {
        let Ok(items) = fsinfo::read_dir(&dir, false) else {
            continue;
        };
        for item in items {
            let Ok(info) = item.info else { continue };
            if info.link != LinkKind::None {
                continue;
            }
            let name = item.name.to_string_lossy().into_owned();
            let mut child_rel = rel.clone();
            child_rel.push(name.clone());
            let path = dir.join(&name);
            if info.is_dir {
                if child_rel.len() < MAX_DEPTH {
                    stack.push((path, child_rel));
                }
            } else if let Some(digests) = read(&path, &info) {
                out.push(Manifest {
                    name: display_name(&child_rel),
                    path,
                    digests,
                    info,
                });
                if out.len() >= MAX_MANIFESTS {
                    return out;
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Digests referenced by the manifests of `models` on disk right now, leaving out
/// the manifests in `except`.
#[must_use]
pub fn referenced(models: &Path, except: &[PathBuf]) -> HashSet<String> {
    let except: Vec<String> = except
        .iter()
        .map(|p| crate::norm(&p.to_string_lossy()))
        .collect();
    manifests(models)
        .into_iter()
        .filter(|m| !except.contains(&crate::norm(&m.path.to_string_lossy())))
        .flat_map(|m| m.digests)
        .collect()
}

/// Metadata of the blob of `digest`, when it is a plain file.
#[must_use]
pub fn blob_info(models: &Path, digest: &str) -> Option<(PathBuf, FileInfo)> {
    let path = blob_path(models, digest);
    let info = fsinfo::file_info(&path).ok()?;
    (info.link == LinkKind::None && !info.is_dir).then_some((path, info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_and_names() {
        let hex = "a".repeat(64);
        assert!(valid_digest(&format!("sha256:{hex}")));
        assert!(!valid_digest("sha256:../../x"));
        assert!(!valid_digest(&format!("sha256:{}", "A".repeat(64))));
        assert_eq!(
            digest_of(Path::new(&format!("sha256-{hex}"))),
            Some(format!("sha256:{hex}"))
        );
        let rel = |s: &str| s.split('/').map(str::to_owned).collect::<Vec<_>>();
        assert_eq!(
            display_name(&rel("registry.ollama.ai/library/llama3/latest")),
            "llama3:latest"
        );
        assert_eq!(
            display_name(&rel("registry.ollama.ai/someone/tiny/q4")),
            "someone/tiny:q4"
        );
        assert_eq!(
            display_name(&rel("hf.co/org/repo-GGUF/Q4_K_M")),
            "hf.co/org/repo-GGUF:Q4_K_M"
        );
    }
}
