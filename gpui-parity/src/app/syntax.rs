//! Theme-independent UTF-8 ranges. Grammar work runs with the document read,
//! never while drawing a visible row or reapplying a theme.
use std::{collections::HashMap, ops::Range, path::Path, sync::LazyLock};
use syntect::{
    easy::ScopeRangeIterator,
    parsing::{ParseState, Scope, ScopeStack, SyntaxSet},
};

static LANGUAGES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
const MAX_LINE: usize = 8192;
const MAX_SPANS: usize = 65536;
pub(super) const MAX_INPUT: usize = 256 * 1024;
pub(super) const MAX_DIFF_INPUT: usize = 8 * 1024;
const MAX_DIFF_LINE: usize = 512;
const MAX_DIFF_LINES: usize = 128;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Role {
    Comment,
    Keyword,
    Type,
    String,
    Number,
    Meta,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    pub role: Role,
}

fn classify(scope: Scope) -> Option<Role> {
    let name = scope.build_string();
    let s = name.as_str();
    if s.starts_with("comment.") || s.contains(".comment.") || s.starts_with("markup.quote") {
        Some(Role::Comment)
    } else if s.starts_with("string.") || s.contains(".string.") || s.starts_with("markup.raw") {
        Some(Role::String)
    } else if s.starts_with("constant.") || s.starts_with("variable.other.constant") {
        Some(Role::Number)
    } else if s.starts_with("meta.annotation")
        || s.starts_with("meta.attribute")
        || s.starts_with("meta.preprocessor")
        || s.starts_with("meta.diff.header")
    {
        Some(Role::Meta)
    } else if s.starts_with("entity.name.type")
        || s.starts_with("support.type")
        || s.starts_with("storage.type.numeric")
        || s.starts_with("storage.type.primitive")
        || s.starts_with("support.class")
        || s.starts_with("support.function")
        || s.starts_with("entity.name.function.macro")
        || s.starts_with("variable.function.macro")
        || s.starts_with("entity.other.attribute-name")
        || s.starts_with("markup.bold")
    {
        Some(Role::Type)
    } else if s.starts_with("keyword.control")
        || s.starts_with("keyword.declaration")
        || s.starts_with("keyword.other")
        || s.starts_with("storage.")
        || s.starts_with("entity.name.")
        || s.starts_with("variable.function")
        || s.starts_with("markup.heading")
    {
        Some(Role::Keyword)
    } else {
        None
    }
}

fn token(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match name.as_str() {
        ".gitconfig" | ".editorconfig" | ".env" => "ini".into(),
        ".bashrc" | ".bash_profile" | ".zshrc" | ".profile" => "sh".into(),
        "gemfile" | "rakefile" | "podfile" => "rb".into(),
        "makefile" | "gnumakefile" | "bsdmakefile" => "make".into(),
        _ => name.rsplit('.').next().unwrap_or_default().to_owned(),
    }
}

pub fn source(path: &Path, text: &str, cancelled: &dyn Fn() -> bool) -> Vec<Span> {
    source_at(path, text, 0, cancelled)
}

pub fn source_at(
    path: &Path,
    text: &str,
    offset: usize,
    cancelled: &dyn Fn() -> bool,
) -> Vec<Span> {
    let token = token(path);
    let mut spans = vec![];
    append(&mut spans, text, &token, offset, cancelled);
    spans
}

