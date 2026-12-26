use std::collections::HashMap;
use std::error::Error;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const INPUT_LIMIT: usize = 2 * 1024 * 1024;
const LINE_LIMIT: usize = 2 * 1024 * 1024;
const ACTIVITY_LIMIT: usize = 32 * 1024;
const OUTPUT_LIMIT: usize = 8 * 1024 * 1024;
const LATEST_TAIL_LIMIT: u64 = 32 * 1024 * 1024;

type RolloutResult<T> = Result<T, Box<dyn Error>>;

#[derive(Debug)]
enum JsonValue {
    Null,
    Bool,
    Number(String),
    String(String),
    Array,
    Object(Vec<(String, JsonValue)>),
}

struct JsonParser<'a> {
    input: &'a [u8],
    offset: usize,
    depth: usize,
}

// Rollout JSONL also contains large message and tool-output records. Check
// the structured event kind without materializing those records as a tree.
// Searching the raw line for "token_count" is insufficient because prompts
// and tool output can contain that word too.
fn skip_json_string<'a>(input: &'a [u8], offset: &mut usize) -> Option<&'a [u8]> {
    if input.get(*offset) != Some(&b'"') {
        return None;
    }
    *offset += 1;
    let start = *offset;
    let mut end = start;
    while let Some(&byte) = input.get(*offset) {
        *offset += 1;
        match byte {
            b'"' => return Some(&input[start..end]),
            b'\\' => {
                let escape = *input.get(*offset)?;
                *offset += 1;
                if escape == b'u' {
                    let digits = input.get(*offset..offset.checked_add(4)?)?;
                    if !digits.iter().all(u8::is_ascii_hexdigit) {
                        return None;
                    }
                    *offset += 4;
                } else if !matches!(
                    escape,
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't'
                ) {
                    return None;
                }
                end = *offset;
            }
            byte if byte < 0x20 => return None,
            _ => end = *offset,
        }
    }
    None
}

fn skip_json_space(input: &[u8], offset: &mut usize) {
    while matches!(input.get(*offset), Some(b' ' | b'\n' | b'\r' | b'\t')) {
        *offset += 1;
    }
}

fn skip_json_value(input: &[u8], offset: &mut usize, depth: usize) -> bool {
    if depth >= 64 {
        return false;
    }
    skip_json_space(input, offset);
    match input.get(*offset) {
        Some(b'"') => skip_json_string(input, offset).is_some(),
        Some(b'{' | b'[') => {
            let object = input[*offset] == b'{';
            *offset += 1;
            skip_json_space(input, offset);
            let close = if object { b'}' } else { b']' };
            if input.get(*offset) == Some(&close) {
                *offset += 1;
                return true;
            }
            loop {
                if object {
                    if skip_json_string(input, offset).is_none() {
                        return false;
                    }
                    skip_json_space(input, offset);
                    if input.get(*offset) != Some(&b':') {
                        return false;
                    }
                    *offset += 1;
                }
                if !skip_json_value(input, offset, depth + 1) {
                    return false;
                }
                skip_json_space(input, offset);
                match input.get(*offset) {
                    Some(byte) if *byte == close => {
                        *offset += 1;
                        return true;
                    }
                    Some(b',') => {
                        *offset += 1;
                        skip_json_space(input, offset);
                    }
                    _ => return false,
                }
            }
        }
        Some(_) => {
            let start = *offset;
            while !matches!(
                input.get(*offset),
                None | Some(b' ' | b'\n' | b'\r' | b'\t' | b',' | b']' | b'}')
            ) {
                *offset += 1;
            }
            *offset > start
        }
        None => false,
    }
}

fn event_type<'a>(input: &'a [u8], offset: &mut usize) -> Option<&'a [u8]> {
    skip_json_space(input, offset);
    if input.get(*offset) != Some(&b'{') {
        return None;
    }
    *offset += 1;
    loop {
        skip_json_space(input, offset);
        if input.get(*offset) == Some(&b'}') {
            return None;
        }
        let key = skip_json_string(input, offset)?;
        skip_json_space(input, offset);
        if input.get(*offset) != Some(&b':') {
            return None;
        }
        *offset += 1;
        skip_json_space(input, offset);
        if key == b"type" {
            return skip_json_string(input, offset);
        }
        if !skip_json_value(input, offset, 1) {
            return None;
        }
        skip_json_space(input, offset);
        match input.get(*offset) {
            Some(b',') => *offset += 1,
            Some(b'}') => return None,
            _ => return None,
        }
    }
}

