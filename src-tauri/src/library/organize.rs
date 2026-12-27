//! Post-download auto-organize: move/copy a scene (and sidecars) into a
//! naming-template path under the library root (R19).
//! Manual Files UI apply uses [`apply_naming_to_scene`] (always Move, R26).

use crate::db::Database;
use crate::downloads::naming::{
    render_naming_template, resolve_naming_template, resolve_organize_template,
    resolve_under_library,
};
use crate::error::{AppError, AppResult};
use crate::library::thumbnail::{lq_path_for_thumb, storyboard_path_for_video};
use crate::models::{AppSettings, AutoOrganizeMode, Scene};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct OrganizeResult {
    pub moved: bool,
    pub path: String,
}

/// Organize one scene when `auto_organize_enabled`. No-ops when already at
/// the rendered destination. Failures leave the import intact for the caller.
pub fn organize_scene_files(
    db: &Database,
    scene_id: &str,
    library_path: &str,
    settings: &AppSettings,
    title_override: Option<&str>,
    site_id: Option<&str>,
) -> AppResult<OrganizeResult> {
    if !settings.auto_organize_enabled {
        let scene = db.get_scene(scene_id)?;
        let path = scene.path.unwrap_or_default();
        return Ok(OrganizeResult { moved: false, path });
    }

    let template = resolve_organize_template(settings, site_id);
    relocate_scene_to_template(
        db,
        scene_id,
        library_path,
        template,
        title_override,
        settings.auto_organize_mode,
    )
}

/// Manual Files UI: always Move into the naming template (ignores auto-organize gate).
pub fn apply_naming_to_scene(
    db: &Database,
    scene_id: &str,
    library_path: &str,
    settings: &AppSettings,
    template_override: Option<&str>,
) -> AppResult<OrganizeResult> {
    let template = template_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| resolve_naming_template(settings, None));
    relocate_scene_to_template(
        db,
        scene_id,
        library_path,
        template,
        None,
        AutoOrganizeMode::Move,
    )
}

fn relocate_scene_to_template(
    db: &Database,
    scene_id: &str,
    library_path: &str,
    template: &str,
    title_override: Option<&str>,
    mode: AutoOrganizeMode,
) -> AppResult<OrganizeResult> {
    let scene = db.get_scene(scene_id)?;
    let Some(src_path_str) = scene.path.as_deref().filter(|p| !p.trim().is_empty()) else {
        return Err(AppError::Other("scene has no file path".into()));
    };
    let src = PathBuf::from(src_path_str);
    if !src.is_file() {
        return Err(AppError::NotFound(format!(
            "scene file missing: {}",
            src.display()
        )));
    }

    let relative = render_naming_template(template, &scene, title_override);
    let library_root = Path::new(library_path);
    let dest = resolve_under_library(library_root, &relative).ok_or_else(|| {
        AppError::InvalidInput(format!("organize path escapes library root: {relative}"))
    })?;

    // Idempotent: already organized.
    if paths_same_file(&src, &dest) {
        return Ok(OrganizeResult {
            moved: false,
            path: src_path_str.to_string(),
        });
    }

    if dest.exists() {
        return Err(AppError::InvalidInput(format!(
            "organize destination already exists: {}",
            dest.display()
        )));
    }

    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }

    match mode {
        AutoOrganizeMode::Move => relocate_file(&src, &dest)?,
        AutoOrganizeMode::Copy => {
            fs::copy(&src, &dest)?;
        }
    }

    let new_thumb = relocate_sidecars(&src, &dest, &scene, mode)?;

    let dest_str = dest.to_string_lossy().to_string();
    db.update_scene_path(scene_id, &dest_str, new_thumb.as_deref())?;

    Ok(OrganizeResult {
        moved: true,
        path: dest_str,
    })
}

