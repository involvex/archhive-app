//! Trash folder helpers for soft-deleted scenes (R39).

use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const RETENTION_DAYS: i64 = 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashManifest {
    pub scene_id: String,
    pub deleted_at: String,
    pub files: Vec<TrashFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashFile {
    pub original: String,
    pub stored: String,
}

pub fn trash_dir(data_dir: &Path, scene_id: &str) -> PathBuf {
    data_dir.join("trash").join(scene_id)
}

fn sidecar_candidates(video: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(parent) = video.parent() {
        let stem = video
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("video");
        for name in [
            format!("{stem}.jpg"),
            format!("{stem}.lq.jpg"),
            format!("{stem}.storyboard.jpg"),
            format!("{stem}.low.mp4"),
        ] {
            out.push(parent.join(name));
        }
        if let Ok(entries) = std::fs::read_dir(parent) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    continue;
                };
                let lower = name.to_ascii_lowercase();
                if name.starts_with(stem) && (lower.ends_with(".vtt") || lower.ends_with(".srt")) {
                    out.push(entry.path());
                }
            }
        }
    }
    out
}

/// Move the video and known sidecars into `{data_dir}/trash/{id}/`.
pub fn stash_scene_files(
    data_dir: &Path,
    scene_id: &str,
    video: Option<&Path>,
    deleted_at: &str,
) -> AppResult<TrashManifest> {
    let dir = trash_dir(data_dir, scene_id);
    std::fs::create_dir_all(&dir)?;
    let mut files = Vec::new();
    if let Some(video) = video {
        let mut candidates = vec![video.to_path_buf()];
        candidates.extend(sidecar_candidates(video));
        for src in candidates {
            if !src.is_file() {
                continue;
            }
            let name = src.file_name().and_then(|n| n.to_str()).unwrap_or("file");
            let dest = dir.join(name);
            std::fs::rename(&src, &dest).or_else(|_| {
                std::fs::copy(&src, &dest)?;
                std::fs::remove_file(&src)
            })?;
            files.push(TrashFile {
                original: src.to_string_lossy().into_owned(),
                stored: dest.to_string_lossy().into_owned(),
            });
        }
    }
    let manifest = TrashManifest {
        scene_id: scene_id.to_string(),
        deleted_at: deleted_at.to_string(),
        files,
    };
    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| AppError::Other(format!("trash manifest: {e}")))?;
    std::fs::write(dir.join("manifest.json"), json)?;
    Ok(manifest)
}

/// Move stashed files back to their original paths.
pub fn restore_scene_files(data_dir: &Path, scene_id: &str) -> AppResult<()> {
    let dir = trash_dir(data_dir, scene_id);
    let manifest_path = dir.join("manifest.json");
    if !manifest_path.is_file() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(&manifest_path)?;
    let manifest: TrashManifest =
        serde_json::from_str(&raw).map_err(|e| AppError::Other(format!("trash manifest: {e}")))?;
    for file in manifest.files {
        let stored = PathBuf::from(&file.stored);
        let original = PathBuf::from(&file.original);
        if !stored.is_file() {
            continue;
        }
        if let Some(parent) = original.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&stored, &original).or_else(|_| {
            std::fs::copy(&stored, &original)?;
            std::fs::remove_file(&stored)
        })?;
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

pub fn purge_trash_dir(data_dir: &Path, scene_id: &str) {
    let _ = std::fs::remove_dir_all(trash_dir(data_dir, scene_id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn stash_and_restore_roundtrip() {
        let tmp = tempdir().unwrap();
        let lib = tmp.path().join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        let video = lib.join("clip.mp4");
        let thumb = lib.join("clip.jpg");
        let subs = lib.join("clip.en.vtt");
        std::fs::write(&video, b"video").unwrap();
        std::fs::write(&thumb, b"thumb").unwrap();
        std::fs::write(&subs, b"subs").unwrap();

        stash_scene_files(tmp.path(), "s1", Some(&video), "2026-01-01T00:00:00Z").unwrap();
        assert!(!video.exists());
        assert!(!thumb.exists());
        assert!(!subs.exists());

        restore_scene_files(tmp.path(), "s1").unwrap();
        assert_eq!(std::fs::read(&video).unwrap(), b"video");
        assert_eq!(std::fs::read(&thumb).unwrap(), b"thumb");
        assert_eq!(std::fs::read(&subs).unwrap(), b"subs");
    }
}