fn is_rollout_event(line: &[u8]) -> bool {
    let mut offset = 0;
    skip_json_space(line, &mut offset);
    if line.get(offset) != Some(&b'{') {
        return false;
    }
    offset += 1;
    let mut kind = None;
    let mut payload_kind = None;
    loop {
        skip_json_space(line, &mut offset);
        if line.get(offset) == Some(&b'}') {
            break;
        }
        let Some(key) = skip_json_string(line, &mut offset) else {
            return false;
        };
        skip_json_space(line, &mut offset);
        if line.get(offset) != Some(&b':') {
            return false;
        }
        offset += 1;
        if key == b"type" {
            kind = skip_json_string(line, &mut offset);
            let Some(found) = kind else {
                return false;
            };
            if matches!(found, b"session_meta" | b"turn_context") {
                return true;
            }
            if found != b"event_msg" {
                return false;
            }
        } else if key == b"payload" {
            let mut payload_offset = offset;
            payload_kind = event_type(line, &mut payload_offset);
            if !skip_json_value(line, &mut offset, 1) {
                return false;
            }
        } else if !skip_json_value(line, &mut offset, 1) {
            return false;
        }

        if kind == Some(b"event_msg") {
            if let Some(payload_kind) = payload_kind {
                return matches!(payload_kind, b"task_started" | b"token_count");
            }
        }
        skip_json_space(line, &mut offset);
        match line.get(offset) {
            Some(b',') => offset += 1,
            Some(b'}') => break,
            _ => return false,
        }
    }
    false
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a [u8]) -> Self {
        Self {
            input,
            offset: 0,
            depth: 0,
        }
    }

    fn parse(mut self) -> Option<JsonValue> {
        let value = self.value()?;
        self.space();
        (self.offset == self.input.len()).then_some(value)
    }

    fn value(&mut self) -> Option<JsonValue> {
        self.space();
        let byte = *self.input.get(self.offset)?;
        match byte {
            b'n' if self.take(b"null") => Some(JsonValue::Null),
            b't' if self.take(b"true") => Some(JsonValue::Bool),
            b'f' if self.take(b"false") => Some(JsonValue::Bool),
            b'"' => self.string().map(JsonValue::String),
            b'[' => self.array(),
            b'{' => self.object(),
            b'-' | b'0'..=b'9' => self.number().map(JsonValue::Number),
            _ => None,
        }
    }

    fn take(&mut self, expected: &[u8]) -> bool {
        if self.input.get(self.offset..self.offset + expected.len()) == Some(expected) {
            self.offset += expected.len();
            true
        } else {
            false
        }
    }

    fn space(&mut self) {
        while matches!(
            self.input.get(self.offset),
            Some(b' ' | b'\n' | b'\r' | b'\t')
        ) {
            self.offset += 1;
        }
    }

    fn string(&mut self) -> Option<String> {
        if self.input.get(self.offset) != Some(&b'"') {
            return None;
        }
        self.offset += 1;
        let mut result = String::new();
        while let Some(&byte) = self.input.get(self.offset) {
            self.offset += 1;
            match byte {
                b'"' => return Some(result),
                b'\\' => {
                    let escaped = *self.input.get(self.offset)?;
                    self.offset += 1;
                    match escaped {
                        b'"' => result.push('"'),
                        b'\\' => result.push('\\'),
                        b'/' => result.push('/'),
                        b'b' => result.push('\u{0008}'),
                        b'f' => result.push('\u{000c}'),
                        b'n' => result.push('\n'),
                        b'r' => result.push('\r'),
                        b't' => result.push('\t'),
                        b'u' => {
                            let end = self.offset.checked_add(4)?;
                            let code = u16::from_str_radix(
                                std::str::from_utf8(self.input.get(self.offset..end)?).ok()?,
                                16,
                            )
                            .ok()?;
                            self.offset = end;
                            if let Some(character) = char::from_u32(code as u32) {
                                result.push(character);
                            } else {
                                result.push('\u{fffd}');
                            }
                        }
                        _ => return None,
                    }
                }
                byte if byte < 0x20 => return None,
                _ => {
                    let start = self.offset - 1;
                    let tail = &self.input[start..];
                    let character = std::str::from_utf8(tail).ok()?.chars().next()?;
                    result.push(character);
                    self.offset = start + character.len_utf8();
                }
            }
        }
        None
    }

    fn number(&mut self) -> Option<String> {
        let start = self.offset;
        if self.input.get(self.offset) == Some(&b'-') {
            self.offset += 1;
        }
        match self.input.get(self.offset) {
            Some(b'0') => self.offset += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.input.get(self.offset), Some(b'0'..=b'9')) {
                    self.offset += 1;
                }
            }
            _ => return None,
        }
        if self.input.get(self.offset) == Some(&b'.') {
            self.offset += 1;
            let before = self.offset;
            while matches!(self.input.get(self.offset), Some(b'0'..=b'9')) {
                self.offset += 1;
            }
            if before == self.offset {
                return None;
            }
        }
        if matches!(self.input.get(self.offset), Some(b'e' | b'E')) {
            self.offset += 1;
            if matches!(self.input.get(self.offset), Some(b'+' | b'-')) {
                self.offset += 1;
            }
            let before = self.offset;
            while matches!(self.input.get(self.offset), Some(b'0'..=b'9')) {
                self.offset += 1;
            }
            if before == self.offset {
                return None;
            }
        }
        std::str::from_utf8(self.input.get(start..self.offset)?)
            .ok()
            .map(str::to_owned)
    }

    fn array(&mut self) -> Option<JsonValue> {
        if self.depth >= 64 {
            return None;
        }
        self.offset += 1;
        self.depth += 1;
        let mut values = Vec::new();
        self.space();
        if self.input.get(self.offset) == Some(&b']') {
            self.offset += 1;
            self.depth -= 1;
            return Some(JsonValue::Array);
        }
        loop {
            values.push(self.value()?);
            self.space();
            match self.input.get(self.offset) {
                Some(b',') => self.offset += 1,
                Some(b']') => {
                    self.offset += 1;
                    self.depth -= 1;
                    return Some(JsonValue::Array);
                }
                _ => return None,
            }
        }
    }

    fn object(&mut self) -> Option<JsonValue> {
        if self.depth >= 64 {
            return None;
        }
        self.offset += 1;
        self.depth += 1;
        let mut values = Vec::new();
        self.space();
        if self.input.get(self.offset) == Some(&b'}') {
            self.offset += 1;
            self.depth -= 1;
            return Some(JsonValue::Object(values));
        }
        loop {
            self.space();
            let key = self.string()?;
            self.space();
            if self.input.get(self.offset) != Some(&b':') {
                return None;
            }
            self.offset += 1;
            values.push((key, self.value()?));
            self.space();
            match self.input.get(self.offset) {
                Some(b',') => self.offset += 1,
                Some(b'}') => {
                    self.offset += 1;
                    self.depth -= 1;
                    return Some(JsonValue::Object(values));
                }
                _ => return None,
            }
        }
    }
}

