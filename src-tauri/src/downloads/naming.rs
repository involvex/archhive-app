//! ArcHive naming templates (`{performer}/{title}.{ext}`) ↔ yt-dlp `-o` and
//! scene-based path rendering for post-download organize (R19 / R22).

use crate::models::{AppSettings, Scene};
use std::path::{Component, Path, PathBuf};

/// Pick the effective naming template for a site/adapter.
///
/// Precedence for downloads: non-empty `naming_template_overrides[site_id]` →
/// global `naming_template`. Blank override values are ignored.
pub fn resolve_naming_template<'a>(settings: &'a AppSettings, site_id: Option<&str>) -> &'a str {
    if let Some(id) = site_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(over) = settings.naming_template_overrides.get(id) {
            let trimmed = over.trim();
            if !trimmed.is_empty() {
                return trimmed;
            }
        }
    }
    settings.naming_template.as_str()
}

/// Template used by post-download organize: explicit auto-organize template,
/// else the site override, else the global naming template.
pub fn resolve_organize_template<'a>(settings: &'a AppSettings, site_id: Option<&str>) -> &'a str {
    if let Some(t) = settings
        .auto_organize_template
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return t;
    }
    resolve_naming_template(settings, site_id)
}

/// Convert ArcHive naming templates to yt-dlp `-o` templates.
///
/// Settings use placeholders like `{performer}/{title}.{ext}`. yt-dlp expects
/// `%(uploader)s/%(title)s.%(ext)s`. Without conversion, files are written to a
/// literal path named `{performer}/{title}.{ext}`.
pub fn to_ytdlp_output_template(template: &str) -> String {
    let trimmed = template.trim();
    if trimmed.is_empty() {
        return "%(uploader)s/%(title)s.%(ext)s".to_string();
    }
    // Already a yt-dlp template.
    if trimmed.contains("%(") {
        return trimmed.to_string();
    }

    let mut out = trimmed.to_string();
    let replacements = [
        ("{performer}", "%(uploader)s"),
        ("{channel}", "%(uploader)s"),
        ("{uploader}", "%(uploader)s"),
        ("{title}", "%(title)s"),
        ("{ext}", "%(ext)s"),
        ("{id}", "%(id)s"),
        ("{site}", "%(extractor)s"),
        ("{extractor}", "%(extractor)s"),
        ("{date}", "%(upload_date)s"),
    ];
    for (from, to) in replacements {
        out = out.replace(from, to);
    }
    // Common brace variants users might type.
    out = out.replace("{Performer}", "%(uploader)s");
    out = out.replace("{Title}", "%(title)s");
    out = out.replace("{Ext}", "%(ext)s");

    if !out.contains("%(") {
        // Unknown brace template — fall back to a safe default rather than
        // writing a literal `{foo}` path again.
        return "%(uploader)s/%(title)s.%(ext)s".to_string();
    }
    out
}

/// Sanitize one path segment for cross-platform filenames.
pub fn sanitize_path_segment(raw: &str) -> String {
    let safe: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = safe.trim().trim_matches('.').replace(' ', "_");
    let collapsed: String = safe.chars().fold(String::new(), |mut acc, c| {
        if c == '_' && acc.ends_with('_') {
            return acc;
        }
        acc.push(c);
        acc
    });
    let collapsed = collapsed.trim_matches('_').to_string();
    if collapsed.is_empty() {
        "untitled".to_string()
    } else {
        collapsed
    }
}

fn performer_value(scene: &Scene) -> String {
    scene
        .performers
        .first()
        .map(|s| s.as_str())
        .or_else(|| scene.channel.as_deref())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Unknown")
        .to_string()
}

fn site_from_url(url: Option<&str>) -> String {
    let Some(raw) = url.map(str::trim).filter(|s| !s.is_empty()) else {
        return "unknown".to_string();
    };
    // Best-effort host without pulling in url crate.
    let without_scheme = raw.split_once("://").map(|(_, rest)| rest).unwrap_or(raw);
    let host = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() {
        "unknown".to_string()
    } else {
        // Drop port.
        host.split(':').next().unwrap_or(host).to_string()
    }
}

fn ext_from_path(path: Option<&str>) -> String {
    path.and_then(|p| Path::new(p).extension())
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| "mp4".to_string())
}

/// Fill `{token}` placeholders from a scene. Optional `title_override` wins over
/// `scene.title` (e.g. download plan title when the DB title is still the stem).
pub fn render_naming_template(
    template: &str,
    scene: &Scene,
    title_override: Option<&str>,
) -> String {
    let trimmed = template.trim();
    let source = if trimmed.is_empty() {
        "{performer}/{title}.{ext}"
    } else {
        trimmed
    };

    let title = title_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(scene.title.as_str());
    let performer = performer_value(scene);
    let ext = ext_from_path(scene.path.as_deref());
    let site = site_from_url(scene.source_url.as_deref());
    let date = scene
        .date
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("undated");

    let mut out = source.to_string();
    let replacements = [
        ("{performer}", performer.as_str()),
        ("{Performer}", performer.as_str()),
        ("{channel}", performer.as_str()),
        ("{uploader}", performer.as_str()),
        ("{title}", title),
        ("{Title}", title),
        ("{ext}", ext.as_str()),
        ("{Ext}", ext.as_str()),
        ("{id}", scene.id.as_str()),
        ("{site}", site.as_str()),
        ("{extractor}", site.as_str()),
        ("{date}", date),
    ];
    for (from, to) in replacements {
        out = out.replace(from, &sanitize_path_segment(to));
    }

    // Strip any remaining unknown `{token}` braces to avoid literal path junk.
    while let Some(start) = out.find('{') {
        let Some(end_rel) = out[start..].find('}') else {
            break;
        };
        let end = start + end_rel;
        out.replace_range(start..=end, "unknown");
    }

    // Normalize separators and drop empty / `.` / `..` segments.
    let normalized = out.replace('\\', "/");
    let parts: Vec<String> = normalized
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .map(|s| sanitize_path_segment(s))
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        format!("{}.{}", sanitize_path_segment(title), ext)
    } else {
        parts.join("/")
    }
}

