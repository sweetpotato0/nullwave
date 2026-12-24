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

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Role {
    Comment,
    Keyword,
    Type,
    String,
    Number,
    Meta,
}
#[derive(Debug, PartialEq)]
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

pub fn source(path: &Path, text: &str, cancelled: &dyn Fn() -> bool) -> Vec<Span> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let token = match name.as_str() {
        ".gitconfig" | ".editorconfig" | ".env" => "ini",
        ".bashrc" | ".bash_profile" | ".zshrc" | ".profile" => "sh",
        "gemfile" | "rakefile" | "podfile" => "rb",
        "makefile" | "gnumakefile" | "bsdmakefile" => "make",
        _ => name.rsplit('.').next().unwrap_or_default(),
    };
    let mut spans = vec![];
    append(&mut spans, text, token, 0, cancelled);
    spans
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
    let Some(syntax) = LANGUAGES.find_syntax_by_token(token) else {
        return;
    };
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut roles = HashMap::new();
    let mut start = offset;
    for line in text.split_inclusive('\n') {
        if cancelled() || line.len() > MAX_LINE {
            break;
        }
        let Ok(ops) = state.parse_line(line, &LANGUAGES) else {
            break;
        };
        for (range, op) in ScopeRangeIterator::new(&ops, line) {
            if stack.apply(op).is_err() || stack.len() > 128 || spans.len() >= MAX_SPANS {
                return;
            }
            if range.is_empty() {
                continue;
            }
            let role = stack
                .as_slice()
                .iter()
                .rev()
                .find_map(|s| *roles.entry(*s).or_insert_with(|| classify(*s)));
            let Some(role) = role else { continue };
            let range = start + range.start..start + range.end;
            if let Some(last) = spans.last_mut()
                && last.range.end == range.start
                && last.role == role
            {
                last.range.end = range.end;
            } else {
                spans.push(Span { range, role });
            }
        }
        start += line.len();
    }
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
}