/// Highlight source code inside a unified diff. Added and context lines use
/// the post-change parser, while removed lines use a separate pre-change parser.
pub fn diff_source(
    path: &Path,
    text: &str,
    offset: usize,
    cancelled: &dyn Fn() -> bool,
) -> Vec<Span> {
    if text.len() > MAX_DIFF_INPUT || cancelled() {
        return Vec::new();
    }
    let token = token(path);
    let token = match token.as_str() {
        "py3" | "python3" => "py",
        "shell" | "bash" | "zsh" => "sh",
        "mjs" | "cjs" => "js",
        "mts" | "cts" => "ts",
        "ndjson" | "jsonl" | "geojson" => "json",
        "mdown" => "md",
        value => value,
    };
    let Some(grammar) = LANGUAGES.find_syntax_by_token(token) else {
        return Vec::new();
    };
    let mut before = ParseState::new(grammar);
    let mut after = ParseState::new(grammar);
    let mut before_stack = ScopeStack::new();
    let mut after_stack = ScopeStack::new();
    let mut before_roles = HashMap::new();
    let mut after_roles = HashMap::new();
    let mut spans = Vec::new();
    let mut absolute = offset;
    let mut has_patch_lines = false;
    let mut line_count = 0;

    for line in text.split_inclusive('\n') {
        if cancelled() {
            break;
        }
        line_count += 1;
        if line_count > MAX_DIFF_LINES {
            has_patch_lines = true;
            break;
        }
        if line.len() > MAX_DIFF_LINE {
            has_patch_lines |= matches!(line.as_bytes().first(), Some(b'+' | b'-' | b' '));
            break;
        }
        if line.starts_with("@@") {
            before = ParseState::new(grammar);
            after = ParseState::new(grammar);
            before_stack = ScopeStack::new();
            after_stack = ScopeStack::new();
            before_roles.clear();
            after_roles.clear();
            has_patch_lines = true;
            absolute += line.len();
            continue;
        }
        if line.starts_with("--- ") || line.starts_with("+++ ") || line.starts_with("diff ") {
            has_patch_lines = true;
            absolute += line.len();
            continue;
        }

        let Some((marker, code)) = line.split_at_checked(1) else {
            absolute += line.len();
            continue;
        };
        let code_offset = absolute + 1;
        match marker {
            " " => {
                has_patch_lines = true;
                let mut ignored = Vec::new();
                append_line(
                    &mut before,
                    &mut before_stack,
                    &mut before_roles,
                    &mut ignored,
                    code,
                    code_offset,
                );
                append_line(
                    &mut after,
                    &mut after_stack,
                    &mut after_roles,
                    &mut spans,
                    code,
                    code_offset,
                );
            }
            "+" => {
                has_patch_lines = true;
                append_line(
                    &mut after,
                    &mut after_stack,
                    &mut after_roles,
                    &mut spans,
                    code,
                    code_offset,
                );
            }
            "-" => {
                has_patch_lines = true;
                append_line(
                    &mut before,
                    &mut before_stack,
                    &mut before_roles,
                    &mut spans,
                    code,
                    code_offset,
                );
            }
            _ => {}
        }
        absolute += line.len();
    }

    if has_patch_lines {
        spans
    } else {
        source_at(path, text, offset, cancelled)
    }
}

pub fn append(
    spans: &mut Vec<Span>,
    text: &str,
    token: &str,
    offset: usize,
    cancelled: &dyn Fn() -> bool,
) {
    if text.is_empty()
        || token.is_empty()
        || text.len() > MAX_INPUT
        || spans.len() >= MAX_SPANS
        || cancelled()
    {
        return;
    }
    let token = match token {
        "py3" | "python3" => "py",
        "shell" | "bash" | "zsh" => "sh",
        "mjs" | "cjs" => "js",
        "mts" | "cts" => "ts",
        "ndjson" | "jsonl" | "geojson" => "json",
        "mdown" => "md",
        s => s,
    };
    let Some(grammar) = LANGUAGES.find_syntax_by_token(token) else {
        return;
    };
    let mut state = ParseState::new(grammar);
    let mut stack = ScopeStack::new();
    let mut roles = HashMap::new();
    let mut start = offset;
    for line in text.split_inclusive('\n') {
        if cancelled() || line.len() > MAX_LINE {
            break;
        }
        if !append_line(&mut state, &mut stack, &mut roles, spans, line, start) {
            break;
        }
        start += line.len();
    }
}

