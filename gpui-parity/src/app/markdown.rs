//! The reader and its search index use the same UTF-8 ranges. No Markdown
//! destination is opened or fetched during parsing.
use super::syntax;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::{ops::Range, sync::Arc};

/// Transcript messages can be much larger than a file preview. Keep a hard
/// ceiling matching the conversation transport, including replies over 16 MiB.
pub(crate) const MAX_MARKDOWN_BYTES: usize = 64 * 1024 * 1024;
const MAX_MARKDOWN_EVENTS: usize = 4_194_304;
const MAX_MARKDOWN_LINES: usize = 1_048_576;
// Swift's transcript parser exposes physical rows to LazyVStack. Keep a
// pathological Markdown run from becoming one enormous GPUI text node while
// preserving the rendered text and its UTF-8 ranges. This is a rendering row
// limit, not an input truncation limit.
pub(super) const MAX_RENDERED_LINE_BYTES: usize = 4096;

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: Option<Arc<str>>,
}

#[derive(Default, Debug)]
pub struct Line {
    pub source: usize,
    pub range: Range<usize>,
    pub heading: u8,
    pub quote: usize,
    pub indent: usize,
    pub code: bool,
    pub rule: bool,
    pub image: Option<Arc<str>>,
    pub code_language: Option<String>,
    pub table: Option<TableRow>,
    pub spans: Vec<(Range<usize>, Style)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableCell {
    pub range: Range<usize>,
    pub alignment: Alignment,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TableRow {
    pub cells: Vec<TableCell>,
    pub header: bool,
    pub index: usize,
}

pub struct Reading {
    pub text: Arc<str>,
    pub lines: Vec<Line>,
    pub syntax: Vec<syntax::Span>,
    // End line of each virtual transcript item. Files already scroll by line.
    pub chunks: Vec<usize>,
}

#[derive(Default)]
struct Builder {
    text: String,
    lines: Vec<Line>,
    line: Line,
    style: Style,
    marker: String,
    table_alignments: Vec<Alignment>,
    table_header: bool,
    table_row: usize,
}

impl Builder {
    fn finish_line(&mut self, separator: bool) {
        if self.line.source == 0 {
            return;
        }
        self.line.range.end = self.text.len();
        let next = Line {
            heading: self.line.heading,
            indent: self.line.indent,
            quote: self.line.quote,
            code: self.line.code,
            code_language: None,
            ..Line::default()
        };
        self.lines.push(std::mem::replace(&mut self.line, next));
        if separator {
            self.text.push('\n');
        }
    }
    fn finish(&mut self) {
        self.finish_line(true);
    }
    fn append(
        &mut self,
        value: &str,
        source: usize,
        inline_code: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> bool {
        let mut rest = value;
        let mut pieces = 0;
        loop {
            if pieces % 128 == 0 && cancelled() {
                return false;
            }
            if self.line.source == 0 {
                self.line.source = source;
                self.line.range.start = self.text.len();
                self.text.push_str(&self.marker);
                self.marker.clear();
            }
            let start = self.text.len();
            let available = MAX_RENDERED_LINE_BYTES - (start - self.line.range.start);
            let end = rest.floor_char_boundary(available.min(rest.len()));
            let piece = &rest[..end];
            self.text.push_str(piece);
            if !piece.is_empty() && (inline_code || self.style != Style::default()) {
                let mut style = self.style.clone();
                style.code = inline_code;
                self.line.spans.push((start..self.text.len(), style));
            }
            rest = &rest[end..];
            if rest.is_empty() {
                break;
            }
            // No newline in the search index at a synthetic wrap. If there
            // isn't room for the next scalar, it starts the following row.
            self.finish_line(false);
            pieces += 1;
        }
        true
    }
}

fn inline_file_reference(code: &str) -> Option<(String, String)> {
    if code.is_empty()
        || code.trim() != code
        || code.chars().any(char::is_whitespace)
        || code.contains("://")
    {
        return None;
    }
    let (path, line) = code
        .rsplit_once(':')
        .filter(|(_, line)| !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit()))
        .map_or((code, None), |(path, line)| (path, Some(line)));
    let extension = std::path::Path::new(path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "swift"
            | "rs"
            | "py"
            | "go"
            | "c"
            | "cc"
            | "cpp"
            | "h"
            | "hpp"
            | "m"
            | "mm"
            | "js"
            | "jsx"
            | "ts"
            | "tsx"
            | "css"
            | "scss"
            | "html"
            | "htm"
            | "json"
            | "jsonl"
            | "yaml"
            | "yml"
            | "toml"
            | "md"
            | "sh"
            | "rb"
            | "java"
            | "kt"
            | "sql"
            | "xml"
            | "txt"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "svg"
            | "pdf"
            | "lock"
            | "plist"
            | "cs"
            | "lua"
            | "dart"
            | "vue"
            | "svelte"
            | "bash"
            | "zsh"
            | "zig"
            | "php"
            | "proto"
            | "conf"
            | "cfg"
            | "ini"
            | "log"
            | "csv"
    ) {
        return None;
    }
    let filename = std::path::Path::new(path).file_name()?.to_str()?;
    let display = line.map_or_else(
        || filename.to_owned(),
        |line| format!("{filename} · L{line}"),
    );
    let mut destination = if path.starts_with('/') {
        path.into()
    } else {
        format!("./{path}")
    };
    if let Some(line) = line {
        destination.push_str("#L");
        destination.push_str(line);
    }
    Some((display, destination))
}

impl Reading {
    pub fn parse(input: &str) -> Option<Self> {
        Self::parse_reply(input, &|| false)
    }
    pub fn parse_file(input: &str, cancelled: &dyn Fn() -> bool) -> Option<Self> {
        Self::build(input, true, cancelled)
    }
    pub fn parse_reply(input: &str, cancelled: &dyn Fn() -> bool) -> Option<Self> {
        Self::build(input, false, cancelled)
    }
    fn build(input: &str, file: bool, cancelled: &dyn Fn() -> bool) -> Option<Self> {
        if cancelled() || input.len() > MAX_MARKDOWN_BYTES {
            return None;
        }
        let mut syntax = vec![];
        let mut fence = None;
        let opts =
            Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
        let mut b = Builder::default();
        let mut lists: Vec<Option<u64>> = Vec::new();
        let (mut prev, mut source) = (0, 1);
        let mut cells = 0;
        let mut cell = 0;
        let mut styles = Vec::new();
        let mut image_depth = 0usize;
        for (count, (e, r)) in Parser::new_ext(input, opts).into_offset_iter().enumerate() {
            // Fall back to source for pathological input. Fenced blocks and lists
            // remain virtualized even when the entire file is one block.
            if (count % 256 == 0 && cancelled())
                || count >= MAX_MARKDOWN_EVENTS
                || b.lines.len() >= MAX_MARKDOWN_LINES
                || b.text.len() > MAX_MARKDOWN_BYTES
            {
                return None;
            }
            if r.start > prev {
                source += input.as_bytes()[prev..r.start]
                    .iter()
                    .filter(|&&c| c == b'\n')
                    .count();
                prev = r.start;
            }
            // Isolate images from surrounding text. Preserve empty alt runs as
            // real rows and keep the text index usable for find and selection.
            match e {
                Event::Start(Tag::Image { ref dest_url, .. })
                    if b.line.table.is_none()
                        && (dest_url.len() <= 8192
                            || (dest_url.starts_with("data:image/")
                                && dest_url.len() <= 12 * 1024 * 1024)) =>
                {
                    if image_depth == 0 {
                        b.finish();
                        b.line.image = Some(Arc::from(dest_url.as_ref()));
                        if !b.append("", source, false, cancelled) {
                            return None;
                        }
                    }
                    image_depth += 1;
                }
                Event::End(TagEnd::Image) if image_depth != 0 => {
                    image_depth -= 1;
                    if image_depth == 0 {
                        b.finish();
                    }
                }
                Event::Start(Tag::Heading { level, .. }) => b.line.heading = level as u8,
                Event::End(TagEnd::Heading(_)) => {
                    b.finish();
                    b.line.heading = 0;
                }
                Event::Start(Tag::BlockQuote(_)) => {
                    b.finish();
                    b.line.quote += 1;
                }
                Event::End(TagEnd::BlockQuote(_)) => {
                    b.finish();
                    b.line.quote -= 1;
                }
                Event::Start(Tag::CodeBlock(kind)) => {
                    b.finish();
                    let mut language = None;
                    if let CodeBlockKind::Fenced(info) = kind
                        && (!file || input.len() <= 256 * 1024)
                    {
                        let label = info.split_whitespace().next().unwrap_or_default();
                        if label.len() <= 64 {
                            if file {
                                fence = Some((b.text.len(), label.to_ascii_lowercase()));
                            } else if !label.is_empty() {
                                language = Some(label.to_string());
                            }
                        }
                    }
                    b.line.code = true;
                    b.line.code_language = language;
                }
                Event::End(TagEnd::CodeBlock) => {
                    b.finish();
                    if let Some((offset, token)) = fence.take() {
                        syntax::append(&mut syntax, &b.text[offset..], &token, offset, cancelled);
                    }
                    b.line.code = false;
                }
                Event::Start(Tag::List(start)) => {
                    b.finish();
                    lists.push(start);
                    b.line.indent = lists.len().saturating_sub(1);
                }
                Event::End(TagEnd::List(_)) => {
                    b.finish();
                    lists.pop();
                    b.line.indent = lists.len().saturating_sub(1);
                }
                Event::Start(Tag::Item) => {
                    b.finish();
                    b.marker = if let Some(Some(number)) = lists.last_mut() {
                        let marker = format!("{number}.  ");
                        *number = number.saturating_add(1);
                        marker
                    } else {
                        "•   ".into()
                    };
                }
                Event::TaskListMarker(done) => b.marker = if done { "☑  " } else { "☐  " }.into(),
                Event::End(TagEnd::Item) => {
                    b.finish();
                    b.marker.clear();
                }
                Event::Start(Tag::Table(alignments)) => {
                    b.table_alignments = alignments;
                    b.table_row = 0;
                }
                Event::Start(Tag::TableHead) => {
                    b.finish();
                    cell = 0;
                    b.table_header = true;
                }
                Event::End(TagEnd::TableHead) => {
                    b.finish();
                    b.table_header = false;
                    b.table_row = 1;
                }
                Event::Start(Tag::TableRow) => {
                    b.finish();
                    cell = 0;
                }
                Event::End(TagEnd::TableRow) => {
                    b.finish();
                    b.table_row += 1;
                }
                Event::Start(Tag::TableCell) => {
                    cells += 1;
                    if cells > 8192 || cell >= 64 {
                        return None;
                    }
                    if b.line.table.is_none() {
                        b.line.table = Some(TableRow {
                            cells: Vec::new(),
                            header: b.table_header,
                            index: b.table_row,
                        });
                    }
                    if !b.append(
                        if cell == 0 { "" } else { "  │  " },
                        source,
                        false,
                        cancelled,
                    ) {
                        return None;
                    }
                    let start = b.text.len();
                    let alignment = b
                        .table_alignments
                        .get(cell)
                        .copied()
                        .unwrap_or(Alignment::None);
                    b.line
                        .table
                        .as_mut()
                        .expect("table row started")
                        .cells
                        .push(TableCell {
                            range: start..start,
                            alignment,
                        });
                    cell += 1;
                }
                Event::End(TagEnd::TableCell) => {
                    if let Some(table) = &mut b.line.table
                        && let Some(last) = table.cells.last_mut()
                    {
                        last.range.end = b.text.len();
                    }
                }
                Event::Start(
                    tag @ (Tag::Emphasis
                    | Tag::Strong
                    | Tag::Strikethrough
                    | Tag::Link { .. }
                    | Tag::Image { .. }),
                ) => {
                    styles.push(b.style.clone());
                    match tag {
                        Tag::Strong => b.style.bold = true,
                        Tag::Emphasis => b.style.italic = true,
                        Tag::Strikethrough => b.style.strike = true,
                        Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }
                            if dest_url.len() <= 8192 =>
                        {
                            b.style.link = Some(Arc::from(dest_url.as_ref()));
                        }
                        _ => {}
                    }
                }
                Event::End(
                    TagEnd::Emphasis
                    | TagEnd::Strong
                    | TagEnd::Strikethrough
                    | TagEnd::Link
                    | TagEnd::Image,
                ) => {
                    b.style = styles.pop().unwrap_or_default();
                }
                Event::End(TagEnd::Paragraph | TagEnd::HtmlBlock)
                | Event::SoftBreak
                | Event::HardBreak => b.finish(),
                Event::InlineHtml(s)
                    if matches!(s.to_ascii_lowercase().as_str(), "<br>" | "<br />" | "<br/>") =>
                {
                    b.finish()
                }
                Event::Text(value) | Event::Html(value) | Event::InlineHtml(value) => {
                    for (i, part) in value.split_inclusive('\n').enumerate() {
                        if b.lines.len() >= MAX_MARKDOWN_LINES || (i % 512 == 511 && cancelled()) {
                            return None;
                        }
                        if !b.append(
                            part.trim_end_matches(['\n', '\r']),
                            source + i,
                            false,
                            cancelled,
                        ) {
                            return None;
                        }
                        if part.ends_with('\n') {
                            b.finish();
                        }
                    }
                }
                Event::Code(code) => {
                    // Conversation replies turn file references into compact
                    // basename links. File previews keep the literal inline
                    // code, matching FileMarkdown's source-preserving output.
                    if !file
                        && b.style.link.is_none()
                        && code.len() <= 8192
                        && let Some((display, destination)) = inline_file_reference(&code)
                    {
                        let previous = b.style.clone();
                        b.style.link = Some(Arc::from(destination));
                        if !b.append(&display, source, false, cancelled) {
                            return None;
                        }
                        b.style = previous;
                    } else {
                        if !b.append(&code, source, true, cancelled) {
                            return None;
                        }
                    }
                }
                Event::Rule => {
                    b.finish();
                    b.line.rule = true;
                    if !b.append(" ", source, false, cancelled) {
                        return None;
                    }
                    b.finish();
                }
                _ => {}
            }
        }
        b.finish();
        b.text.pop();
        if b.lines.is_empty()
            || b.lines.len() > MAX_MARKDOWN_LINES
            || b.text.len() > MAX_MARKDOWN_BYTES
            || cancelled()
        {
            return None;
        }
        let mut chunks = Vec::new();
        if !file {
            // A transcript fragment is kept to roughly twelve rows. The
            // outer conversation list owns scrolling, so this is only a
            // layout unit and never a nested scroll view.
            let mut first = 0;
            for (index, line) in b.lines.iter().enumerate() {
                if index > first
                    && (index - first >= 12
                        || line.range.end - b.lines[first].range.start > MAX_RENDERED_LINE_BYTES)
                {
                    chunks.push(index);
                    first = index;
                }
            }
            chunks.push(b.lines.len());
        }
        Some(Self {
            chunks,
            text: b.text.into(),
            lines: b.lines,
            syntax,
        })
    }
    pub fn memory_cost(&self) -> usize {
        self.text.len()
            + self.lines.capacity() * std::mem::size_of::<Line>()
            + self
                .lines
                .iter()
                .map(|line| {
                    line.spans.capacity() * std::mem::size_of::<(Range<usize>, Style)>()
                        + line.image.as_deref().map_or(0, str::len)
                        + line.code_language.as_ref().map_or(0, String::capacity)
                        + line.table.as_ref().map_or(0, |table| {
                            table.cells.capacity() * std::mem::size_of::<TableCell>()
                        })
                })
                .sum::<usize>()
            + self.syntax.capacity() * std::mem::size_of::<syntax::Span>()
            + self.chunks.capacity() * std::mem::size_of::<usize>()
    }
    pub fn index(&self, offset: usize) -> usize {
        self.lines
            .partition_point(|line| line.range.start <= offset)
            .saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regression_markdown_image_interleaves_text_even_without_alt() {
        let raw = "前文![](img/one.png)后文";
        for doc in [Reading::parse(raw), Reading::parse_file(raw, &|| false)] {
            let doc = doc.unwrap();
            assert_eq!(doc.lines.len(), 3);
            assert_eq!(doc.lines[1].image.as_deref(), Some("img/one.png"));
            assert_eq!(&doc.text[doc.lines[0].range.clone()], "前文");
            assert_eq!(&doc.text[doc.lines[2].range.clone()], "后文");
        }
    }
    #[test]
    fn search_text_and_ranges_match_visible_inline_content() {
        let doc = Reading::parse("# **标题**\n\n- [x] [中文](dir/a.md#L5) 与 `code`\n\n> *引用*\n\n~~~rust\nlet a = 1;\n~~~").unwrap();
        assert_eq!(&*doc.text, "标题\n☑  中文 与 code\n引用\nlet a = 1;");
        assert_eq!(
            doc.lines.iter().map(|l| l.source).collect::<Vec<_>>(),
            [1, 3, 5, 8]
        );
        let (range, style) = &doc.lines[1].spans[0];
        assert_eq!(&doc.text[range.clone()], "中文");
        assert_eq!(style.link.as_deref(), Some("dir/a.md#L5"));
        assert!(doc.lines[0].spans[0].1.bold && doc.lines[1].spans[1].1.code);
        assert!(doc.lines[3].code);
        assert_eq!(doc.index(doc.text.find("引用").unwrap()), 2);
    }
    #[test]
    fn fences_preserve_rendered_offsets_and_restart_the_grammar() {
        let md = "# 标题\n\n```rust\nfn hello() {}\n```\n\n正文\n\n~~~py3\nx = 42\n~~~";
        let file = Reading::parse_file(md, &|| false).unwrap();
        assert_eq!(file.text, Reading::parse(md).unwrap().text);
        for (word, role) in [("fn", syntax::Role::Keyword), ("42", syntax::Role::Number)] {
            let offset = file.text.find(word).unwrap();
            assert!(
                file.syntax
                    .iter()
                    .any(|s| s.role == role && s.range.contains(&offset))
            );
        }
        assert!(Reading::parse_file(md, &|| true).is_none());
    }
    #[test]
    fn long_fences_and_tables_are_indexed_by_visible_row() {
        let raw = format!(
            "~~~\n{}~~~\n\n| 标题 | 值 |\n|---|---|\n| A | B |",
            "一行\n".repeat(13000)
        );
        let doc = Reading::parse(&raw).unwrap();
        assert_eq!(doc.lines.len(), 13002);
        assert_eq!(doc.index(doc.text.find("标题").unwrap()), 13000);
        assert!(doc.text.ends_with("A  │  B"));
        let table = doc
            .lines
            .get(13000)
            .and_then(|line| line.table.as_ref())
            .unwrap();
        assert!(table.header);
        assert_eq!(table.index, 0);
        assert_eq!(table.cells.len(), 2);
        assert_eq!(&doc.text[table.cells[0].range.clone()], "标题");
        assert_eq!(&doc.text[table.cells[1].range.clone()], "值");
        let body = doc
            .lines
            .get(13001)
            .and_then(|line| line.table.as_ref())
            .unwrap();
        assert!(!body.header);
        assert_eq!(body.index, 1);
        assert_eq!(&doc.text[body.cells[0].range.clone()], "A");
        assert_eq!(&doc.text[body.cells[1].range.clone()], "B");
        assert!(
            Reading::parse(&format!("~~~\n{}~~~", "x\n".repeat(MAX_MARKDOWN_LINES + 1))).is_none()
        );
    }
    #[test]
    fn inline_file_references_keep_their_destination_and_drop_code_styling() {
        let doc =
            Reading::parse("查看 `src/main.rs` 和 `main.rs:12`，保留 `some_function()`。").unwrap();
        assert_eq!(
            doc.text,
            "查看 main.rs 和 main.rs · L12，保留 some_function()。".into()
        );
        let styles: Vec<_> = doc.lines[0].spans.iter().map(|(_, style)| style).collect();
        assert_eq!(styles[0].link.as_deref(), Some("./src/main.rs"));
        assert!(!styles[0].code);
        assert_eq!(styles[1].link.as_deref(), Some("./main.rs#L12"));
        assert!(styles[2].link.is_none() && styles[2].code);
    }

    #[test]
    fn parser_keeps_a_reply_larger_than_sixteen_mib() {
        let source = format!("{}\n末尾标记", "x".repeat(16 * 1024 * 1024 + 4096));
        let reading = Reading::parse(&source).expect("large Markdown reply should parse");
        assert!(reading.text.len() > 16 * 1024 * 1024);
        assert!(reading.text.ends_with("末尾标记"));
        assert!(reading.lines.iter().all(|line| line.range.len() <= 4096));
        assert_eq!(reading.text.as_ref(), source);
        assert!(reading.index(source.len() / 2) > 0);
    }

    #[test]
    fn large_styled_lines_keep_search_offsets_and_inline_links() {
        let label = "中文🌐".repeat(3000);
        let doc = Reading::parse(&format!("[**{label}**](a.md)")).unwrap();
        assert!(doc.lines.len() > 1);
        for line in &doc.lines {
            assert!(line.range.len() <= 4096);
            assert_eq!(line.spans[0].0, line.range);
            assert!(line.spans[0].1.bold);
            assert_eq!(line.spans[0].1.link.as_deref(), Some("a.md"));
        }
        assert_eq!(doc.text.as_ref(), label);
    }

    #[test]
    fn split_rows_count_markers_and_adjacent_styles_and_keep_fences() {
        let raw = format!(
            "- {}**跨行**\n\n~~~rs\n{}\n~~~",
            "a".repeat(4089),
            "中".repeat(3000)
        );
        let doc = Reading::parse(&raw).unwrap();
        assert!(
            doc.lines
                .iter()
                .all(|l| l.range.len() <= MAX_RENDERED_LINE_BYTES)
        );
        assert_eq!(doc.lines[0].source, doc.lines[1].source);
        assert!(doc.lines[1].spans[0].1.bold);
        assert!(doc.lines[2..].iter().all(|l| l.code && l.source == 4));
        assert_eq!(doc.lines[2].code_language.as_deref(), Some("rs"));
        assert_eq!(doc.text.matches('\n').count(), 1);
        assert!(Reading::parse_reply(&raw, &|| true).is_none());
    }

    #[test]
    fn file_inline_code_keeps_paths_verbatim() {
        let doc = Reading::parse_file("查看 `src/lib.rs:12`", &|| false).unwrap();
        assert_eq!(doc.text.as_ref(), "查看 src/lib.rs:12");
        assert!(doc.lines[0].spans[0].1.code);
        assert!(doc.lines[0].spans[0].1.link.is_none());
    }

    #[test]
    fn tables_keep_cell_ranges_alignment_inline_styles_and_rows() {
        let doc = Reading::parse(
            "| 左 | 中 | 右 |\n|:---|:---:|---:|\n| [链接](src/lib.rs) | **加粗** | `代码` |\n| A | B | C |",
        )
        .unwrap();
        let header = doc.lines[0].table.as_ref().unwrap();
        assert!(header.header);
        assert_eq!(header.index, 0);
        assert_eq!(header.cells.len(), 3);
        assert_eq!(
            header
                .cells
                .iter()
                .map(|cell| cell.alignment)
                .collect::<Vec<_>>(),
            [Alignment::Left, Alignment::Center, Alignment::Right]
        );
        let body = doc.lines[1].table.as_ref().unwrap();
        assert!(!body.header);
        assert_eq!(body.index, 1);
        assert_eq!(body.cells.len(), 3);
        assert_eq!(&doc.text[body.cells[0].range.clone()], "链接");
        assert_eq!(&doc.text[body.cells[1].range.clone()], "加粗");
        assert_eq!(&doc.text[body.cells[2].range.clone()], "代码");
        assert_eq!(doc.lines[1].spans[0].1.link.as_deref(), Some("src/lib.rs"));
        assert!(doc.lines[1].spans[1].1.bold);
        assert!(doc.lines[1].spans[2].1.code);
        assert_eq!(doc.lines[2].table.as_ref().unwrap().index, 2);
    }

    #[test]
    fn transcript_code_language_is_kept_on_its_first_rendered_line() {
        let doc = Reading::parse("```rust\nfn hello() {}\n```\n").unwrap();
        let first = doc.lines.iter().find(|line| line.code).unwrap();
        assert_eq!(first.code_language.as_deref(), Some("rust"));
        assert!(
            doc.lines
                .iter()
                .skip_while(|line| !line.code)
                .skip(1)
                .all(|line| line.code_language.is_none())
        );
    }

    #[test]
    fn cancellation_is_checked_inside_a_single_very_long_text_event() {
        let checks = std::cell::Cell::new(0);
        let cancelled = || {
            let next = checks.get() + 1;
            checks.set(next);
            next > 4
        };
        let source = "x".repeat(2 * 1024 * 1024);
        assert!(Reading::parse_reply(&source, &cancelled).is_none());
        assert!(checks.get() <= 6);
    }
}
