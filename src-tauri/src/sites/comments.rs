//! Read-only site comments (R49): per-adapter scrape + yt-dlp JSON parsers.
//!
//! Everything here is a pure `html`/`serde_json::Value` -> `Vec<MediaComment>`
//! transform so the parsers can be unit-tested with saved fixtures. Output is
//! always plain text (tags stripped, entities decoded, length-capped) — the
//! UI renders it as a text node, never as HTML.

use crate::models::MediaComment;
use scraper::{ElementRef, Html, Selector};

/// Sites whose video pages are scraped directly (same set as `details`).
pub const SCRAPED_COMMENT_SITES: &[&str] = &["pornhub", "xvideos", "xnxx", "thothub", "thisvid"];

/// Sites resolved through yt-dlp `--write-comments` JSON instead of scraping.
pub const YTDLP_COMMENT_SITES: &[&str] = &[
    "youtube",
    "tiktok",
    "twitter",
    "instagram",
    "reddit",
    "redgifs",
    "eporner",
    "xhamster",
    "youporn",
    "generic_ytdlp",
    "custom",
];

pub const MAX_COMMENTS: usize = 50;
pub const MAX_TEXT_CHARS: usize = 2000;
pub const MAX_AUTHOR_CHARS: usize = 80;

// ---------------------------------------------------------------------------
// Sanitizing helpers
// ---------------------------------------------------------------------------

/// Strip HTML tags, decode entities, drop control chars (keeping newlines),
/// collapse per-line whitespace, and cap at `MAX_TEXT_CHARS`. Tag stripping
/// runs before entity decoding so `&lt;b&gt;` stays literal text.
/// Remove `<script>`/`<style>` blocks including contents (the `regex` crate
/// has no backreferences, so `</script>` and `</style>` are matched separately).
fn strip_script_style_blocks(raw: &str) -> String {
    let script_re = regex::Regex::new(r"(?is)<script\b.*?</script\s*>").expect("static regex");
    let style_re = regex::Regex::new(r"(?is)<style\b.*?</style\s*>").expect("static regex");
    style_re
        .replace_all(&script_re.replace_all(raw, " "), " ")
        .into_owned()
}