fn paths_same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn relocate_file(src: &Path, dest: &Path) -> AppResult<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::rename(src, dest).is_ok() {
        return Ok(());
    }
    // Cross-volume fallback.
    let src_len = fs::metadata(src)?.len();
    fs::copy(src, dest)?;
    let dest_len = fs::metadata(dest)?.len();
    if dest_len != src_len {
        let _ = fs::remove_file(dest);
        return Err(AppError::Other(format!(
            "organize copy incomplete: {} -> {}",
            src.display(),
            dest.display()
        )));
    }
    fs::remove_file(src)?;
    Ok(())
}

fn relocate_sidecars(
    src_video: &Path,
    dest_video: &Path,
    scene: &Scene,
    mode: AutoOrganizeMode,
) -> AppResult<Option<String>> {
    let mut new_thumb: Option<String> = None;

    // Primary thumb: prefer DB path, else stem.jpg next to source.
    let thumb_src = scene
        .thumb
        .as_deref()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            let p = src_video.with_extension("jpg");
            p.is_file().then_some(p)
        });

    if let Some(thumb_src) = thumb_src {
        let thumb_dest = dest_video.with_extension("jpg");
        if !paths_same_file(&thumb_src, &thumb_dest) {
            if thumb_dest.exists() && mode == AutoOrganizeMode::Move {
                // Leave existing dest thumb alone; still try LQ/storyboard.
            } else if !thumb_dest.exists() {
                match mode {
                    AutoOrganizeMode::Move => relocate_file(&thumb_src, &thumb_dest)?,
                    AutoOrganizeMode::Copy => {
                        fs::copy(&thumb_src, &thumb_dest)?;
                    }
                }
            }
        }
        if thumb_dest.is_file() {
            new_thumb = Some(thumb_dest.to_string_lossy().to_string());
        }

        // LQ sidecar follows the (possibly new) thumb stem.
        let lq_src = lq_path_for_thumb(&thumb_src);
        let lq_dest = lq_path_for_thumb(&thumb_dest);
        relocate_optional_sidecar(&lq_src, &lq_dest, mode)?;
    }

    let board_src = storyboard_path_for_video(src_video);
    let board_dest = storyboard_path_for_video(dest_video);
    relocate_optional_sidecar(&board_src, &board_dest, mode)?;

    crate::library::subtitles::relocate_sidecars(
        src_video,
        dest_video,
        mode == AutoOrganizeMode::Copy,
    )?;

    Ok(new_thumb)
}

