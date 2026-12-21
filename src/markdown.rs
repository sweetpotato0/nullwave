//! Transcript block parsing. Emit borrowed UTF-8 runs synchronously, including
//! one row at a time for tables. Inline styling belongs to the native renderer.
use std::{borrow::Cow, ffi::c_void, slice, str};

// Value ABI and field order are mirrored by mac/WorkbenchCore.h.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Heading,
    List,
    Quote,
    Separator,
    Spacing,
    Code,
    Table,
    Row,
}

#[repr(C)]
pub struct Field {
    data: *const u8,
    len: usize,
}

impl Field {
    fn new(value: &str) -> Self {
        Self {
            data: value.as_ptr(),
            len: value.len(),
        }
    }
}

#[repr(C)]
#[derive(Default)]
pub struct Checkpoint {
    pub restart_byte: usize,
    pub stable_blocks: usize,
}

type Emit = unsafe extern "C" fn(*mut c_void, Kind, usize, *const Field, usize);

// Bound amplification from padding short Markdown rows to a very wide header.
const MAX_COLUMNS: usize = 256;
const MAX_TABLE_CELLS: usize = 131_072;

#[derive(Clone, Copy)]
struct Line<'a> {
    start: usize,
    text: &'a str,
    complete: bool,
}

fn lines(source: &str) -> impl Iterator<Item = Line<'_>> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        let start = offset;
        let rest = source.get(start..)?;
        let length = rest.find(['\r', '\n']).unwrap_or(rest.len());
        let (text, ending) = rest.split_at(length);
        offset += length + if ending.starts_with("\r\n") { 2 } else { 1 };
        Some(Line {
            start,
            text,
            complete: !ending.is_empty(),
        })
    })
}

fn indentation(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

struct Fence<'a> {
    marker: char,
    length: usize,
    language: &'a str,
    indent: usize,
}

impl<'a> Fence<'a> {
    fn open(line: &'a str) -> Option<Self> {
        let indent = indentation(line);
        if indent > 3 {
            return None;
        }
        let content = &line[indent..];
        let marker = match content.as_bytes().first()? {
            b'~' => '~',
            b'`' => '`',
            _ => return None,
        };
        let rest = content.trim_start_matches(marker);
        let length = content.len() - rest.len();
        if length < 3 || marker == '`' && rest.contains(marker) {
            return None;
        }
        Some(Self {
            marker,
            length,
            language: rest.trim(),
            indent,
        })
    }

    fn closes(&self, line: &str) -> bool {
        let indent = indentation(line);
        let content = &line[indent..];
        let rest = content.trim_start_matches(self.marker);
        indent <= 3 && content.len() - rest.len() >= self.length && rest.trim().is_empty()
    }
}

// Single-line blocks take precedence over tables, including during body parsing.
// The two fields hold content and, for a list item, the marker.
fn single(line: &str) -> Option<(Kind, usize, &str, &str)> {
    let indent = indentation(line);
    let content = &line[indent..];
    if content.trim().is_empty() {
        return Some((Kind::Spacing, 0, "", ""));
    }
    let marks = content.trim_start();
    if let Some(ch @ ('-' | '*' | '_')) = marks.chars().next() {
        let mut count = 0;
        if marks.chars().all(|c| {
            if c == ch {
                count += 1;
                true
            } else {
                c.is_whitespace()
            }
        }) && count >= 3
        {
            return Some((Kind::Separator, 0, "", ""));
        }
    }
    if content.starts_with('#') {
        let rest = content.trim_start_matches('#');
        let level = content.len() - rest.len();
        if level <= 6 && rest.starts_with(char::is_whitespace) {
            return Some((Kind::Heading, level, rest.trim_start(), ""));
        }
    }
    if let Some(rest) = content.strip_prefix('>') {
        return Some((Kind::Quote, 0, rest.trim_start(), ""));
    }
    let (marker, rest) = if let Some(rest) = content.strip_prefix(['-', '*', '+']) {
        ("•", rest)
    } else {
        let digits = content.trim_start_matches(char::is_numeric);
        if digits.len() == content.len() {
            return None;
        }
        let rest = digits.strip_prefix(['.', ')'])?;
        (&content[..content.len() - rest.len()], rest)
    };
    rest.starts_with(char::is_whitespace)
        .then(|| (Kind::List, indent, rest.trim_start(), marker))
}

