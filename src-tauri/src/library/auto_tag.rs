use regex::Regex;

/// One performer row used for alias-aware suggestions / resolve (R20).
#[derive(Debug, Clone)]
pub struct PerformerAliasEntry {
    pub name: String,
    pub aliases: Vec<String>,
}

/// Normalize a name/alias for comparison: lowercased, `_`/`-`/`.` → space, collapsed.
pub fn normalize_alias_key(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for c in raw.chars() {
        let mapped = match c {
            '_' | '-' | '.' => ' ',
            other => other.to_ascii_lowercase(),
        };
        if mapped.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(mapped);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

/// Map a raw performer string to the catalog's canonical name when an alias/name matches.
pub fn resolve_performer_name(catalog: &[PerformerAliasEntry], raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let key = normalize_alias_key(trimmed);
    if key.is_empty() {
        return trimmed.to_string();
    }
    for entry in catalog {
        if normalize_alias_key(&entry.name) == key {
            return entry.name.clone();
        }
        for alias in &entry.aliases {
            if normalize_alias_key(alias) == key {
                return entry.name.clone();
            }
        }
    }
    trimmed.to_string()
}

/// Resolve a list of performer names through the alias catalog (deduped, order preserved).
pub fn resolve_performer_names(catalog: &[PerformerAliasEntry], names: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in names {
        let resolved = resolve_performer_name(catalog, raw);
        if resolved.is_empty() {
            continue;
        }
        if !out
            .iter()
            .any(|e: &String| e.eq_ignore_ascii_case(&resolved))
        {
            out.push(resolved);
        }
    }
    out
}

fn push_unique(out: &mut Vec<String>, existing: &[String], name: String) {
    if name.trim().is_empty() {
        return;
    }
    if existing.iter().any(|e| e.eq_ignore_ascii_case(&name))
        || out.iter().any(|e: &String| e.eq_ignore_ascii_case(&name))
    {
        return;
    }
    out.push(name);
}

fn catalog_match<'a>(catalog: &'a [PerformerAliasEntry], token: &str) -> Option<&'a str> {
    let key = normalize_alias_key(token);
    if key.len() < 2 {
        return None;
    }
    for entry in catalog {
        if normalize_alias_key(&entry.name) == key {
            return Some(entry.name.as_str());
        }
        for alias in &entry.aliases {
            if normalize_alias_key(alias) == key {
                return Some(entry.name.as_str());
            }
        }
    }
    None
}

pub fn apply_filename_rules(filename: &str, rules: &[String]) -> (Vec<String>, Vec<String>) {
    let mut performers = Vec::new();
    let mut tags = Vec::new();

    for rule in rules {
        if let Ok(re) = Regex::new(rule) {
            if let Some(caps) = re.captures(filename) {
                if let Some(p) = caps.name("performer") {
                    performers.push(p.as_str().to_string());
                }
                if let Some(t) = caps.name("tag") {
                    tags.push(t.as_str().to_string());
                }
            }
        }
    }

    if performers.is_empty() {
        if let Some((performer, _)) = filename.split_once('-') {
            let p = performer.trim().to_string();
            if !p.is_empty() && p.len() < 40 {
                performers.push(p);
            }
        }
    }

    (performers, tags)
}