fn object<'a>(value: &'a JsonValue, key: &str) -> Option<&'a JsonValue> {
    match value {
        JsonValue::Object(fields) => fields
            .iter()
            .rev()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value),
        _ => None,
    }
}

fn string(value: Option<&JsonValue>) -> Option<&str> {
    match value {
        Some(JsonValue::String(value)) => Some(value),
        _ => None,
    }
}

fn integer(value: Option<&JsonValue>) -> Option<i64> {
    match value {
        Some(JsonValue::Number(value)) => value.parse().ok(),
        _ => None,
    }
}

fn number(value: Option<&JsonValue>) -> Option<f64> {
    match value {
        Some(JsonValue::Number(value)) => value.parse().ok(),
        _ => None,
    }
}

fn rfc3339(value: &str) -> Option<f64> {
    let bytes = value.as_bytes();
    if bytes.len() < 20
        || bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || !matches!(bytes.get(10), Some(b'T' | b't' | b' '))
        || bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
    {
        return None;
    }
    let digits = |start: usize, count: usize| -> Option<i32> {
        let bytes = bytes.get(start..start + count)?;
        if !bytes.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(bytes).ok()?.parse().ok()
    };
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut index = 19;
    let mut fraction = 0.0;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while matches!(bytes.get(index), Some(b'0'..=b'9')) {
            index += 1;
        }
        if start == index {
            return None;
        }
        let digits = std::str::from_utf8(bytes.get(start..index)?).ok()?;
        fraction = format!("0.{digits}").parse().ok()?;
    }
    let offset = match bytes.get(index) {
        Some(b'Z' | b'z') | None => 0.0,
        Some(b'+' | b'-') => {
            let sign = if bytes[index] == b'+' { 1.0 } else { -1.0 };
            let hour = digits(index + 1, 2)? as f64;
            let minute = if bytes.get(index + 3) == Some(&b':') {
                digits(index + 4, 2)? as f64
            } else {
                digits(index + 3, 2)? as f64
            };
            sign * (hour * 3600.0 + minute * 60.0)
        }
        _ => return None,
    };
    let days = days_from_civil(year, month as u32, day as u32)? as f64;
    Some(
        days * 86_400.0 + hour as f64 * 3600.0 + minute as f64 * 60.0 + second as f64 + fraction
            - offset,
    )
}