/// Resolve a rendered relative template under `library_root`, rejecting escapes.
pub fn resolve_under_library(library_root: &Path, relative: &str) -> Option<PathBuf> {
    let root = library_root
        .canonicalize()
        .ok()
        .unwrap_or_else(|| library_root.to_path_buf());
    let mut dest = root.clone();
    for part in Path::new(relative).components() {
        match part {
            Component::Normal(os) => dest.push(os),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    // Soft check before create: after canonicalize of parent we re-check.
    let dest_str = dest.to_string_lossy();
    let root_str = root.to_string_lossy();
    if !dest_str.starts_with(root_str.as_ref()) {
        // On Windows, compare case-insensitively for drive letters.
        #[cfg(windows)]
        {
            if !dest_str
                .to_ascii_lowercase()
                .starts_with(&root_str.to_ascii_lowercase())
            {
                return None;
            }
        }
        #[cfg(not(windows))]
        {
            return None;
        }
    }
    Some(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene_with(title: &str, performers: &[&str], path: &str) -> Scene {
        Scene {
            id: "sid-1".into(),
            title: title.into(),
            path: Some(path.into()),
            duration: None,
            thumb: None,
            source_url: Some("https://www.pornhub.com/view_video.php?viewkey=x".into()),
            studio_id: None,
            studio_name: None,
            date: Some("2026-12-04".into()),
            rating: None,
            performers: performers.iter().map(|s| (*s).to_string()).collect(),
            tags: vec![],
            channel: None,
            phash: None,
            oshash: None,
            file_size: None,
            notes: None,
            width: None,
            height: None,
            stash_id: None,
            stashdb_updated_at: None,
            content_rating: crate::models::ContentRating::Nsfw,
        }
    }

    #[test]
    fn converts_default_archhive_template() {
        assert_eq!(
            to_ytdlp_output_template("{performer}/{title}.{ext}"),
            "%(uploader)s/%(title)s.%(ext)s"
        );
    }

    #[test]
    fn leaves_ytdlp_template_alone() {
        let t = "%(uploader)s/%(title)s [%(id)s].%(ext)s";
        assert_eq!(to_ytdlp_output_template(t), t);
    }

    #[test]
    fn empty_falls_back() {
        assert_eq!(
            to_ytdlp_output_template("  "),
            "%(uploader)s/%(title)s.%(ext)s"
        );
    }

    #[test]
    fn render_default_with_performer() {
        let scene = scene_with("My Title!", &["Jane"], r"C:\lib\clip.mp4");
        assert_eq!(
            render_naming_template("{performer}/{title}.{ext}", &scene, None),
            "Jane/My_Title.mp4"
        );
    }

    #[test]
    fn render_unknown_performer_and_override_title() {
        let scene = scene_with("stem", &[], r"/lib/a.mkv");
        assert_eq!(
            render_naming_template("{performer}/{title}.{ext}", &scene, Some("Plan Title")),
            "Unknown/Plan_Title.mkv"
        );
    }

    #[test]
    fn render_strips_unknown_tokens() {
        let scene = scene_with("t", &["A"], "/x.mp4");
        let out = render_naming_template("{performer}/{foo}/{title}.{ext}", &scene, None);
        assert_eq!(out, "A/unknown/t.mp4");
    }

    #[test]
    fn sanitize_collapses_spaces() {
        assert_eq!(sanitize_path_segment("  a  b!! "), "a_b");
    }

    #[test]
    fn resolve_naming_template_uses_site_override() {
        let mut settings = AppSettings::default();
        settings.naming_template = "{title}.{ext}".into();
        settings
            .naming_template_overrides
            .insert("pornhub".into(), "{site}/{title}.{ext}".into());
        settings
            .naming_template_overrides
            .insert("youtube".into(), "   ".into());

        assert_eq!(
            resolve_naming_template(&settings, Some("pornhub")),
            "{site}/{title}.{ext}"
        );
        assert_eq!(
            resolve_naming_template(&settings, Some("youtube")),
            "{title}.{ext}"
        );
        assert_eq!(
            resolve_naming_template(&settings, Some("xvideos")),
            "{title}.{ext}"
        );
        assert_eq!(resolve_naming_template(&settings, None), "{title}.{ext}");
    }

    #[test]
    fn resolve_organize_template_prefers_auto_organize() {
        let mut settings = AppSettings::default();
        settings.naming_template = "{title}.{ext}".into();
        settings
            .naming_template_overrides
            .insert("pornhub".into(), "{site}/{title}.{ext}".into());
        settings.auto_organize_template = Some("{performer}/{title}.{ext}".into());

        assert_eq!(
            resolve_organize_template(&settings, Some("pornhub")),
            "{performer}/{title}.{ext}"
        );

        settings.auto_organize_template = Some("  ".into());
        assert_eq!(
            resolve_organize_template(&settings, Some("pornhub")),
            "{site}/{title}.{ext}"
        );
    }
}