fn relocate_optional_sidecar(src: &Path, dest: &Path, mode: AutoOrganizeMode) -> AppResult<()> {
    if !src.is_file() || paths_same_file(src, dest) || dest.exists() {
        return Ok(());
    }
    match mode {
        AutoOrganizeMode::Move => relocate_file(src, dest),
        AutoOrganizeMode::Copy => {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(src, dest)?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AppSettings;
    use tempfile::tempdir;

    fn seed_scene(db: &Database, lib: &Path, name: &str) -> (String, PathBuf) {
        let video = lib.join(name);
        fs::write(&video, b"video-bytes").unwrap();
        let thumb = video.with_extension("jpg");
        fs::write(&thumb, b"jpg").unwrap();
        let lq = lq_path_for_thumb(&thumb);
        fs::write(&lq, b"lq").unwrap();
        let board = storyboard_path_for_video(&video);
        fs::write(&board, b"board").unwrap();

        let id = db
            .insert_scene(
                "My Clip",
                Some(video.to_str().unwrap()),
                Some("https://example.com/v/1"),
                &["Jane".into()],
                &[],
                Some(thumb.to_str().unwrap()),
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap();
        (id, video)
    }

    #[test]
    fn move_relocates_video_and_sidecars() {
        let dir = tempdir().unwrap();
        let lib = dir.path().join("library");
        fs::create_dir_all(&lib).unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let (id, src) = seed_scene(&db, &lib, "clip.mp4");

        let mut settings = AppSettings::default();
        settings.auto_organize_enabled = true;
        settings.auto_organize_mode = AutoOrganizeMode::Move;
        settings.naming_template = "{performer}/{title}.{ext}".into();
        settings.library_path = lib.to_string_lossy().to_string();

        let result = organize_scene_files(
            &db,
            &id,
            lib.to_str().unwrap(),
            &settings,
            Some("My Clip"),
            None,
        )
        .unwrap();
        assert!(result.moved);
        assert!(!src.exists());
        let dest = PathBuf::from(&result.path);
        assert!(dest.is_file());
        assert!(dest.with_extension("jpg").is_file());
        assert!(lq_path_for_thumb(&dest.with_extension("jpg")).is_file());
        assert!(storyboard_path_for_video(&dest).is_file());

        let scene = db.get_scene(&id).unwrap();
        assert_eq!(scene.path.as_deref(), Some(result.path.as_str()));
    }

    #[test]
    fn copy_keeps_source() {
        let dir = tempdir().unwrap();
        let lib = dir.path().join("library");
        fs::create_dir_all(&lib).unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let (id, src) = seed_scene(&db, &lib, "clip.mp4");

        let mut settings = AppSettings::default();
        settings.auto_organize_enabled = true;
        settings.auto_organize_mode = AutoOrganizeMode::Copy;
        settings.naming_template = "{performer}/{title}.{ext}".into();

        let result = organize_scene_files(
            &db,
            &id,
            lib.to_str().unwrap(),
            &settings,
            Some("My Clip"),
            None,
        )
        .unwrap();
        assert!(result.moved);
        assert!(src.is_file());
        assert!(PathBuf::from(&result.path).is_file());
    }

    #[test]
    fn disabled_is_noop() {
        let dir = tempdir().unwrap();
        let lib = dir.path().join("library");
        fs::create_dir_all(&lib).unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let (id, src) = seed_scene(&db, &lib, "clip.mp4");
        let settings = AppSettings::default();
        let result =
            organize_scene_files(&db, &id, lib.to_str().unwrap(), &settings, None, None).unwrap();
        assert!(!result.moved);
        assert!(src.is_file());
    }

    #[test]
    fn apply_naming_moves_when_auto_organize_off() {
        let dir = tempdir().unwrap();
        let lib = dir.path().join("library");
        fs::create_dir_all(&lib).unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let (id, src) = seed_scene(&db, &lib, "clip.mp4");

        let mut settings = AppSettings::default();
        settings.auto_organize_enabled = false;
        settings.naming_template = "{performer}/{title}.{ext}".into();

        let result =
            apply_naming_to_scene(&db, &id, lib.to_str().unwrap(), &settings, None).unwrap();
        assert!(result.moved);
        assert!(!src.is_file());
        assert!(PathBuf::from(&result.path).is_file());
        let scene = db.get_scene(&id).unwrap();
        assert_eq!(scene.path.as_deref(), Some(result.path.as_str()));
    }

    #[test]
    fn site_override_used_when_auto_template_empty() {
        let dir = tempdir().unwrap();
        let lib = dir.path().join("library");
        fs::create_dir_all(&lib).unwrap();
        let db = Database::new(dir.path().to_path_buf()).unwrap();
        let (id, _src) = seed_scene(&db, &lib, "clip.mp4");

        let mut settings = AppSettings::default();
        settings.auto_organize_enabled = true;
        settings.auto_organize_mode = AutoOrganizeMode::Move;
        settings.naming_template = "{title}.{ext}".into();
        settings
            .naming_template_overrides
            .insert("pornhub".into(), "{site}/{title}.{ext}".into());
        settings.library_path = lib.to_string_lossy().to_string();

        let result = organize_scene_files(
            &db,
            &id,
            lib.to_str().unwrap(),
            &settings,
            Some("My Clip"),
            Some("pornhub"),
        )
        .unwrap();
        assert!(result.moved);
        let dest = PathBuf::from(&result.path);
        // Canonicalize both sides: on Windows the organizer returns a verbatim
        // path, which strip_prefix cannot match against the plain temp-dir path.
        let dest_canonical = dest.canonicalize().unwrap();
        let lib_canonical = lib.canonicalize().unwrap();
        let rel = dest_canonical.strip_prefix(&lib_canonical).unwrap();
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        assert!(
            rel_str.contains('/'),
            "site override should nest under {{site}}: {rel_str}"
        );
    }
}