fn days_from_civil(year: i32, month: u32, day: u32) -> Option<i64> {
    if day == 0 || month == 0 || month > 12 {
        return None;
    }
    let year = year - i32::from(month <= 2);
    let era = (year as i64).div_euclid(400);
    let year_of_era = (year as i64).rem_euclid(400);
    let month = month as i64;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    Some(era * 146_097 + day_of_era - 719_468)
}

#[derive(Clone)]
struct ThreadInput {
    id: String,
    path: String,
    forked: bool,
    created_at: Option<f64>,
}

struct Activity {
    date: f64,
    model: String,
    turn: String,
}

#[derive(Clone)]
struct Usage {
    date: f64,
    model: String,
    total: i64,
    input: Option<i64>,
    cached: Option<i64>,
    written: Option<i64>,
    output: Option<i64>,
}

struct QuotaWindow {
    name: String,
    used: f64,
    reset: Option<f64>,
}

struct Summary {
    activity: Vec<Activity>,
    usage: Vec<Usage>,
    quota_stamp: Option<f64>,
    quota: Vec<QuotaWindow>,
    latest_model: Option<String>,
    latest_effort: Option<String>,
    latest_total: Option<i64>,
    context_window: Option<i64>,
    last_usage: Option<Usage>,
    total_usage: Option<Usage>,
    has_gap: bool,
}

fn seek_latest_tail<R: BufRead + Read + Seek>(reader: &mut R, limit: u64) -> std::io::Result<bool> {
    let length = reader.seek(SeekFrom::End(0))?;
    if length <= limit {
        reader.seek(SeekFrom::Start(0))?;
        return Ok(false);
    }
    let start = length - limit;
    reader.seek(SeekFrom::Start(start))?;
    let starts_at_record = if start == 0 {
        true
    } else {
        reader.seek(SeekFrom::Start(start - 1))?;
        let mut previous = [0; 1];
        reader.read_exact(&mut previous)?;
        previous[0] == b'\n'
    };
    reader.seek(SeekFrom::Start(start))?;
    if !starts_at_record {
        loop {
            let buffer = reader.fill_buf()?;
            if buffer.is_empty() {
                break;
            }
            if let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
                reader.consume(end + 1);
                break;
            }
            let consumed = buffer.len();
            reader.consume(consumed);
        }
    }
    Ok(true)
}

impl Summary {
    fn new() -> Self {
        Self {
            activity: Vec::new(),
            usage: Vec::new(),
            quota_stamp: None,
            quota: Vec::new(),
            latest_model: None,
            latest_effort: None,
            latest_total: None,
            context_window: None,
            last_usage: None,
            total_usage: None,
            has_gap: false,
        }
    }
}

fn usage(value: Option<&JsonValue>) -> Option<Usage> {
    let value = value?;
    Some(Usage {
        date: 0.0,
        model: String::new(),
        total: integer(object(value, "total_tokens"))?,
        input: integer(object(value, "input_tokens")),
        cached: integer(object(value, "cached_input_tokens")),
        written: integer(object(value, "cache_write_input_tokens")),
        output: integer(object(value, "output_tokens")),
    })
}