/// Suggest tags (and optional performers) the user can confirm-to-apply.
/// Based on filename rules + title heuristics + alias catalog; never overwrites.
pub fn suggest_from_title_and_path(
    title: &str,
    path: Option<&str>,
    rules: &[String],
    existing_tags: &[String],
    existing_performers: &[String],
    catalog: &[PerformerAliasEntry],
) -> (Vec<String>, Vec<String>) {
    let stem = path
        .and_then(|p| std::path::Path::new(p).file_stem())
        .and_then(|s| s.to_str())
        .unwrap_or(title);
    let (fn_performers, fn_tags) = apply_filename_rules(stem, rules);

    let mut tags = Vec::new();
    for t in fn_tags {
        if !existing_tags.iter().any(|e| e.eq_ignore_ascii_case(&t))
            && !tags.iter().any(|e: &String| e.eq_ignore_ascii_case(&t))
        {
            tags.push(t);
        }
    }
    // Title tokens like `[tag]` or `#tag`.
    for part in title.split(|c: char| c.is_whitespace() || c == '_' || c == '.') {
        let cleaned = part.trim_matches(|c: char| {
            c == '#' || c == '[' || c == ']' || c == '(' || c == ')' || c == ','
        });
        if cleaned.len() < 3 || cleaned.len() > 32 {
            continue;
        }
        if !cleaned.chars().any(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        if cleaned.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if existing_tags
            .iter()
            .any(|e| e.eq_ignore_ascii_case(cleaned))
            || tags
                .iter()
                .any(|e: &String| e.eq_ignore_ascii_case(cleaned))
        {
            continue;
        }
        // Only keep hashtag / bracket style as tag suggestions from title.
        if part.starts_with('#') || part.starts_with('[') {
            tags.push(cleaned.to_string());
        }
        if tags.len() >= 12 {
            break;
        }
    }

    let mut performers = Vec::new();
    for p in fn_performers {
        let resolved = resolve_performer_name(catalog, &p);
        push_unique(&mut performers, existing_performers, resolved);
    }

    // Scan title + stem tokens against the alias catalog (canonical names only).
    let haystacks = [title, stem];
    for hay in haystacks {
        for part in hay.split(|c: char| c.is_whitespace() || c == '_' || c == '-' || c == '.') {
            let cleaned = part.trim_matches(|c: char| {
                c == '#' || c == '[' || c == ']' || c == '(' || c == ')' || c == ','
            });
            if let Some(canonical) = catalog_match(catalog, cleaned) {
                push_unique(&mut performers, existing_performers, canonical.to_string());
            }
            if performers.len() >= 12 {
                break;
            }
        }
    }

    (performers, tags)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> Vec<PerformerAliasEntry> {
        vec![PerformerAliasEntry {
            name: "Jane Doe".into(),
            aliases: vec!["jdoe".into(), "Jane_Doe".into()],
        }]
    }

    #[test]
    fn extracts_performer_from_rule() {
        let rules = vec![r"(?<performer>[a-z]+)-\d+".to_string()];
        let (p, _) = apply_filename_rules("leynainu-12345", &rules);
        assert_eq!(p, vec!["leynainu"]);
    }

    #[test]
    fn suggest_skips_existing_and_picks_hashtags() {
        let (perf, tags) = suggest_from_title_and_path(
            "Clip title #outdoor [hd]",
            Some("/lib/alice-123.mp4"),
            &[r"(?<performer>[a-z]+)-\d+".to_string()],
            &["hd".into()],
            &[],
            &[],
        );
        assert!(perf.iter().any(|p| p == "alice"));
        assert!(tags.iter().any(|t| t == "outdoor"));
        assert!(!tags.iter().any(|t| t.eq_ignore_ascii_case("hd")));
    }

    #[test]
    fn normalize_collapses_separators() {
        assert_eq!(normalize_alias_key("Jane_Doe"), "jane doe");
        assert_eq!(normalize_alias_key("  Jane--Doe. "), "jane doe");
    }

    #[test]
    fn resolve_alias_to_canonical() {
        let cat = catalog();
        assert_eq!(resolve_performer_name(&cat, "jdoe"), "Jane Doe");
        assert_eq!(resolve_performer_name(&cat, "Jane_Doe"), "Jane Doe");
        assert_eq!(resolve_performer_name(&cat, "Unknown"), "Unknown");
    }

    #[test]
    fn suggest_maps_filename_alias() {
        let (perf, _) = suggest_from_title_and_path(
            "clip",
            Some("/lib/jdoe-999.mp4"),
            &[r"(?<performer>[a-z]+)-\d+".to_string()],
            &[],
            &[],
            &catalog(),
        );
        assert_eq!(perf, vec!["Jane Doe".to_string()]);
    }

    #[test]
    fn suggest_finds_alias_token_in_title() {
        let (perf, _) = suggest_from_title_and_path(
            "Featuring jdoe tonight",
            Some("/lib/clip.mp4"),
            &[],
            &[],
            &[],
            &catalog(),
        );
        assert!(perf.iter().any(|p| p == "Jane Doe"));
    }
}