fn cells(line: &str) -> Option<Vec<Cow<'_, str>>> {
    if !line.contains('|')
        || indentation(line) > 3
        || line.trim_start_matches(' ').starts_with('\t')
    {
        return None;
    }
    let trimmed = line.trim();
    let mut result = Vec::new();
    let mut start = usize::from(trimmed.starts_with('|'));
    for (i, _) in trimmed.match_indices('|') {
        if i == 0 || trimmed.as_bytes()[i - 1] == b'\\' {
            continue;
        }
        result.push(cell(&trimmed[start..i]));
        if result.len() > MAX_COLUMNS {
            return None;
        }
        start = i + 1;
    }
    if start == 0 {
        return None;
    }
    if start < trimmed.len() {
        result.push(cell(&trimmed[start..]));
    }
    (!result.is_empty() && result.len() <= MAX_COLUMNS).then_some(result)
}

fn cell(value: &str) -> Cow<'_, str> {
    let value = value.trim();
    if value.contains("\\|") {
        Cow::Owned(value.replace("\\|", "|"))
    } else {
        Cow::Borrowed(value)
    }
}

fn alignment(value: &str) -> Option<&'static str> {
    let left = value.starts_with(':');
    let right = value.ends_with(':');
    let dashes = value.strip_prefix(':').unwrap_or(value);
    let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
    if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
        return None;
    }
    Some(match (left, right) {
        (true, true) => "C",
        (_, true) => "R",
        _ => "L",
    })
}

// A checkpoint starts before a confirmed block, never in a paragraph, table
// or fence. Leading space is deferred so trailing blank lines stay invisible.
fn parse(
    source: &str,
    has_prefix: bool,
    mut emit: impl FnMut(Kind, usize, &[Field]),
) -> Checkpoint {
    let mut input = lines(source).peekable();
    let mut checkpoint = Checkpoint::default();
    let mut count = 0;
    let mut paragraph = String::new();
    let mut spacing = false;
    let mut fields = Vec::new();

    while let Some(line) = input.next() {
        let fence = Fence::open(line.text);
        let block = single(line.text);
        let table = if fence.is_none() && block.is_none() && line.text.contains('|') {
            input.peek().and_then(|delimiter| {
                let header = cells(line.text)?;
                let columns = cells(delimiter.text)?;
                if header.len() != columns.len() {
                    return None;
                }
                let alignments = columns
                    .iter()
                    .map(|s| alignment(s))
                    .collect::<Option<Vec<_>>>()?;
                Some((header, alignments, delimiter.complete))
            })
        } else {
            None
        };

        let prose = fence.is_none() && block.is_none() && table.is_none();
        if !paragraph.is_empty() {
            if prose {
                paragraph.push('\n');
                paragraph.push_str(line.text);
                continue;
            }
            emit(Kind::Text, 0, &[Field::new(&paragraph)]);
            count += 1;
            paragraph.clear();
        }
        if line.complete && !spacing && table.as_ref().is_none_or(|t| t.2) {
            checkpoint = Checkpoint {
                restart_byte: line.start,
                stable_blocks: count,
            };
        }
        if matches!(block, Some((Kind::Spacing, ..))) {
            spacing = has_prefix || count > 0;
            continue;
        }
        if spacing {
            emit(Kind::Spacing, 0, &[]);
            count += 1;
            spacing = false;
        }
        if let Some(fence) = fence {
            let mut code = String::new();
            for (index, row) in input.by_ref().enumerate() {
                if fence.closes(row.text) {
                    break;
                }
                if index != 0 {
                    code.push('\n');
                }
                code.push_str(&row.text[fence.indent.min(indentation(row.text))..]);
            }
            emit(
                Kind::Code,
                0,
                &[Field::new(&code), Field::new(fence.language)],
            );
        } else if let Some((kind, detail, text, marker)) = block {
            emit(kind, detail, &[Field::new(text), Field::new(marker)]);
        } else if let Some((header, alignments, _)) = table {
            input.next(); // delimiter
            let width = header.len();
            fields.clear();
            fields.extend(alignments.iter().map(|s| Field::new(s)));
            emit(Kind::Table, 0, &fields);
            let mut row = header;
            let mut rows = 0;
            loop {
                fields.clear();
                fields.extend(row.iter().take(width).map(|s| Field::new(s)));
                emit(Kind::Row, width, &fields);
                rows += 1;
                if rows >= MAX_TABLE_CELLS / width {
                    break;
                }
                let Some(next) = input.peek() else { break };
                if single(next.text).is_some() || Fence::open(next.text).is_some() {
                    break;
                }
                let Some(next_row) = cells(next.text) else {
                    break;
                };
                row = next_row;
                input.next();
            }
        } else {
            paragraph.push_str(line.text);
            continue;
        }
        count += 1;
    }
    if !paragraph.is_empty() {
        emit(Kind::Text, 0, &[Field::new(&paragraph)]);
    }
    checkpoint
}