fn parse_thread(
    thread: &ThreadInput,
    cancelled: &dyn Fn() -> bool,
    latest_only: bool,
) -> RolloutResult<Summary> {
    let metadata = fs::symlink_metadata(&thread.path)?;
    if !metadata.file_type().is_file() {
        return Err("rollout 路径必须是普通文件。".into());
    }
    #[cfg(unix)]
    let file = {
        use std::os::unix::fs::OpenOptionsExt;
        File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&thread.path)?
    };
    #[cfg(not(unix))]
    let file = File::open(&thread.path)?;
    if !file.metadata()?.is_file() {
        return Err("rollout 路径必须是普通文件。".into());
    }
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut summary = Summary::new();
    if latest_only && seek_latest_tail(&mut reader, LATEST_TAIL_LIMIT)? {
        summary.has_gap = true;
    }
    let mut current_model = String::from("未标记模型");
    let mut previous_total: Option<i64> = None;
    let mut previous_usage: Option<Usage> = None;
    let mut previous_turn: Option<String> = None;
    let mut in_own_segment = !thread.forked;
    let mut activity_index: HashMap<String, usize> = HashMap::new();
    let mut line = Vec::with_capacity(64 * 1024);

    loop {
        line.clear();
        let mut too_long = false;
        let complete;
        loop {
            if cancelled() {
                return Err("已取消".into());
            }
            let buffer = reader.fill_buf()?;
            if buffer.is_empty() {
                complete = !line.is_empty();
                break;
            }
            if let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
                if !too_long {
                    if line.len() + end <= LINE_LIMIT {
                        line.extend_from_slice(&buffer[..end]);
                    } else {
                        too_long = true;
                    }
                }
                reader.consume(end + 1);
                complete = true;
                break;
            }
            if !too_long {
                if line.len() + buffer.len() <= LINE_LIMIT {
                    line.extend_from_slice(buffer);
                } else {
                    too_long = true;
                }
            }
            let consumed = buffer.len();
            reader.consume(consumed);
        }
        if !complete {
            break;
        }
        if too_long || line.is_empty() {
            continue;
        }
        if !is_rollout_event(&line) {
            continue;
        }
        let Some(root) = JsonParser::new(&line).parse() else {
            continue;
        };
        let Some(kind) = string(object(&root, "type")) else {
            continue;
        };
        let Some(payload) = object(&root, "payload") else {
            continue;
        };
        let Some(timestamp) = string(object(&root, "timestamp")) else {
            continue;
        };
        let Some(date) = rfc3339(timestamp) else {
            continue;
        };

        if kind == "session_meta" {
            if let Some(id) = string(object(payload, "id")) {
                in_own_segment = id == thread.id;
            }
            if object(payload, "forked_from_id").is_some()
                || object(payload, "forked_from_thread_id").is_some()
            {
                summary.has_gap = true;
            }
            continue;
        }
        let event = string(object(payload, "type"));
        if !(kind == "turn_context"
            || (kind == "event_msg" && matches!(event, Some("task_started" | "token_count"))))
            || !in_own_segment
            || (thread.forked && thread.created_at.is_some_and(|created| date < created))
        {
            continue;
        }

        if kind == "turn_context" || event == Some("task_started") {
            let Some(turn) = string(object(payload, "turn_id")) else {
                continue;
            };
            let turn = turn.to_owned();
            previous_turn = Some(turn.clone());
            let model = string(object(payload, "model"));
            if let Some(model) = model {
                current_model = model.to_owned();
                summary.latest_model = Some(current_model.clone());
                summary.latest_effort = string(object(payload, "effort")).map(str::to_owned);
                if let Some(index) = activity_index.get(&turn).copied() {
                    summary.activity[index].model = current_model.clone();
                }
            } else if event == Some("task_started") {
                current_model = String::from("未标记模型");
            }
            if let Some(index) = activity_index.get(&turn).copied() {
                if current_model != "未标记模型" {
                    summary.activity[index].model = current_model.clone();
                }
            } else if summary.activity.len() < ACTIVITY_LIMIT {
                activity_index.insert(turn.clone(), summary.activity.len());
                summary.activity.push(Activity {
                    date,
                    model: current_model.clone(),
                    turn,
                });
            } else {
                summary.has_gap = true;
            }
            continue;
        }

        if event != Some("token_count") {
            continue;
        }
        if let Some(limits) = object(payload, "rate_limits") {
            let mut windows = Vec::new();
            for name in ["primary", "secondary"] {
                let Some(window) = object(limits, name) else {
                    continue;
                };
                let Some(percent) = number(object(window, "used_percent")) else {
                    continue;
                };
                let minutes = integer(object(window, "window_minutes"))
                    .or_else(|| integer(object(window, "window_duration_mins")));
                let label = minutes
                    .map(|value| {
                        if value % 1440 == 0 {
                            format!("{} 天", value / 1440)
                        } else if value % 60 == 0 {
                            format!("{} 小时", value / 60)
                        } else {
                            format!("{value} 分钟")
                        }
                    })
                    .unwrap_or_else(|| name.to_owned());
                let reset = number(object(window, "resets_at"));
                windows.push(QuotaWindow {
                    name: label,
                    used: percent,
                    reset,
                });
            }
            if !windows.is_empty() {
                summary.quota_stamp = Some(date);
                summary.quota = windows;
            }
        }
        let Some(info) = object(payload, "info") else {
            continue;
        };
        let Some(total) = usage(object(info, "total_token_usage")) else {
            continue;
        };
        let last = usage(object(info, "last_token_usage"));
        let total_usage = Usage {
            date,
            model: current_model.clone(),
            ..total
        };
        summary.total_usage = Some(total_usage.clone());
        summary.last_usage = last.map(|value| Usage {
            date,
            model: current_model.clone(),
            ..value
        });
        if let Some(window) = integer(object(info, "model_context_window")) {
            if window > 0 {
                summary.context_window = Some(window);
            }
        }
        let initial = previous_total.is_none();
        let delta = total.total - previous_total.unwrap_or(0);
        if delta == 0 {
            continue;
        }
        let base_input = previous_usage.as_ref().and_then(|value| value.input);
        let base_cached = previous_usage.as_ref().and_then(|value| value.cached);
        let base_written = previous_usage.as_ref().and_then(|value| value.written);
        let base_output = previous_usage.as_ref().and_then(|value| value.output);
        previous_total = Some(total.total);
        previous_usage = Some(total_usage);
        summary.latest_total = Some(total.total);
        if delta < 0 {
            summary.has_gap = true;
            continue;
        }
        let sample = if initial
            && (summary
                .last_usage
                .as_ref()
                .is_none_or(|value| value.total != total.total)
                || summary.has_gap)
        {
            summary.has_gap = true;
            let Some(last) = summary.last_usage.as_ref() else {
                continue;
            };
            if last.total <= 0 {
                continue;
            }
            Usage {
                date,
                model: current_model.clone(),
                total: last.total,
                input: last.input,
                cached: last.cached,
                written: last.written,
                output: last.output,
            }
        } else {
            let difference = |value: Option<i64>, old: Option<i64>| -> Option<i64> {
                let old = if initial { 0 } else { old? };
                value.filter(|value| *value >= old).map(|value| value - old)
            };
            Usage {
                date,
                model: current_model.clone(),
                total: delta,
                input: difference(total.input, base_input),
                cached: difference(total.cached, base_cached),
                written: difference(total.written, base_written),
                output: difference(total.output, base_output),
            }
        };
        summary.usage.push(sample);
        if let Some(turn) = previous_turn.clone() {
            if !activity_index.contains_key(&turn) && summary.activity.len() < ACTIVITY_LIMIT {
                activity_index.insert(turn.clone(), summary.activity.len());
                summary.activity.push(Activity {
                    date,
                    model: current_model.clone(),
                    turn,
                });
            } else if !activity_index.contains_key(&turn) {
                summary.has_gap = true;
            }
        }
    }
    Ok(summary)
}