pub fn sanitize_comment_text(raw: &str) -> String {
    let without_blocks = strip_script_style_blocks(raw);
    let tag_re = regex::Regex::new(r"<[a-zA-Z/][^>]*>").expect("static regex");
    let stripped = tag_re.replace_all(&without_blocks, " ");
    let decoded = crate::sites::urls::html_unescape(&stripped);

    let mut lines: Vec<String> = Vec::new();
    for line in decoded.lines() {
        let cleaned: String = line
            .chars()
            .filter(|c| *c != '\r' && (*c == '\n' || *c == '\t' || !c.is_control()))
            .collect();
        lines.push(cleaned.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    while lines.first().is_some_and(|l| l.is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let joined = lines.join("\n");
    joined.chars().take(MAX_TEXT_CHARS).collect()
}

fn sanitize_author(raw: &str) -> String {
    let text: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let text = crate::sites::urls::html_unescape(text.trim());
    text.chars().take(MAX_AUTHOR_CHARS).collect()
}

fn push_comment(out: &mut Vec<MediaComment>, comment: MediaComment) {
    if out.len() >= MAX_COMMENTS {
        return;
    }
    let text = sanitize_comment_text(&comment.text);
    if text.chars().count() < 2 {
        return;
    }
    let author = sanitize_author(&comment.author);
    let author = if author.is_empty() {
        "Unknown".to_string()
    } else {
        author
    };
    let key = format!("{}|{}", author.to_lowercase(), text.to_lowercase());
    if out
        .iter()
        .any(|c| format!("{}|{}", c.author.to_lowercase(), c.text.to_lowercase()) == key)
    {
        return;
    }
    out.push(MediaComment {
        author,
        text,
        posted_at: comment.posted_at,
        likes: comment.likes,
    });
}

/// `"1,234"` / `"96+"` -> `Some(1234)` / `Some(96)`; anything else `None`.
fn parse_likes(raw: &str) -> Option<u32> {
    let digits: String = raw
        .trim()
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .filter(|c| *c != ',')
        .collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

// ---------------------------------------------------------------------------
// yt-dlp JSON (`--write-comments`)
// ---------------------------------------------------------------------------

/// Parse the `comments` array of a yt-dlp `-J` dump. Replies nested under
/// `replies`/`comments` (Reddit threads) are flattened in document order.
pub fn parse_ytdlp_comments(json: &serde_json::Value) -> Vec<MediaComment> {
    let mut out = Vec::new();
    if let Some(comments) = json.get("comments").and_then(|v| v.as_array()) {
        collect_ytdlp_comments(comments, 0, &mut out);
    }
    out
}

fn collect_ytdlp_comments(list: &[serde_json::Value], depth: usize, out: &mut Vec<MediaComment>) {
    if depth > 3 || out.len() >= MAX_COMMENTS {
        return;
    }
    for item in list {
        if out.len() >= MAX_COMMENTS {
            return;
        }
        let author = ["author", "author_name", "author_id", "user", "channel"]
            .iter()
            .find_map(|k| item.get(*k).and_then(|v| v.as_str()))
            .unwrap_or("");
        let text = ["text", "content", "comment", "body"]
            .iter()
            .find_map(|k| item.get(*k).and_then(|v| v.as_str()))
            .unwrap_or("");
        let posted_at = item
            .get("timestamp")
            .or_else(|| item.get("time"))
            .and_then(|v| v.as_f64())
            .and_then(|ts| chrono::DateTime::from_timestamp(ts as i64, 0))
            .map(|dt| dt.to_rfc3339())
            .or_else(|| {
                item.get("posted_at")
                    .or_else(|| item.get("date"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            });
        let likes = item
            .get("like_count")
            .or_else(|| item.get("likes"))
            .or_else(|| item.get("vote_count"))
            .and_then(|v| v.as_u64())
            .and_then(|n| u32::try_from(n).ok());
        push_comment(
            out,
            MediaComment {
                author: author.to_string(),
                text: text.to_string(),
                posted_at,
                likes,
            },
        );
        for key in ["replies", "comments"] {
            if let Some(nested) = item.get(key).and_then(|v| v.as_array()) {
                collect_ytdlp_comments(nested, depth + 1, out);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// HTML scrape (tube sites)
// ---------------------------------------------------------------------------

struct Layout {
    containers: &'static [&'static str],
    authors: &'static [&'static str],
    bodies: &'static [&'static str],
    times: &'static [&'static str],
    likes: &'static [&'static str],
}

const AUTHOR_SELS: &[&str] = &[
    ".commentAuthor a",
    ".author a",
    ".username a",
    ".name a",
    "a[href*='/users/']",
    "a[href*='/pornstar/']",
    ".commentAuthor",
    ".author",
    ".username",
    ".name",
    "a",
];
const BODY_SELS: &[&str] = &[
    ".commentBody",
    ".comment-body",
    ".commentText",
    ".comment-text",
    ".text",
    ".body",
    ".content",
    "p",
];
const TIME_SELS: &[&str] = &["time", ".commentTime", ".date", ".time", ".posted"];
const LIKE_SELS: &[&str] = &[
    ".votesUp",
    ".likeCount",
    ".commentLike",
    ".likes",
    ".vote-count",
    ".votes",
];

fn layout_for(site_id: &str) -> Layout {
    match site_id {
        "pornhub" => Layout {
            containers: &[".commentItem", "[class*='commentItem']", ".comments li"],
            authors: AUTHOR_SELS,
            bodies: BODY_SELS,
            times: TIME_SELS,
            likes: LIKE_SELS,
        },
        "xvideos" | "xnxx" => Layout {
            containers: &[
                "#comments li",
                ".video-comment",
                "li.comment",
                ".commentItem",
            ],
            authors: AUTHOR_SELS,
            bodies: BODY_SELS,
            times: TIME_SELS,
            likes: LIKE_SELS,
        },
        _ => Layout {
            // thothub / thisvid (KVS) and anything else scraped.
            containers: &[
                ".comment",
                "#comment-list li",
                ".comments li",
                "#comments li",
            ],
            authors: AUTHOR_SELS,
            bodies: BODY_SELS,
            times: TIME_SELS,
            likes: LIKE_SELS,
        },
    }
}

fn sel(s: &str) -> Selector {
    Selector::parse(s).expect("static selector")
}

fn clean(s: &str) -> String {
    crate::sites::urls::html_unescape(&s.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn first_text_in(el: ElementRef<'_>, selectors: &[&str], max_len: usize) -> Option<String> {
    for s in selectors {
        let Ok(selector) = Selector::parse(s) else {
            continue;
        };
        if let Some(found) = el.select(&selector).find_map(|node| {
            let text = clean(&node.text().collect::<Vec<_>>().join(" "));
            (!text.is_empty() && text.chars().count() <= max_len).then_some(text)
        }) {
            return Some(found);
        }
    }
    None
}

fn posted_at_in(el: ElementRef<'_>, times: &[&str]) -> Option<String> {
    let time_sel = sel("time");
    if let Some(time_el) = el.select(&time_sel).next() {
        if let Some(datetime) = time_el.value().attr("datetime") {
            let trimmed = datetime.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.chars().take(40).collect());
            }
        }
    }
    first_text_in(el, times, 40)
}

fn comment_from_container(el: ElementRef<'_>, layout: &Layout) -> Option<MediaComment> {
    let author = first_text_in(el, layout.authors, MAX_AUTHOR_CHARS)?;
    let text = first_text_in(el, layout.bodies, MAX_TEXT_CHARS)?;
    if text.eq_ignore_ascii_case(&author) {
        return None;
    }
    let likes = first_text_in(el, layout.likes, 24).and_then(|t| parse_likes(&t));
    Some(MediaComment {
        author,
        text,
        posted_at: posted_at_in(el, layout.times),
        likes,
    })
}

/// Scrape comments from a video page's HTML. `<script>`/`<style>` blocks are
/// removed first so their contents can never leak into comment text.
pub fn scrape_comments(site_id: &str, html: &str) -> Vec<MediaComment> {
    let cleaned = strip_script_style_blocks(html);
    let doc = Html::parse_document(&cleaned);
    let layout = layout_for(site_id);

    let mut out: Vec<MediaComment> = Vec::new();
    for container_sel in layout.containers {
        let Ok(selector) = Selector::parse(container_sel) else {
            continue;
        };
        for el in doc.select(&selector).take(200) {
            if let Some(comment) = comment_from_container(el, &layout) {
                push_comment(&mut out, comment);
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    // Generic fallback: any li/div whose class mentions "comment". The
    // comments wrapper matches too, but its extraction duplicates the first
    // real comment and is removed by dedupe in `push_comment`.
    let generic = sel("li[class*='comment'], div[class*='comment']");
    for el in doc.select(&generic).take(200) {
        if let Some(comment) = comment_from_container(el, &layout) {
            push_comment(&mut out, comment);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_tags_decodes_entities_and_caps() {
        let out = sanitize_comment_text(
            "<b>Hello</b> &amp; <script>alert(1)</script>world   \n\n  next\tline ",
        );
        assert_eq!(out, "Hello & world\n\nnext line");
        assert!(!out.contains('<'));

        // Entities decode after tag stripping, so they stay literal text.
        assert_eq!(
            sanitize_comment_text("&lt;b&gt;not bold&lt;/b&gt;"),
            "<b>not bold</b>"
        );

        let long = "x".repeat(MAX_TEXT_CHARS + 500);
        assert_eq!(sanitize_comment_text(&long).chars().count(), MAX_TEXT_CHARS);

        assert!(sanitize_comment_text("   \n  ").is_empty());
    }

    #[test]
    fn html_pornhub_comments_extract_author_body_time_likes() {
        let html = r#"
            <ul class="commentsList">
              <li class="commentItem">
                <div class="commentAuthor"><a href="/users/alice">Alice</a></div>
                <div class="commentBody">Great scene &amp; lighting</div>
                <time datetime="2026-01-02T03:04:05Z">Jan 2</time>
                <span class="votesUp">1,234</span>
              </li>
              <li class="commentItem">
                <div class="commentAuthor"><a href="/users/bob">Bob</a></div>
                <div class="commentBody">a</div>
              </li>
            </ul>"#;
        let comments = scrape_comments("pornhub", html);
        assert_eq!(comments.len(), 1, "one-char body must be dropped");
        assert_eq!(comments[0].author, "Alice");
        assert_eq!(comments[0].text, "Great scene & lighting");
        assert_eq!(
            comments[0].posted_at.as_deref(),
            Some("2026-01-02T03:04:05Z")
        );
        assert_eq!(comments[0].likes, Some(1234));
    }

    #[test]
    fn html_xvideos_and_kvs_fallback_shapes() {
        let xvideos = r#"
            <div id="comments"><ul>
              <li class="comment">
                <span class="name"><a href="/profiles/cara">Cara</a></span>
                <p class="text">First!</p>
                <span class="date">2 days ago</span>
              </li>
            </ul></div>"#;
        let comments = scrape_comments("xvideos", xvideos);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].author, "Cara");
        assert_eq!(comments[0].text, "First!");
        assert_eq!(comments[0].posted_at.as_deref(), Some("2 days ago"));

        let kvs = r#"
            <div class="comment">
              <span class="username">Dan</span>
              <div class="comment-text">Nice <b>work</b></div>
            </div>"#;
        let comments = scrape_comments("thothub", kvs);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].author, "Dan");
        assert_eq!(comments[0].text, "Nice work");
    }

    #[test]
    fn html_comment_with_script_payload_becomes_plain_text() {
        let html = r#"
            <li class="commentItem">
              <div class="commentAuthor"><a href="/users/eve">Eve</a></div>
              <div class="commentBody"><script>alert(1)</script><img src=x onerror=alert(2)>hello <b>there</b></div>
            </li>"#;
        let comments = scrape_comments("pornhub", html);
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].text, "hello there");
        assert!(!comments[0].text.contains("alert"));
    }

    #[test]
    fn html_without_comments_returns_empty() {
        let html = "<html><body><p>No discussion here</p></body></html>";
        assert!(scrape_comments("pornhub", html).is_empty());
        assert!(scrape_comments("xvideos", html).is_empty());
    }

    #[test]
    fn ytdlp_flat_comments_parse_and_timestamp_converts() {
        let json = serde_json::json!({
            "comment_count": 2,
            "comments": [
                {"author": "Alice", "text": "Nice <b>one</b>", "like_count": 42, "timestamp": 1767225600},
                {"author": "", "text": "", "like_count": 0},
                {"author": "Bob", "text": "second", "timestamp": 1767312000}
            ]
        });
        let comments = parse_ytdlp_comments(&json);
        assert_eq!(comments.len(), 2);
        assert_eq!(comments[0].author, "Alice");
        assert_eq!(comments[0].text, "Nice one");
        assert_eq!(comments[0].likes, Some(42));
        assert_eq!(
            comments[0].posted_at.as_deref(),
            Some("2026-01-01T00:00:00+00:00")
        );
        assert_eq!(comments[1].author, "Bob");
        assert_eq!(comments[1].likes, None);
    }

    #[test]
    fn ytdlp_nested_replies_flatten_in_order() {
        let json = serde_json::json!({
            "comments": [
                {"author": "A", "text": "parent", "replies": [
                    {"author": "B", "text": "child", "replies": [
                        {"author": "C", "text": "grandchild"}
                    ]}
                ]}
            ]
        });
        let comments = parse_ytdlp_comments(&json);
        let texts: Vec<&str> = comments.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, vec!["parent", "child", "grandchild"]);
    }

    #[test]
    fn ytdlp_without_comments_key_returns_empty() {
        let json = serde_json::json!({"id": "x", "title": "t"});
        assert!(parse_ytdlp_comments(&json).is_empty());
    }

    #[test]
    fn ytdlp_comments_are_capped() {
        let items: Vec<serde_json::Value> = (0..80)
            .map(|i| serde_json::json!({"author": format!("u{i}"), "text": format!("comment {i}")}))
            .collect();
        let json = serde_json::json!({"comments": items});
        assert_eq!(parse_ytdlp_comments(&json).len(), MAX_COMMENTS);
    }

    #[test]
    fn parse_likes_handles_commas_and_suffixes() {
        assert_eq!(parse_likes("1,234"), Some(1234));
        assert_eq!(parse_likes("96+"), Some(96));
        assert_eq!(parse_likes(" 7 "), Some(7));
        assert_eq!(parse_likes("no votes"), None);
        assert_eq!(parse_likes(""), None);
    }
}