/// Parse one changed suffix. Swift copies fields before each callback returns.
/// An empty checkpoint rechecks the entire suffix on the next append.
///
/// # Safety
/// The caller lends a valid UTF-8 buffer of `len` bytes, and a context valid
/// for the entire call. The callback must not mutate the source or retain fields.
#[no_mangle]
pub unsafe extern "C" fn nw_markdown_parse(
    data: *const u8,
    len: usize,
    has_prefix: bool,
    context: *mut c_void,
    emit: Emit,
) -> Checkpoint {
    if len == 0 || data.is_null() || len > isize::MAX as usize {
        return Checkpoint::default();
    }
    // SAFETY: caller lends the contiguous suffix only for this synchronous scan.
    let Ok(source) = str::from_utf8(unsafe { slice::from_raw_parts(data, len) }) else {
        return Checkpoint::default();
    };
    parse(source, has_prefix, |kind, detail, fields| {
        // SAFETY: all fields live until the synchronous callback returns.
        unsafe { emit(context, kind, detail, fields.as_ptr(), fields.len()) };
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reparse_starts_before_an_unfinished_table_or_fence() {
        for suffix in [
            "A | B\n--- | ---\na | b\n",
            "~~~rs\nlet x = 1;\n~~~",
            "body\r\nstill writing",
        ] {
            let prefix = "# 项目\r\n";
            let source = format!("{prefix}{suffix}");
            let checkpoint = parse(&source, false, |_, _, _| {});
            assert_eq!(checkpoint.stable_blocks, 1);
            assert_eq!(checkpoint.restart_byte, prefix.len());
        }
        // A non-terminated delimiter can still turn the header back into a
        // continuation of the preceding paragraph, so keep that paragraph too.
        let partial = "# 项目\nprose\nA | B\n--- | ---";
        let checkpoint = parse(partial, false, |_, _, _| {});
        assert_eq!(checkpoint.stable_blocks, 1);
        assert_eq!(checkpoint.restart_byte, "# 项目\n".len());
    }

    #[test]
    fn escaped_pipes_do_not_make_columns_and_short_rows_stay_compact() {
        assert_eq!(cells(r"| a\|b | \| |").unwrap(), ["a|b", "|"]);
        let mut events = vec![];
        parse(
            "A|B|C\n:-|:-:|-:\na|b\n- tail\n\n",
            false,
            |kind, detail, fields| {
                events.push((kind, detail, fields.len()));
            },
        );
        assert_eq!(
            events,
            [
                (Kind::Table, 0, 3),
                (Kind::Row, 3, 3),
                (Kind::Row, 3, 2),
                (Kind::List, 0, 2),
            ]
        );
    }

    #[test]
    fn tables_bound_padding_and_preserve_overflow_as_text() {
        let wide = "|x".repeat(MAX_COLUMNS + 1);
        assert!(cells(&wide).is_none());
        let rows = MAX_TABLE_CELLS / MAX_COLUMNS;
        let source = format!(
            "{}\n{}\n{}",
            "|h".repeat(MAX_COLUMNS),
            "|-".repeat(MAX_COLUMNS),
            "|r\n".repeat(rows)
        );
        let mut output = Vec::new();
        parse(&source, false, |kind, _, _| output.push(kind));
        assert_eq!(output.iter().filter(|k| **k == Kind::Row).count(), rows);
        assert_eq!(output.last(), Some(&Kind::Text));
    }
}