fn escape(output: &mut String, value: &str) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            character if character < ' ' => {
                output.push_str(&format!("\\u{:04x}", character as u32))
            }
            _ => output.push(character),
        }
    }
    output.push('"');
}

fn optional_number(output: &mut String, value: Option<i64>) {
    match value {
        Some(value) => output.push_str(&value.to_string()),
        None => output.push_str("null"),
    }
}

fn optional_string(output: &mut String, value: Option<&str>) {
    match value {
        Some(value) => escape(output, value),
        None => output.push_str("null"),
    }
}

fn write_usage(output: &mut String, value: &Usage) {
    output.push_str("{\"date\":");
    output.push_str(&value.date.to_string());
    output.push_str(",\"model\":");
    escape(output, &value.model);
    output.push_str(",\"total\":");
    output.push_str(&value.total.to_string());
    output.push_str(",\"input\":");
    optional_number(output, value.input);
    output.push_str(",\"cached\":");
    optional_number(output, value.cached);
    output.push_str(",\"written\":");
    optional_number(output, value.written);
    output.push_str(",\"output\":");
    optional_number(output, value.output);
    output.push('}');
}

fn write_summary(output: &mut String, id: &str, summary: &Summary) {
    output.push_str("{\"id\":");
    escape(output, id);
    output.push_str(",\"activity\":[");
    for (index, value) in summary.activity.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        output.push_str("{\"date\":");
        output.push_str(&value.date.to_string());
        output.push_str(",\"model\":");
        escape(output, &value.model);
        output.push_str(",\"turn\":");
        escape(output, &value.turn);
        output.push('}');
    }
    output.push_str("],\"usage\":[");
    for (index, value) in summary.usage.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        write_usage(output, value);
    }
    output.push_str("],\"quotaStamp\":");
    match summary.quota_stamp {
        Some(value) => output.push_str(&value.to_string()),
        None => output.push_str("null"),
    }
    output.push_str(",\"quota\":[");
    for (index, value) in summary.quota.iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        output.push_str("{\"name\":");
        escape(output, &value.name);
        output.push_str(",\"used\":");
        output.push_str(&value.used.to_string());
        output.push_str(",\"reset\":");
        match value.reset {
            Some(value) => output.push_str(&value.to_string()),
            None => output.push_str("null"),
        }
        output.push('}');
    }
    output.push_str("],\"latestModel\":");
    optional_string(output, summary.latest_model.as_deref());
    output.push_str(",\"latestEffort\":");
    optional_string(output, summary.latest_effort.as_deref());
    output.push_str(",\"latestTotal\":");
    optional_number(output, summary.latest_total);
    output.push_str(",\"contextWindow\":");
    optional_number(output, summary.context_window);
    output.push_str(",\"lastUsage\":");
    match summary.last_usage.as_ref() {
        Some(value) => write_usage(output, value),
        None => output.push_str("null"),
    }
    output.push_str(",\"totalUsage\":");
    match summary.total_usage.as_ref() {
        Some(value) => write_usage(output, value),
        None => output.push_str("null"),
    }
    output.push_str(",\"hasGap\":");
    output.push_str(if summary.has_gap { "true" } else { "false" });
    output.push('}');
}