fn append_line(
    state: &mut ParseState,
    stack: &mut ScopeStack,
    roles: &mut HashMap<Scope, Option<Role>>,
    spans: &mut Vec<Span>,
    line: &str,
    offset: usize,
) -> bool {
    if line.len() > MAX_LINE || spans.len() >= MAX_SPANS {
        return false;
    }
    let Ok(ops) = state.parse_line(line, &LANGUAGES) else {
        return false;
    };
    for (range, op) in ScopeRangeIterator::new(&ops, line) {
        if stack.apply(op).is_err() || stack.len() > 128 || spans.len() >= MAX_SPANS {
            return false;
        }
        if range.is_empty() {
            continue;
        }
        let role = stack
            .as_slice()
            .iter()
            .rev()
            .find_map(|scope| *roles.entry(*scope).or_insert_with(|| classify(*scope)));
        let Some(role) = role else { continue };
        let range = offset + range.start..offset + range.end;
        if let Some(last) = spans.last_mut()
            && last.range.end == range.start
            && last.role == role
        {
            last.range.end = range.end;
        } else {
            spans.push(Span { range, role });
        }
    }
    true
}

pub fn within(
    spans: &[Span],
    line: Range<usize>,
) -> impl Iterator<Item = (Range<usize>, Role)> + '_ {
    let first = spans.partition_point(|s| s.range.end <= line.start);
    spans[first..]
        .iter()
        .take_while(move |s| s.range.start < line.end)
        .map(move |s| {
            (
                s.range.start.saturating_sub(line.start)..s.range.end.min(line.end) - line.start,
                s.role,
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiline_syntax_and_unicode_ranges() {
        let text = "/* 注释\n第二行 */\npub fn title() { let n = 2; println!(\"中文\"); }\n";
        let spans = source(Path::new("src/main.rs"), text, &|| false);
        let at = |s| {
            let i = text.find(s).unwrap();
            spans.iter().find(|r| r.range.contains(&i)).map(|r| r.role)
        };
        assert_eq!(at("第二行"), Some(Role::Comment));
        assert_eq!(at("fn "), Some(Role::Keyword));
        assert_eq!(at("2;"), Some(Role::Number));
        assert_eq!(at("中文"), Some(Role::String));
        assert!(spans.windows(2).all(|s| s[0].range.end <= s[1].range.start));
        assert!(spans.iter().all(|s| text.get(s.range.clone()).is_some()));
    }
    #[test]
    fn cancelled_or_oversized_source_stays_plain() {
        let path = Path::new("file.ts");
        let code = "const id = 1;\n";
        assert!(!source(path, code, &|| false).is_empty());
        assert!(source(path, code, &|| true).is_empty());
        assert!(source(path, &code.repeat(MAX_INPUT / code.len() + 1), &|| false).is_empty());
        assert!(source(path, &"a".repeat(MAX_LINE + 1), &|| false).is_empty());
    }

    #[test]
    fn unified_diff_highlights_added_removed_and_context_code() {
        let diff = "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,2 +1,2 @@\n pub fn old() {\n-    let value = 1;\n+    let value = \"new\";\n";
        let spans = diff_source(Path::new("src/main.rs"), diff, 23, &|| false);
        let at = |needle: &str| {
            let index = diff.find(needle).unwrap() + 23;
            spans
                .iter()
                .find(|span| span.range.contains(&index))
                .map(|span| span.role)
        };
        assert_eq!(at("fn "), Some(Role::Keyword));
        assert_eq!(at("let "), Some(Role::Keyword));
        assert_eq!(at("new"), Some(Role::String));
        assert!(spans.iter().all(|span| span.range.end <= diff.len() + 23));
    }

    #[test]
    fn diff_source_accepts_plain_file_contents_and_offsets() {
        let text = "pub fn ready() -> bool { true }\n";
        let spans = diff_source(Path::new("main.rs"), text, 41, &|| false);
        let index = text.find("fn ").unwrap() + 41;
        assert!(spans.iter().any(|span| span.range.contains(&index)));
    }

    #[test]
    fn diff_highlighting_skips_oversized_payloads_and_lines() {
        let oversized = format!(
            "--- a/src/main.rs\n+++ b/src/main.rs\n{}",
            "+x\n".repeat(MAX_DIFF_INPUT / 2)
        );
        assert!(diff_source(Path::new("main.rs"), &oversized, 0, &|| false).is_empty());

        let long_line = format!(
            "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1 +1 @@\n+{}\n",
            "x".repeat(MAX_DIFF_LINE),
        );
        assert!(diff_source(Path::new("main.rs"), &long_line, 0, &|| false).is_empty());
    }
}