fn fields(input: &[u8]) -> RolloutResult<Vec<Vec<u8>>> {
    let mut values = Vec::new();
    let mut offset = 0;
    while offset < input.len() {
        let colon = input[offset..]
            .iter()
            .position(|byte| *byte == b':')
            .ok_or("rollout 输入长度前缀无效。")?
            + offset;
        if colon == offset
            || colon - offset > 10
            || !input[offset..colon].iter().all(u8::is_ascii_digit)
        {
            return Err("rollout 输入长度前缀无效。".into());
        }
        let size: usize = std::str::from_utf8(&input[offset..colon])?.parse()?;
        let start = colon + 1;
        let end = start.checked_add(size).ok_or("rollout 输入过大。")?;
        if end > input.len() {
            return Err("rollout 输入长度超出范围。".into());
        }
        values.push(input[start..end].to_vec());
        offset = end;
    }
    Ok(values)
}

pub fn run(input: &mut dyn Read, project: &Path) -> RolloutResult<Vec<u8>> {
    let _ = project;
    run_cancellable(input, &|| false)
}

/// The desktop reader cancels superseded scans even inside a very long JSONL line.
pub fn run_cancellable(
    input: &mut dyn Read,
    cancelled: &dyn Fn() -> bool,
) -> RolloutResult<Vec<u8>> {
    run_cancellable_mode(input, cancelled, false)
}

/// Read recent usage for the active conversation without rescanning an
/// arbitrarily large historical rollout on every open.
pub fn run_latest_cancellable(
    input: &mut dyn Read,
    cancelled: &dyn Fn() -> bool,
) -> RolloutResult<Vec<u8>> {
    run_cancellable_mode(input, cancelled, true)
}

fn run_cancellable_mode(
    input: &mut dyn Read,
    cancelled: &dyn Fn() -> bool,
    latest_only: bool,
) -> RolloutResult<Vec<u8>> {
    let mut bytes = Vec::new();
    input
        .take((INPUT_LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > INPUT_LIMIT {
        return Err("rollout 输入超出限制。".into());
    }
    let values = fields(&bytes)?;
    if values.len() % 4 != 0 {
        return Err("rollout 输入字段不完整。".into());
    }
    let mut output = String::from("[");
    let mut first = true;
    for fields in values.chunks_exact(4) {
        let id = std::str::from_utf8(&fields[0])?;
        let path = std::str::from_utf8(&fields[1])?;
        let forked = std::str::from_utf8(&fields[2])? == "1";
        let created_at = std::str::from_utf8(&fields[3])
            .ok()
            .and_then(|value| value.parse().ok());
        let thread = ThreadInput {
            id: id.to_owned(),
            path: path.to_owned(),
            forked,
            created_at,
        };
        if cancelled() {
            return Err("已取消".into());
        }
        let summary = parse_thread(&thread, cancelled, latest_only)?;
        if !first {
            output.push(',');
        }
        first = false;
        write_summary(&mut output, id, &summary);
        if output.len() > OUTPUT_LIMIT {
            return Err("rollout 输出超出限制。".into());
        }
    }
    output.push(']');
    Ok(output.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dates_with_fraction_and_offset() {
        let a = rfc3339("1970-01-01T00:00:00Z").unwrap();
        let b = rfc3339("1970-01-01T01:00:00+01:00").unwrap();
        assert_eq!(a, b);
        assert_eq!(rfc3339("2025-01-01T00:00:00.500Z").unwrap().fract(), 0.5);
    }

    #[test]
    fn parses_nested_json() {
        let value = JsonParser::new(br#"{"payload":{"type":"token_count","n":3}}"#)
            .parse()
            .unwrap();
        assert_eq!(
            string(object(object(&value, "payload").unwrap(), "type")),
            Some("token_count")
        );
        assert_eq!(
            integer(object(object(&value, "payload").unwrap(), "n")),
            Some(3)
        );
    }

    #[test]
    fn rollout_prefilter_uses_structured_types_and_skips_unrelated_payloads() {
        assert!(is_rollout_event(
            br#"{"timestamp":"2026-01-01T00:00:00Z","type":"turn_context","payload":{"model":"gpt-5"}}"#
        ));
        assert!(is_rollout_event(
            br#"{"timestamp":"2026-01-01T00:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{}}}"#
        ));
        assert!(is_rollout_event(
            br#"{"payload":{"type":"task_started"},"type":"event_msg"}"#
        ));

        let mut unrelated = br#"{"payload":{"text":""#.to_vec();
        unrelated.extend(std::iter::repeat_n(b'x', 128 * 1024));
        unrelated.extend_from_slice(
            br#" token_count total_token_usage ","items":[{"deep":[1,true,null]}]},"type":"response_item"}"#,
        );
        assert!(!is_rollout_event(&unrelated));

        assert!(!is_rollout_event(
            br#"{"type":"event_msg","payload":{"type":"response_item","text":"token_count"}}"#
        ));
        assert!(!is_rollout_event(
            br#"{"type":"response_item","payload":{"type":"token_count"}}"#
        ));
        assert!(!is_rollout_event(br#"{"not_type":"token_count"}"#));
    }

    #[test]
    fn latest_tail_starts_at_a_jsonl_record_boundary() {
        let mut starts_at_boundary = BufReader::new(std::io::Cursor::new(b"old\nnew\n"));
        assert!(seek_latest_tail(&mut starts_at_boundary, 4).unwrap());
        let mut remaining = String::new();
        starts_at_boundary.read_to_string(&mut remaining).unwrap();
        assert_eq!(remaining, "new\n");

        let mut starts_mid_record = BufReader::new(std::io::Cursor::new(b"old\nnewest\n"));
        assert!(seek_latest_tail(&mut starts_mid_record, 8).unwrap());
        let mut remaining = String::new();
        starts_mid_record.read_to_string(&mut remaining).unwrap();
        assert_eq!(remaining, "newest\n");
    }
}
