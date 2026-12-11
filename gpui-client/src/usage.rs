//! A local usage ledger built from Codex and Claude session logs.
use crate::{
    appearance::{Colors, button},
    input::{InputEvent, InputMode, TextInput},
};
use gpui::{prelude::*, *};
use jiff::{Timestamp, ToSpan, Zoned, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::{Path as FsPath, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::SystemTime,
};

#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Count {
    total: u64,
    input: u64,
    cached: u64,
    written: u64,
    output: u64,
    complete: bool,
}
impl Count {
    fn codex(v: &Value) -> Option<Self> {
        let total = v["total_tokens"].as_u64()?;
        let input = v["input_tokens"].as_u64();
        let output = v["output_tokens"].as_u64();
        let cached = v["cached_input_tokens"]
            .as_u64()
            .or_else(|| v["cache_read_input_tokens"].as_u64());
        let written = v["cache_creation_input_tokens"].as_u64().unwrap_or(0);
        let normal = input
            .unwrap_or(0)
            .saturating_sub(cached.unwrap_or(0))
            .saturating_sub(written);
        Some(Self {
            total,
            input: normal,
            cached: cached.unwrap_or(0),
            written,
            output: output.unwrap_or(0),
            complete: input
                .zip(cached)
                .is_some_and(|(i, c)| i >= c.saturating_add(written))
                && output.is_some(),
        })
    }
    fn claude(v: &Value) -> Option<Self> {
        let input = v["input_tokens"].as_u64()?;
        let output = v["output_tokens"].as_u64()?;
        let cached = v["cache_read_input_tokens"].as_u64().unwrap_or(0);
        let written = v["cache_creation_input_tokens"].as_u64().unwrap_or(0);
        Some(Self {
            total: input
                .saturating_add(cached)
                .saturating_add(written)
                .saturating_add(output),
            input,
            cached,
            written,
            output,
            complete: true,
        })
    }
    fn delta(self, old: Self) -> Option<Self> {
        Some(Self {
            total: self.total.checked_sub(old.total)?,
            input: self.input.saturating_sub(old.input),
            cached: self.cached.saturating_sub(old.cached),
            written: self.written.saturating_sub(old.written),
            output: self.output.saturating_sub(old.output),
            complete: self.complete
                && old.complete
                && self.input >= old.input
                && self.cached >= old.cached
                && self.written >= old.written
                && self.output >= old.output,
        })
    }
    fn add(&mut self, n: Self) {
        let was_empty = self.total == 0;
        self.total += n.total;
        self.input += n.input;
        self.cached += n.cached;
        self.written += n.written;
        self.output += n.output;
        self.complete = if was_empty {
            n.complete
        } else {
            self.complete && n.complete
        };
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Agent {
    Codex,
    Claude,
}
impl Agent {
    fn label(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude Code",
        }
    }
}
#[derive(Clone)]
struct Record {
    id: String,
    session: String,
    project: PathBuf,
    agent: Agent,
    model: String,
    day: Date,
    hour: u8,
    count: Count,
    has_usage: bool,
}
#[derive(Clone)]
struct QuotaWindow {
    name: String,
    used: f64,
    reset: Option<Timestamp>,
}
#[derive(Clone)]
struct QuotaSnapshot {
    stamp: Timestamp,
    windows: Vec<QuotaWindow>,
}
#[derive(Default)]
pub struct UsageReport {
    records: Vec<Record>,
    rates: BTreeMap<String, Rate>,
    skipped: usize,
    quota: Option<QuotaSnapshot>,
}

#[derive(Clone, Copy, Deserialize, Serialize, Default)]
struct Rate {
    input: f64,
    cached: f64,
    written: f64,
    output: f64,
}
impl Rate {
    fn new([input, cached, written, output]: [f64; 4]) -> Self {
        Self {
            input,
            cached,
            written,
            output,
        }
    }
    fn values(self) -> [f64; 4] {
        [self.input, self.cached, self.written, self.output]
    }
    fn valid(self) -> bool {
        self.values().iter().all(|v| v.is_finite() && *v >= 0.)
    }
    fn usd(self, n: Count) -> Option<f64> {
        if !n.complete {
            return None;
        }
        let amount = (n.input as f64 * self.input
            + n.cached as f64 * self.cached
            + n.written as f64 * self.written
            + n.output as f64 * self.output)
            / 1e6;
        amount.is_finite().then_some(amount)
    }
}
fn catalog(model: &str) -> Option<Rate> {
    Some(Rate::new(match model {
        "gpt-6.2-astra" => [8., 0.4, 10., 40.],
        "gpt-6.2-sol" | "gpt-6.1-sol" => [2., 0.1, 2.5, 10.],
        "gpt-6.1-terra" => [1., 0.05, 1.25, 5.],
        "gpt-6-astra" => [10., 1., 12.5, 50.],
        "gpt-6-sol" => [2., 0.2, 2.5, 10.],
        "gpt-6-luna" => [0.1, 0.01, 0.125, 0.5],
        "gpt-5.6-sol" => [4., 0.4, 5., 20.],
        "gpt-5.6-terra" => [2., 0.2, 2.5, 12.],
        "gpt-5.6-luna" => [0.2, 0.02, 0.25, 1.2],
        "gpt-5.5" => [5., 0.5, 0., 30.],
        "gpt-5.4" => [2.5, 0.25, 0., 15.],
        "gpt-5.4-mini" => [0.75, 0.075, 0., 4.5],
        "gpt-5.3-codex" | "gpt-5.2-codex" => [1.75, 0.175, 0., 14.],
        _ => return None,
    }))
}
fn rate_path() -> Option<PathBuf> {
    std::env::var_os("NULLWAVE_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| Some(home()?.join("Library/Application Support/Nullwave")))
        .map(|p| p.join("model-rates.json"))
}
fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}
fn rates() -> BTreeMap<String, Rate> {
    if let Some(stored) = rate_path()
        .and_then(|p| fs::read(p).ok())
        .and_then(|v| serde_json::from_slice(&v).ok())
    {
        return stored;
    }
    if std::env::var_os("NULLWAVE_DATA_DIR").is_some() {
        return BTreeMap::new();
    }
    home()
        .and_then(|h| {
            plist::Value::from_file(h.join("Library/Preferences/local.nullwave.desktop.plist")).ok()
        })
        .and_then(|p| {
            serde_json::from_slice(p.as_dictionary()?.get("oneModelRateOverrides")?.as_data()?).ok()
        })
        .unwrap_or_default()
}

static MODEL_RATES: LazyLock<Mutex<BTreeMap<String, Rate>>> =
    LazyLock::new(|| Mutex::new(rates()));

fn cached_rates() -> BTreeMap<String, Rate> {
    MODEL_RATES
        .lock()
        .map(|rates| rates.clone())
        .unwrap_or_default()
}

fn cached_rate(model: &str) -> Option<Rate> {
    MODEL_RATES
        .lock()
        .ok()
        .and_then(|rates| rates.get(model).copied())
        .filter(|rate| rate.valid())
        .or_else(|| catalog(model))
}

/// Estimate USD for raw input and output counters, using cached pricing only.
pub(crate) fn session_cost(
    model: &str,
    input: Option<u64>,
    cached: Option<u64>,
    written: Option<u64>,
    output: Option<u64>,
) -> Option<f64> {
    let input = input?;
    let cached = cached?;
    let written = written?;
    let output = output?;
    let regular_input = input.checked_sub(cached)?.checked_sub(written)?;
    cached_rate(model)?.usd(Count {
        total: input.saturating_add(output),
        input: regular_input,
        cached,
        written,
        output,
        complete: true,
    })
}

struct Cached {
    stamp: (u64, SystemTime),
    cwd: Option<PathBuf>,
    rows: Option<Arc<Vec<Record>>>,
    quota: Option<QuotaSnapshot>,
}
static INDEX: LazyLock<Mutex<HashMap<PathBuf, Cached>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn json_files(root: &FsPath, output: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            json_files(&path, output)
        } else if kind.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
            output.push(path)
        }
    }
}
fn owner<'a>(cwd: &FsPath, projects: &'a [PathBuf]) -> Option<&'a PathBuf> {
    projects
        .iter()
        .filter(|p| cwd.starts_with(p))
        .max_by_key(|p| p.as_os_str().len())
}
fn local_bucket(time: &str, zone: &TimeZone) -> Option<(Date, u8)> {
    let local = time.parse::<Timestamp>().ok()?.to_zoned(zone.clone());
    Some((local.date(), local.hour() as u8))
}
fn quota_snapshot(payload: &Value, time: &str) -> Option<QuotaSnapshot> {
    let stamp = time.parse::<Timestamp>().ok()?;
    let limits = payload.get("rate_limits")?;
    let mut windows = Vec::new();
    for name in ["primary", "secondary"] {
        let Some(window) = limits.get(name) else {
            continue;
        };
        let Some(used) = window.get("used_percent").and_then(Value::as_f64) else {
            continue;
        };
        let minutes = window
            .get("window_minutes")
            .or_else(|| window.get("window_duration_mins"))
            .and_then(Value::as_i64);
        let label = minutes
            .map(|minutes| {
                if minutes % 1440 == 0 {
                    format!("{} 天", minutes / 1440)
                } else if minutes % 60 == 0 {
                    format!("{} 小时", minutes / 60)
                } else {
                    format!("{minutes} 分钟")
                }
            })
            .unwrap_or_else(|| name.to_owned());
        let reset = window
            .get("resets_at")
            .and_then(Value::as_f64)
            .and_then(|seconds| Timestamp::from_second(seconds as i64).ok());
        windows.push(QuotaWindow {
            name: label,
            used,
            reset,
        });
    }
    (!windows.is_empty()).then_some(QuotaSnapshot { stamp, windows })
}
fn record_id(file: &FsPath) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    stem.strip_prefix("rollout-")
        .and_then(|s| s.get(s.len().checked_sub(36)?..))
        .unwrap_or(&stem)
        .to_owned()
}
fn canonical(path: &FsPath) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

// Image/tool rows can be very large. Drop them while streaming without retaining their bytes.
fn next_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> std::io::Result<bool> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    line.clear();
    let count = (&mut *reader).take(LIMIT + 1).read_until(b'\n', line)?;
    if count == 0 {
        return Ok(false);
    }
    if count as u64 > LIMIT {
        if !line.ends_with(b"\n") {
            reader.skip_until(b'\n')?;
        }
        line.clear();
    }
    Ok(true)
}

fn scan(
    file: &FsPath,
    projects: &[PathBuf],
    claude: bool,
    zone: &TimeZone,
) -> std::io::Result<(Option<PathBuf>, Option<Vec<Record>>, Option<QuotaSnapshot>)> {
    let mut reader = BufReader::with_capacity(128 * 1024, File::open(file)?);
    let mut line = Vec::new();
    let mut cwd = None;
    let mut session = record_id(file);
    let mut own_segment = true;
    let mut forked_at = None;
    let mut model = String::from("未标记模型");
    let mut previous = None;
    let mut rows = Vec::new();
    let mut quota = None;
    while next_line(&mut reader, &mut line)? {
        let Ok(text) = std::str::from_utf8(&line) else {
            continue;
        };
        let interesting = if claude {
            cwd.is_none() || text.contains("\"usage\"")
        } else {
            text.contains("\"session_meta\"")
                || text.contains("\"token_count\"")
                || text.contains("\"turn_context\"")
                || text.contains("\"task_started\"")
        };
        if !interesting {
            continue;
        }
        let Ok(row) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        let p = &row["payload"];
        let kind = row["type"].as_str();
        let time = row["timestamp"].as_str().unwrap_or("");
        if !claude && kind == Some("session_meta") {
            own_segment = p["id"].as_str().is_none_or(|id| id == session);
            if !own_segment {
                continue;
            }
            if !p["forked_from_id"].is_null() || !p["forked_from_thread_id"].is_null() {
                forked_at = p["timestamp"]
                    .as_str()
                    .unwrap_or(time)
                    .parse::<Timestamp>()
                    .ok();
            }
        }
        if cwd.is_none() {
            let path = if claude {
                row["cwd"].as_str()
            } else if kind == Some("session_meta") && own_segment {
                p["cwd"].as_str()
            } else {
                None
            };
            if let Some(path) = path {
                let path = canonical(FsPath::new(path));
                let wanted = owner(&path, projects).is_some();
                cwd = Some(path);
                if !wanted {
                    return Ok((cwd, None, None));
                }
            }
        }
        let Some(cwd) = cwd.as_ref() else { continue };
        if !claude && kind == Some("event_msg") && p["type"] == "token_count" {
            if let Some(snapshot) = quota_snapshot(p, time) {
                if quota
                    .as_ref()
                    .is_none_or(|current: &QuotaSnapshot| snapshot.stamp > current.stamp)
                {
                    quota = Some(snapshot);
                }
            }
        }
        if !claude
            && own_segment
            && (kind == Some("turn_context")
                || kind == Some("event_msg") && p["type"] == "task_started")
        {
            if forked_at.is_some_and(|start| {
                time.parse::<Timestamp>().is_ok_and(|stamp| stamp < start)
            }) {
                continue;
            }
            if kind == Some("turn_context")
                && let Some(next_model) = p["model"].as_str()
            {
                model = next_model.to_owned();
            }
            let Some((day, hour)) = local_bucket(time, zone) else {
                continue;
            };
            let activity_id = p["turn_id"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| time.to_owned());
            rows.push(Record {
                id: format!("activity:{session}:{activity_id}"),
                session: format!("codex:{session}"),
                project: cwd.clone(),
                agent: Agent::Codex,
                model: model.clone(),
                day,
                hour,
                count: Count::default(),
                has_usage: false,
            });
            continue;
        }
        let (id, sample) = if claude {
            if kind != Some("assistant") {
                continue;
            }
            let m = &row["message"];
            let Some(count) = Count::claude(&m["usage"]) else {
                continue;
            };
            let Some(id) = m["id"].as_str().or_else(|| row["uuid"].as_str()) else {
                continue;
            };
            session = row["sessionId"].as_str().unwrap_or(&session).to_owned();
            model = m["model"].as_str().unwrap_or("未标记模型").to_owned();
            (format!("claude:{id}"), count)
        } else {
            if !own_segment {
                continue;
            }
            if kind == Some("turn_context") {
                if let Some(m) = p["model"].as_str() {
                    model = m.to_owned()
                }
                continue;
            }
            if kind != Some("event_msg") || p["type"] != "token_count" {
                continue;
            }
            let info = &p["info"];
            let Some(total) = Count::codex(&info["total_token_usage"]) else {
                continue;
            };
            let last = Count::codex(&info["last_token_usage"]);
            let old = previous.replace(total);
            if forked_at
                .is_some_and(|start| time.parse::<Timestamp>().is_ok_and(|stamp| stamp < start))
            {
                continue;
            }
            let sample = match old {
                Some(prior) if total.total == prior.total => continue,
                Some(prior) => total.delta(prior).or(last),
                None if last.is_some_and(|n| n.total == total.total) => Some(total),
                None => last,
            };
            let Some(sample) = sample else { continue };
            (format!("codex:{session}:{time}:{}", total.total), sample)
        };
        if sample.total == 0 {
            continue;
        }
        let Some((day, hour)) = local_bucket(time, zone) else {
            continue;
        };
        rows.push(Record {
            id,
            session: format!("{}:{session}", if claude { "claude" } else { "codex" }),
            project: cwd.clone(),
            agent: if claude { Agent::Claude } else { Agent::Codex },
            model: model.clone(),
            day,
            hour,
            count: sample,
            has_usage: true,
        });
    }
    Ok((cwd, Some(rows), quota))
}

impl UsageReport {
    pub fn load(projects: &[PathBuf]) -> Self {
        let mut report = Self {
            rates: cached_rates(),
            ..Default::default()
        };
        if projects.is_empty() {
            return report;
        }
        let projects: Vec<_> = projects.iter().map(|p| canonical(p)).collect();
        let codex = std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(home()?.join(".codex")));
        let claude = std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| Some(home()?.join(".claude")));
        let mut files = Vec::new();
        if let Some(root) = codex {
            for sub in ["sessions", "archived_sessions"] {
                json_files(&root.join(sub), &mut files)
            }
        }
        let n = files.len();
        if let Some(root) = claude {
            json_files(&root.join("projects"), &mut files)
        }
        report.index(&files, n, &projects);
        report
    }
    fn index(&mut self, files: &[PathBuf], claude_start: usize, projects: &[PathBuf]) {
        let zone = TimeZone::system();
        let mut dedup: HashMap<String, Record> = HashMap::new();
        for (i, file) in files.iter().enumerate() {
            let Ok(meta) = fs::metadata(file) else {
                continue;
            };
            let stamp = (
                meta.len(),
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            );
            let cached = INDEX.lock().ok().and_then(|cache| {
                let entry = cache.get(file)?;
                if entry.stamp != stamp {
                    return None;
                }
                if entry
                    .cwd
                    .as_ref()
                    .is_some_and(|cwd| owner(cwd, projects).is_none())
                {
                    return Some((None, None));
                }
                Some((entry.rows.clone(), entry.quota.clone()))
            });
            let (rows, quota) = match cached {
                Some(cached) => cached,
                None => {
                    let Ok((cwd, rows, quota)) = scan(file, projects, i >= claude_start, &zone) else {
                        self.skipped += 1;
                        continue;
                    };
                    let rows = rows.map(Arc::new);
                    if let Ok(mut cache) = INDEX.lock() {
                        cache.insert(
                            file.clone(),
                            Cached {
                                stamp,
                                cwd,
                                rows: rows.clone(),
                                quota: quota.clone(),
                            },
                        );
                    }
                    (rows, quota)
                }
            };
            if let Some(snapshot) = quota {
                if self
                    .quota
                    .as_ref()
                    .is_none_or(|current| snapshot.stamp > current.stamp)
                {
                    self.quota = Some(snapshot);
                }
            }
            let Some(rows) = rows else { continue };
            for row in rows.iter() {
                let Some(project) = owner(&row.project, projects) else {
                    continue;
                };
                // Claude may record an evolving assistant message several times.
                // Keep the fullest snapshot even across parent/subagent transcript copies.
                if dedup
                    .get(&row.id)
                    .is_some_and(|prior| prior.count.total >= row.count.total)
                {
                    continue;
                }
                let mut record = row.clone();
                record.project = project.clone();
                dedup.insert(row.id.clone(), record);
            }
        }
        self.records = dedup.into_values().collect();
    }
    fn rate(&self, model: &str) -> Option<Rate> {
        self.rates
            .get(model)
            .copied()
            .filter(|r| r.valid())
            .or_else(|| catalog(model))
    }
    fn save_rate(&mut self, model: &str, rate: Rate) -> Result<(), String> {
        let path = rate_path().ok_or("找不到费率配置目录")?;
        let parent = path.parent().ok_or("无效的费率路径")?;
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let mut all = rates();
        all.insert(model.to_owned(), rate);
        let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
        fs::write(
            &tmp,
            serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?,
        )
        .and_then(|_| fs::rename(tmp, path))
        .map_err(|e| e.to_string())?;
        self.rates = all;
        if let Ok(mut cached) = MODEL_RATES.lock() {
            *cached = self.rates.clone();
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Period {
    Overview,
    Day,
    Yesterday,
    Week,
    Month,
    Year,
}
impl Period {
    const OPTIONS: [(Self, &'static str); 6] = [
        (Self::Overview, "概览"),
        (Self::Day, "今天"),
        (Self::Yesterday, "昨天"),
        (Self::Week, "7 天"),
        (Self::Month, "30 天"),
        (Self::Year, "1 年"),
    ];
    fn includes(self, day: Date, today: Date) -> bool {
        if day > today {
            return false;
        }
        let start = match self {
            Self::Overview => return true,
            Self::Day => today,
            Self::Yesterday => today.checked_sub(1.days()).unwrap_or(today),
            Self::Week => today.checked_sub(6.days()).unwrap_or(today),
            Self::Month => today.checked_sub(29.days()).unwrap_or(today),
            Self::Year => today
                .checked_add(1.days())
                .and_then(|end| end.checked_sub(1.years()))
                .unwrap_or(today),
        };
        match self {
            Self::Yesterday => day == start,
            _ => day >= start,
        }
    }
    fn start(self, today: Date, first_seen: Option<Date>) -> Date {
        match self {
            Self::Overview => first_seen.unwrap_or(today).min(today),
            Self::Day => today,
            Self::Yesterday => today.checked_sub(1.days()).unwrap_or(today),
            Self::Week => today.checked_sub(6.days()).unwrap_or(today),
            Self::Month => today.checked_sub(29.days()).unwrap_or(today),
            Self::Year => today
                .checked_add(1.days())
                .and_then(|end| end.checked_sub(1.years()))
                .unwrap_or(today),
        }
    }
    fn hourly(self) -> bool {
        matches!(self, Self::Day | Self::Yesterday)
    }
    fn bucket(self, day: Date, hour: u8) -> (Date, u8) {
        (day, if self.hourly() { hour } else { 0 })
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Filter {
    Agent,
    Project,
    Model,
}
#[derive(Clone, Copy, PartialEq)]
enum Measure {
    Tokens,
    Cost,
    Sessions,
}
impl Measure {
    const OPTIONS: [(Self, &'static str); 3] = [
        (Self::Tokens, "Tokens"),
        (Self::Cost, "成本"),
        (Self::Sessions, "活跃会话"),
    ];
}
#[derive(Clone, Copy, PartialEq)]
enum Group {
    Agent,
    Model,
    Project,
}
impl Group {
    const OPTIONS: [(Self, &'static str); 3] = [
        (Self::Agent, "按 Agent"),
        (Self::Model, "按模型"),
        (Self::Project, "按项目"),
    ];
}
#[derive(Clone, Copy, PartialEq)]
enum DetailGroup {
    Agent,
    Model,
    Day,
}
#[derive(Default)]
struct Totals {
    count: Count,
    usd: f64,
    priced: usize,
    unpriced: usize,
    sessions: HashSet<String>,
    agents: BTreeMap<Agent, Count>,
    agent_sessions: BTreeMap<Agent, HashSet<String>>,
    by_model: BTreeMap<String, Count>,
    model_sessions: BTreeMap<String, HashSet<String>>,
    by_project: BTreeMap<PathBuf, Count>,
    project_sessions: BTreeMap<PathBuf, HashSet<String>>,
    by_bucket: BTreeMap<(Date, u8), Count>,
    bucket_cost: BTreeMap<(Date, u8), f64>,
    bucket_sessions: BTreeMap<(Date, u8), HashSet<String>>,
    sessions_by_day: BTreeMap<Date, HashSet<String>>,
    days: HashSet<Date>,
}
fn compact(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{:.1}K", n as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.2}M", n as f64 / 1e6),
        _ => format!("{:.2}B", n as f64 / 1e9),
    }
}
fn short_project(p: &FsPath) -> String {
    p.file_name()
        .unwrap_or(p.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub struct UsageView {
    projects: Vec<PathBuf>,
    colors: Colors,
    report: UsageReport,
    period: Period,
    agent: Option<Agent>,
    project: Option<PathBuf>,
    model: Option<String>,
    menu: Option<Filter>,
    measure: Measure,
    group: Group,
    detail_group: DetailGroup,
    selected_bucket: Option<(Date, u8)>,
    show_composition: bool,
    detail_models: bool,
    search: Entity<TextInput>,
    search_subscription: Option<Subscription>,
    editing: bool,
    fields: [Entity<TextInput>; 4],
    message: Option<String>,
    task: Option<Task<()>>,
    loading: bool,
}
impl UsageView {
    pub fn new(projects: Vec<PathBuf>, colors: Colors, cx: &mut Context<Self>) -> Self {
        let fields =
            std::array::from_fn(|_| cx.new(|cx| TextInput::new(InputMode::Composer, "0.00", cx)));
        let search = cx.new(|cx| TextInput::new(InputMode::Composer, "搜索会话", cx));
        let search_subscription = cx.subscribe(&search, |_, _, event, cx| {
            if matches!(event, InputEvent::Changed) {
                cx.notify();
            }
        });
        let mut v = Self {
            projects: Vec::new(),
            colors,
            report: UsageReport::default(),
            period: Period::Overview,
            agent: Some(Agent::Codex),
            project: None,
            model: None,
            menu: None,
            measure: Measure::Tokens,
            group: Group::Agent,
            detail_group: DetailGroup::Agent,
            selected_bucket: None,
            show_composition: false,
            detail_models: false,
            search,
            search_subscription: Some(search_subscription),
            editing: false,
            fields,
            message: None,
            task: None,
            loading: false,
        };
        v.refresh(projects, colors, cx);
        v
    }
    pub fn refresh(&mut self, projects: Vec<PathBuf>, colors: Colors, cx: &mut Context<Self>) {
        self.colors = colors;
        self.projects = projects.iter().map(|p| canonical(p)).collect();
        self.loading = true;
        if self.project.as_ref().is_some_and(|p| !self.projects.contains(p)) {
            self.project = None;
        }
        self.selected_bucket = None;
        let scan = cx.background_spawn(async move { UsageReport::load(&projects) });
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = scan.await;
            let _ = this.update(cx, |this, cx| {
                this.report = result;
                this.loading = false;
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn filtered(&self) -> Totals {
        let mut sum = Totals::default();
        let today = Zoned::now().date();
        for row in &self.report.records {
            if self.agent.is_some_and(|agent| agent != row.agent)
                || self.project.as_ref().is_some_and(|p| p != &row.project)
                || self.model.as_ref().is_some_and(|m| m != &row.model)
                || !self.period.includes(row.day, today)
            {
                continue;
            }
            let bucket = self.period.bucket(row.day, row.hour);
            sum.sessions.insert(row.session.clone());
            sum.count.add(row.count);
            sum.agents.entry(row.agent).or_default().add(row.count);
            sum.agent_sessions
                .entry(row.agent)
                .or_default()
                .insert(row.session.clone());
            sum.by_model.entry(row.model.clone()).or_default().add(row.count);
            sum.model_sessions
                .entry(row.model.clone())
                .or_default()
                .insert(row.session.clone());
            sum.by_project
                .entry(row.project.clone())
                .or_default()
                .add(row.count);
            sum.project_sessions
                .entry(row.project.clone())
                .or_default()
                .insert(row.session.clone());
            sum.by_bucket.entry(bucket).or_default().add(row.count);
            sum.bucket_sessions
                .entry(bucket)
                .or_default()
                .insert(row.session.clone());
            sum.sessions_by_day
                .entry(row.day)
                .or_default()
                .insert(row.session.clone());
            sum.days.insert(row.day);
            if let Some(usd) = self.report.rate(&row.model).and_then(|r| r.usd(row.count)) {
                sum.usd += usd;
                sum.bucket_cost
                    .entry(bucket)
                    .and_modify(|cost| *cost += usd)
                    .or_insert(usd);
                sum.priced += 1;
            } else {
                sum.unpriced += 1;
            }
        }
        sum
    }
    fn choose_filter(&mut self, which: Filter, value: Option<String>, cx: &mut Context<Self>) {
        match which {
            Filter::Agent => {
                self.agent = value.as_deref().and_then(|label| match label {
                    "Codex" => Some(Agent::Codex),
                    "Claude Code" => Some(Agent::Claude),
                    _ => None,
                });
                self.model = None;
            }
            Filter::Project => {
                self.project = value.map(PathBuf::from);
                self.model = None;
            }
            Filter::Model => self.model = value,
        }
        self.selected_bucket = None;
        self.editing = false;
        self.message = None;
        self.menu = None;
        cx.notify();
    }
    fn edit_rate(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.model.as_ref() else {
            return;
        };
        if self.editing {
            self.editing = false;
        } else {
            let existing = self.report.rate(model);
            for (i, f) in self.fields.iter().enumerate() {
                f.update(cx, |v, cx| {
                    v.set_text(
                        existing
                            .map(|r| r.values()[i].to_string())
                            .unwrap_or_default(),
                        cx,
                    )
                });
            }
            self.editing = true;
        }
        self.message = None;
        cx.notify();
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(model) = self.model.as_ref() else {
            return;
        };
        let mut arr = [0.; 4];
        for (i, f) in self.fields.iter().enumerate() {
            let value = f
                .read(cx)
                .text()
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite() && *x >= 0.);
            let Some(value) = value else {
                self.message = Some("四个单价都需要填写大于等于零的数字。".into());
                cx.notify();
                return;
            };
            arr[i] = value;
        }
        match self.report.save_rate(model, Rate::new(arr)) {
            Ok(()) => {
                self.editing = false;
                self.message = None;
            }
            Err(e) => self.message = Some(format!("费率保存失败 · {e}")),
        }
        cx.notify();
    }
    fn menu(&self, which: Filter, cx: &mut Context<Self>) -> Div {
        let c = self.colors;
        let mut list = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_md()
            .bg(c.raised);
        let options: Vec<(String, Option<String>)> = match which {
            Filter::Agent => std::iter::once(("全部 Agent".to_owned(), None))
                .chain(
                    [Agent::Codex, Agent::Claude]
                        .into_iter()
                        .map(|agent| (agent.label().to_owned(), Some(agent.label().to_owned()))),
                )
                .collect(),
            Filter::Project => std::iter::once(("全部项目".to_owned(), None))
                .chain(self.projects.iter().map(|project| {
                    let path = project.to_string_lossy().into_owned();
                    (short_project(project), Some(path))
                }))
                .collect(),
            Filter::Model => {
                let models: std::collections::BTreeSet<_> = self
                    .report
                    .records
                    .iter()
                    .filter(|row| {
                        self.agent.is_none_or(|agent| row.agent == agent)
                            && self.project.as_ref().is_none_or(|p| *p == row.project)
                    })
                    .map(|row| row.model.clone())
                    .collect();
                std::iter::once(("全部模型".to_owned(), None))
                    .chain(models.into_iter().map(|model| (model.clone(), Some(model))))
                    .collect()
            }
        };
        for (label, value) in options {
            let selected = match which {
                Filter::Agent => value.as_deref().is_none_or(|label| {
                    self.agent.is_some_and(|agent| agent.label() == label)
                }),
                Filter::Project => value.as_ref().map(PathBuf::from) == self.project,
                Filter::Model => value == self.model,
            };
            list = list.child(
                button(label, c, selected).on_click(cx.listener(move |this, _, _, cx| {
                    this.choose_filter(which, value.clone(), cx)
                })),
            );
        }
        div().child(
            div()
                .id("usage-filter-menu")
                .max_h(px(175.))
                .overflow_y_scroll()
                .child(list),
        )
    }
    fn kpi(&self, label: &'static str, value: String, color: Hsla) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .rounded_lg()
            .bg(self.colors.raised)
            .child(div().text_xs().text_color(self.colors.dim).child(label))
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .child(value),
            )
    }
    fn distribution(&self, title: &'static str, mut rows: Vec<(String, u64)>, total: u64) -> Div {
        let c = self.colors;
        rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut section = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(c.raised)
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        for (label, count) in rows {
            section = section.child(
                div()
                    .flex()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .child(div().flex_1().truncate().child(label))
                    .child(div().text_color(c.blue).child(format!(
                        "{}  ·  {:.0}%",
                        compact(count),
                        100. * count as f64 / (total.max(1) as f64)
                    ))),
            );
        }
        section
    }
}
impl Render for UsageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = self.colors;
        let stats = self.filtered();
        let today = Zoned::now().date();
        let content_width = f32::from(window.viewport_size().width) - 48.;
        let wide = content_width >= 830.;
        let split_cards = content_width >= 600.;
        let first_seen = self.report.records.iter().map(|record| record.day).min();
        let start = self.period.start(today, first_seen);
        let hourly = self.period.hourly();
        let chart_start = if hourly {
            if self.period == Period::Yesterday {
                today.checked_sub(1.days()).unwrap_or(today)
            } else {
                today
            }
        } else {
            start
        };
        let mut buckets = Vec::new();
        if hourly {
            buckets.extend((0..24).map(|hour| (chart_start, hour)));
        } else {
            let mut day = chart_start;
            while day <= today && buckets.len() < 4000 {
                buckets.push((day, 0));
                let Ok(next) = day.checked_add(1.days()) else {
                    break;
                };
                day = next;
            }
        }
        let measure_value = |bucket: &(Date, u8)| -> f64 {
            match self.measure {
                Measure::Tokens => stats.by_bucket.get(bucket).map_or(0., |count| count.total as f64),
                Measure::Cost => stats.bucket_cost.get(bucket).copied().unwrap_or(0.),
                Measure::Sessions => stats.bucket_sessions.get(bucket).map_or(0., |ids| ids.len() as f64),
            }
        };
        let max_value = buckets.iter().map(&measure_value).fold(0_f64, f64::max);
        let mut chart = div().id("usage-trend-bars").h(px(200.)).flex().items_end().gap(px(2.)).overflow_scroll();
        for bucket in buckets.iter().copied() {
            let value = measure_value(&bucket);
            let height = if max_value > 0. { (value / max_value * 0.94).max(0.015) } else { 0.015 };
            let label = if hourly { format!("{}:00 · {}", bucket.1, stats.bucket_sessions.get(&bucket).map_or(0, HashSet::len)) } else { bucket.0.to_string() };
            let color = match self.measure { Measure::Tokens => c.accent, Measure::Cost => c.amber, Measure::Sessions => c.blue };
            chart = chart.child(
                div().id(format!("bucket-{}-{}", bucket.0, bucket.1)).flex_1().min_w(px(2.)).h(px(200.)).flex().items_end().cursor_pointer()
                    .aria_label(format!("{label} · {}", match self.measure { Measure::Cost => format!("${value:.4}"), _ => compact(value as u64) }))
                    .on_click(cx.listener(move |this, _, _, cx| { this.selected_bucket = Some(bucket); cx.notify(); }))
                    .child(div().w_full().h(relative(height as f32)).min_h(px(3.)).rounded(px(2.)).bg(color.opacity(if self.selected_bucket == Some(bucket) { 1. } else { 0.82 })).hover(move |style| style.bg(color))),
            );
        }
        let selected_bucket = self.selected_bucket;
        let selected_summary = selected_bucket.map(|bucket| {
            let tokens = stats.by_bucket.get(&bucket).map_or(0, |value| value.total);
            let active = stats.bucket_sessions.get(&bucket).map_or(0, HashSet::len);
            let cost = stats.bucket_cost.get(&bucket).copied().unwrap_or(0.);
            let label = if hourly { format!("{} {}:00", bucket.0, bucket.1) } else { bucket.0.to_string() };
            format!("{label}  ·  {active} 个会话  ·  {} tokens  ·  ${cost:.4}", compact(tokens))
        });

        let mut periods = div().flex().items_center().gap_2();
        for (period, label) in Period::OPTIONS {
            periods = periods.child(button(label, c, self.period == period).on_click(cx.listener(move |this, _, _, cx| {
                this.period = period;
                this.selected_bucket = None;
                cx.notify();
            })));
        }
        let mut filters = div().flex().items_center().gap_2().flex_wrap();
        for (which, title, label) in [
            (Filter::Agent, "Agent", self.agent.map_or("全部 Agent".to_owned(), |agent| agent.label().to_owned())),
            (Filter::Project, "项目", self.project.as_ref().map_or("全部项目".to_owned(), |path| short_project(path))),
            (Filter::Model, "模型", self.model.clone().unwrap_or_else(|| "全部模型".to_owned())),
        ] {
            filters = filters.child(button(format!("{title} · {label}  ▾"), c, self.menu == Some(which)).on_click(cx.listener(move |this, _, _, cx| {
                this.menu = if this.menu == Some(which) { None } else { Some(which) };
                cx.notify();
            })));
        }

        let cache_hit = if stats.count.complete && stats.count.input > 0 {
            format!("{:.1}%", stats.count.cached as f64 * 100. / stats.count.input as f64)
        } else { "—".to_owned() };
        let mut kpi_items = Vec::new();
        for (label, value, note, color) in [
            ("累计 Token", if stats.count.total > 0 { compact(stats.count.total) } else { "—".into() }, "已记录的模型用量".to_owned(), c.accent),
            ("API 等值估算", if stats.priced > 0 { format!("${:.2}", stats.usd) } else { "—".into() }, if stats.unpriced > 0 && stats.priced > 0 { format!("按模型计价 · {} 条未定价", stats.unpriced) } else { "按模型单价折算 · USD".into() }, c.amber),
            ("活跃会话", stats.sessions.len().to_string(), format!("{} 个有记录的自然日", stats.days.len()), c.blue),
            ("输入缓存命中率", cache_hit, "缓存读取 / 输入总量".into(), c.accent),
        ] {
            kpi_items.push(div().flex_1().min_w_0().h(px(112.)).p_3().flex().flex_col().gap_2().bg(c.panel)
                .child(div().text_xs().text_color(c.dim).child(label))
                .child(div().font_family("Menlo").text_2xl().font_weight(FontWeight::SEMIBOLD).text_color(color).child(value))
                .child(div().text_xs().text_color(c.dim).child(note)));
        }
        let mut kpis = div().flex().flex_col().gap(px(1.)).rounded_xl().border_1().border_color(c.edge).bg(c.edge).overflow_hidden();
        if wide {
            let mut row = div().flex().gap(px(1.));
            for item in kpi_items { row = row.child(item); }
            kpis = kpis.child(row);
        } else {
            let mut items = kpi_items.into_iter();
            for _ in 0..2 {
                let mut row = div().flex().gap(px(1.));
                for _ in 0..2 {
                    if let Some(item) = items.next() { row = row.child(item); }
                }
                kpis = kpis.child(row);
            }
        }

        let mut measure_buttons = div().flex().gap_1();
        for (measure, label) in Measure::OPTIONS {
            measure_buttons = measure_buttons.child(button(label, c, self.measure == measure).on_click(cx.listener(move |this, _, _, cx| {
                this.measure = measure;
                this.selected_bucket = None;
                cx.notify();
            })));
        }
        let mut trend = div().flex().flex_col().gap_3().p_4().rounded_xl().border_1().border_color(c.edge).bg(c.panel)
            .child(div().flex().items_start().justify_between().gap_3()
                .child(div().flex().flex_col().gap_1().child(div().font_weight(FontWeight::SEMIBOLD).child(if hourly { "小时分布" } else { "每日记录" }))
                    .child(div().text_xs().text_color(c.dim).child(if hourly { "本地自然日的每小时记录" } else { "点击柱状图，查看当天数据" })))
                .child(measure_buttons));
        let max_label = match self.measure { Measure::Cost => format!("${max_value:.2}"), _ => compact(max_value as u64) };
        trend = trend.child(div().flex().justify_between().text_xs().text_color(c.dim).child(max_label).child(if self.loading { String::from("正在同步日志…") } else { String::new() }))
            .child(chart)
            .child(div().flex().justify_between().text_xs().text_color(c.dim)
                .child(if hourly { "0:00".into() } else { chart_start.to_string() })
                .child(if hourly { "23:00".into() } else { today.to_string() }));
        if let Some(summary) = selected_summary { trend = trend.child(div().text_xs().text_color(c.dim).child(summary)); }
        if let Some(model) = &self.model {
            trend = trend.child(button(if self.editing { "取消编辑费率" } else { "编辑模型费率" }, c, self.editing)
                .on_click(cx.listener(|this, _, _, cx| this.edit_rate(cx))));
            if self.editing {
                let mut inputs = div().flex().gap_2();
                for (field, label) in self.fields.iter().zip(["普通输入", "缓存读取", "缓存写入", "输出"]) {
                    inputs = inputs.child(div().flex_1().min_w_0().flex().flex_col().gap_1().child(div().text_xs().text_color(c.dim).child(label))
                        .child(div().h(px(34.)).p_1().border_1().border_color(c.edge).rounded_md().child(field.clone())));
                }
                trend = trend.child(div().flex().flex_col().gap_2().p_3().rounded_lg().bg(c.raised)
                    .child(div().text_sm().child(format!("{model} · 每百万 Token 的美元单价"))).child(inputs)
                    .child(button("保存费率", c, true).on_click(cx.listener(|this, _, _, cx| this.save(cx)))));
            }
        }

        let distribution_rows: Vec<(String, u64, usize)> = match self.group {
            Group::Agent => stats.agents.iter().map(|(agent, count)| (agent.label().to_owned(), count.total, stats.agent_sessions.get(agent).map_or(0, HashSet::len))).collect(),
            Group::Model => stats.by_model.iter().map(|(model, count)| (model.clone(), count.total, stats.model_sessions.get(model).map_or(0, HashSet::len))).collect(),
            Group::Project => stats.by_project.iter().map(|(project, count)| (short_project(project), count.total, stats.project_sessions.get(project).map_or(0, HashSet::len))).collect(),
        };
        let max_distribution = distribution_rows.iter().map(|row| row.1).max().unwrap_or(1).max(1);
        let mut group_buttons = div().flex().items_center().gap_1();
        for (group, label) in Group::OPTIONS {
            group_buttons = group_buttons.child(button(label, c, self.group == group).on_click(cx.listener(move |this, _, _, cx| { this.group = group; cx.notify(); })));
        }
        let mut distribution = div().min_w_0().flex_1().min_h(px(322.)).p_4().rounded_xl().border_1().border_color(c.edge).bg(c.panel).flex().flex_col().gap_3()
            .child(div().flex().items_center().justify_between().flex_wrap().gap_2().child(group_buttons)
                .child(button(if self.detail_models && self.group == Group::Model { "收起明细" } else { "查看模型明细 →" }, c, false)
                    .on_click(cx.listener(|this, _, _, cx| { if this.group == Group::Model { this.detail_models = !this.detail_models; } else { this.group = Group::Model; this.detail_models = true; } cx.notify(); }))));
        if distribution_rows.is_empty() { distribution = distribution.child(div().text_xs().text_color(c.dim).child("当前筛选暂无记录")); }
        for (label, tokens, sessions) in distribution_rows.iter().take(if self.detail_models { 24 } else { 4 }) {
            let width = *tokens as f32 / max_distribution as f32;
            distribution = distribution.child(div().flex().flex_col().gap_1().child(div().flex().items_center().justify_between().gap_2().text_xs()
                .child(div().min_w_0().truncate().child(label.clone()))
                .child(div().text_color(c.dim).child(format!("{} tokens · {} 个会话", compact(*tokens), sessions))))
                .child(div().w_full().h(px(5.)).rounded_full().bg(c.raised).child(div().h_full().w(relative(width)).rounded_full().bg(c.accent))));
        }

        let components = [
            ("输入", stats.count.input.saturating_sub(stats.count.cached).saturating_sub(stats.count.written), c.accent),
            ("缓存读取", stats.count.cached, c.blue),
            ("缓存写入", stats.count.written, c.amber),
            ("输出", stats.count.output, c.text),
        ];
        let mut composition_bar = div().flex().h(px(14.)).rounded_md().overflow_hidden().bg(c.raised);
        if stats.count.total > 0 {
            for (_, value, color) in components {
                if value > 0 {
                    composition_bar = composition_bar.child(div().h_full().w(relative(value as f32 / stats.count.total as f32)).bg(color));
                }
            }
        }
        let hit_note = if stats.count.input > 0 && stats.count.complete { format!("缓存 {:.1}%", stats.count.cached as f64 * 100. / stats.count.input as f64) } else { String::new() };
        let mut composition = div().flex_1().min_w_0().min_h(px(238.)).p_4().rounded_xl().border_1().border_color(c.edge).bg(c.panel).flex().flex_col().gap_3()
            .child(div().flex().items_center().justify_between().child(div().font_weight(FontWeight::SEMIBOLD).child("Token 构成")).child(div().text_xs().text_color(c.accent).child(hit_note)))
            .child(div().text_xs().text_color(c.dim).child("输入、缓存与输出的消耗分布"))
            .child(composition_bar);
        for (label, value, color) in components {
            let ratio = if stats.count.total > 0 { value as f64 * 100. / stats.count.total as f64 } else { 0. };
            composition = composition.child(div().flex().items_center().gap_2().text_xs()
                .child(div().size(px(8.)).rounded_sm().bg(color)).child(div().text_color(c.dim).child(label))
                .child(div().flex_1()).child(div().text_color(c.dim).child(format!("{} ({ratio:.1}%)", compact(value)))));
        }

        let mut quota = div().flex_1().min_w_0().min_h(px(238.)).p_4().rounded_xl().border_1().border_color(c.edge).bg(c.panel).flex().flex_col().gap_3()
            .child(div().flex().items_center().justify_between().child(div().font_weight(FontWeight::SEMIBOLD).child("账号配额"))
                .child(div().text_xs().text_color(c.dim).child("当前快照，与上方历史日期独立")));
        if let Some(snapshot) = &self.report.quota {
            quota = quota.child(div().text_xs().text_color(c.dim).child(format!("最近一次 Codex 快照 · {}", snapshot.stamp)));
            for window in &snapshot.windows {
                let percent = window.used.clamp(0., 100.);
                quota = quota.child(div().flex().justify_between().text_xs().child(format!("Codex · {}", window.name)).child(format!("已用 {:.0}%", window.used)))
                    .child(div().h(px(6.)).rounded_full().bg(c.raised).child(div().h_full().w(relative(percent as f32 / 100.)).rounded_full().bg(c.accent)));
                if let Some(reset) = window.reset { quota = quota.child(div().text_xs().text_color(c.dim).child(format!("重置 {reset}"))); }
            }
        } else {
            quota = quota.child(div().flex_1().flex().items_center().justify_center().text_xs().text_color(c.dim).child("当前没有可核对的账号配额快照"));
        }

        let heat_start = today.checked_sub(364.days()).unwrap_or(today);
        let week_start = heat_start.checked_sub((heat_start.weekday().to_sunday_zero_offset() as i64).days()).unwrap_or(heat_start);
        let mut weeks = div().id("usage-heatmap-weeks").flex().gap(px(2.)).overflow_scroll();
        let mut week = week_start;
        let mut week_index = 0;
        while week <= today && week_index < 54 {
            let show_month = week.month() != week.checked_sub(7.days()).unwrap_or(week).month();
            let mut column = div().w(px(9.)).flex_none().flex().flex_col().gap(px(2.))
                .child(div().h(px(14.)).text_xs().text_color(c.dim).child(if show_month { format!("{}月", week.month()) } else { String::new() }));
            for offset in 0..7 {
                let day = week.checked_add((offset as i64).days()).unwrap_or(week);
                if day < heat_start || day > today {
                    column = column.child(div().size(px(8.)).rounded_sm().bg(c.base));
                    continue;
                }
                let count = stats.sessions_by_day.get(&day).map_or(0, HashSet::len);
                let max_sessions = stats.sessions_by_day.values().map(HashSet::len).max().unwrap_or(1).max(1);
                let shade = if count == 0 { c.raised } else if count * 4 < max_sessions { c.blue.opacity(0.35) } else if count * 2 < max_sessions { c.blue.opacity(0.55) } else if count * 4 < max_sessions * 3 { c.blue.opacity(0.78) } else { c.accent };
                column = column.child(div().id(format!("heat-{day}")).size(px(8.)).rounded_sm().bg(shade).cursor_pointer().aria_label(format!("{day} · {count} 个会话"))
                    .hover(move |style| style.bg(c.accent)).on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_bucket = Some((day, 0));
                        this.period = Period::Overview;
                        cx.notify();
                    })));
            }
            weeks = weeks.child(column);
            week = week.checked_add(7.days()).unwrap_or(today.checked_add(1.days()).unwrap_or(today));
            week_index += 1;
        }
        let heatmap = div().flex().flex_col().gap_2().p_4().rounded_xl().border_1().border_color(c.edge).bg(c.panel)
            .child(div().flex().items_center().justify_between().child(div().font_weight(FontWeight::SEMIBOLD).child("每一天，都有记录。"))
                .child(div().text_xs().text_color(c.dim).child("按本地自然日记录会话活动 · 少　多")))
            .child(div().flex().gap_2().child(div().flex().flex_col().gap(px(2.)).pt(px(14.)).children(["日", "一", "二", "三", "四", "五", "六"].map(|day| div().h(px(8.)).text_xs().text_color(c.dim).child(day))))
                .child(weeks));

        let query = self.search.read(cx).text().trim().to_lowercase();
        let mut details = div().p_4().rounded_xl().border_1().border_color(c.edge).bg(c.panel).flex().flex_col().gap_3();
        let mut detail_tabs = div().flex().items_center().gap_2();
        for (tab, label, count) in [
            (DetailGroup::Agent, "会话", stats.sessions.len()),
            (DetailGroup::Model, "模型", stats.model_sessions.len()),
            (DetailGroup::Day, "按日", stats.days.len()),
        ] {
            detail_tabs = detail_tabs.child(button(format!("{label}  {count}"), c, self.detail_group == tab)
                .on_click(cx.listener(move |this, _, _, cx| { this.detail_group = tab; cx.notify(); })));
        }
        let mut detail_header = div().flex().items_center().justify_between().gap_3().flex_wrap().child(detail_tabs);
        if self.detail_group == DetailGroup::Agent {
            detail_header = detail_header.child(div().w(px(190.)).h(px(32.)).p_1().rounded_md().border_1().border_color(c.edge).child(self.search.clone()));
        }
        details = details.child(detail_header);
        match self.detail_group {
            DetailGroup::Agent => {
                let mut sessions: BTreeMap<String, (Date, String, String)> = BTreeMap::new();
                for record in self.report.records.iter().filter(|record| stats.sessions.contains(&record.session)) {
                    let value = sessions.entry(record.session.clone()).or_insert((record.day, record.agent.label().to_owned(), record.model.clone()));
                    if record.day > value.0 { *value = (record.day, record.agent.label().to_owned(), record.model.clone()); }
                }
                for (session, (day, agent, model)) in sessions.iter().filter(|(id, _)| query.is_empty() || id.to_lowercase().contains(&query)).rev().take(30) {
                    details = details.child(div().flex().items_center().justify_between().gap_3().text_xs()
                        .child(div().min_w_0().truncate().child(format!("{session}  ·  {agent}  ·  {model}")))
                        .child(div().text_color(c.dim).child(day.to_string())));
                }
            }
            DetailGroup::Model => for (model, ids) in &stats.model_sessions {
                details = details.child(div().flex().justify_between().text_xs().child(model.clone())
                    .child(div().text_color(c.dim).child(format!("{} tokens · {} 个会话", compact(stats.by_model.get(model).map_or(0, |meter| meter.total)), ids.len()))));
            },
            DetailGroup::Day => for (day, ids) in stats.sessions_by_day.iter().rev().take(30) {
                let tokens = stats.by_bucket.iter().filter(|((bucket_day, _), _)| bucket_day == day).map(|(_, count)| count.total).sum::<u64>();
                details = details.child(div().flex().justify_between().text_xs().child(day.to_string())
                    .child(div().text_color(c.dim).child(format!("{} tokens · {} 个会话", compact(tokens), ids.len()))));
            },
        }

        let known = self.report.records.iter().filter(|record| record.has_usage && stats.sessions.contains(&record.session)).map(|record| record.session.as_str()).collect::<HashSet<_>>().len();
        let range_text = if self.period == Period::Overview { "All".to_owned() } else { format!("{} – {}", start, today) };
        let charts = if wide {
            div().flex().gap_3()
                .child(trend.w(relative(0.578)).flex_none())
                .child(distribution.flex_1().min_w_0())
        } else {
            div().flex().flex_col().gap_3().child(trend).child(distribution)
        };
        let supporting = if split_cards {
            div().flex().gap_3().child(composition).child(quota)
        } else {
            div().flex().flex_col().gap_3().child(composition).child(quota)
        };

        let mut body = div().flex().flex_col().gap_4()
            .child(div().flex().items_center().justify_between().gap_3()
                .child(div().flex().items_center().gap_2().child(div().text_3xl().font_weight(FontWeight::BOLD).child("用量分析"))
                    .child(div().text_xs().text_color(c.dim).child(format!("● {} 个会话 · {}", stats.sessions.len(), self.agent.map_or("全部 Agent", Agent::label)))))
                .child(button(if self.loading { "读取中…" } else { "↻ 刷新" }, c, false).on_click(cx.listener(|this, _, _, cx| {
                    if !this.loading { this.refresh(this.projects.clone(), this.colors, cx); }
                }))))
            .child(div().flex().items_center().justify_between().gap_3().flex_wrap().child(periods).child(filters))
            .child(div().h(px(1.)).bg(c.edge))
            .when_some(self.menu, |view, which| view.child(self.menu(which, cx)))
            .child(div().flex().justify_between().gap_2().text_xs().text_color(c.dim)
                .child(format!("{range_text} · {}", Zoned::now().time_zone().iana_name().unwrap_or("Local time")))
                .child(format!("{}用量覆盖 {known}/{} 个会话", if stats.unpriced > 0 { "部分记录 · " } else { "" }, stats.sessions.len())))
            .child(kpis)
            .child(charts)
            .child(supporting)
            .when(self.period == Period::Overview, |view| view.child(heatmap))
            .child(details);
        if let Some(message) = self.message.clone() { body = body.child(div().text_color(c.amber).child(message)); }
        if self.report.skipped > 0 { body = body.child(div().text_xs().text_color(c.amber).child(format!("{} 个日志文件读取失败", self.report.skipped))); }
        if self.loading && stats.sessions.is_empty() { body = body.child(div().p_4().text_color(c.dim).child("正在读取本机 Codex 与 Claude Code 用量…")); }
        if !self.loading && stats.sessions.is_empty() { body = body.child(div().p_4().text_color(c.dim).child("此筛选范围内暂无用量记录")); }

        div().id("usage-report").size_full().overflow_y_scroll().p_5().text_color(c.text).child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{Count, Period, Rate};
    use jiff::{ToSpan, civil::Date};

    #[test]
    fn dashboard_periods_match_swift_choices_and_boundaries() {
        let labels = Period::OPTIONS.map(|(_, label)| label);
        assert_eq!(
            labels.as_slice(),
            ["概览", "今天", "昨天", "7 天", "30 天", "1 年"]
        );

        let today = "2026-12-11".parse::<Date>().unwrap();
        let yesterday = today.checked_sub(1.days()).unwrap();
        let week_start = today.checked_sub(6.days()).unwrap();
        let before_week = today.checked_sub(7.days()).unwrap();
        let year_start = today.checked_sub(1.years()).unwrap();

        assert!(Period::Yesterday.includes(yesterday, today));
        assert!(!Period::Yesterday.includes(today, today));
        assert!(Period::Week.includes(week_start, today));
        assert!(!Period::Week.includes(before_week, today));
        assert!(Period::Year.includes(year_start, today));
        assert!(Period::Overview.includes(before_week, today));
    }

    #[test]
    fn combines_codex_and_claude_without_counting_rollout_copies() {
        use super::{UsageReport, canonical};
        use serde_json::json;
        use std::{
            fs,
            time::{SystemTime, UNIX_EPOCH},
        };
        let root = std::env::temp_dir().join(format!(
            "nullwave-usage-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let project = root.join("project");
        fs::create_dir_all(&project).unwrap();
        let codex = root.join("test-session.jsonl");
        let claude = root.join("test-claude.jsonl");
        let copy = root.join("archived").join("test-session.jsonl");
        let other = root.join("other");
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        let meta = json!({"type":"session_meta","payload":{"id":"test-session","cwd":project}});
        let context = json!({"type":"turn_context","payload":{"model":"gpt-5.5"}});
        let tokens = json!({"total_tokens":100,"input_tokens":80,"cached_input_tokens":60,"output_tokens":20});
        let event = json!({"timestamp":"2026-04-02T16:05:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":tokens,"last_token_usage":tokens}}});
        let data = [meta, context, event.clone(), event]
            .map(|v| v.to_string())
            .join("\n");
        fs::write(&codex, data).unwrap();
        fs::copy(&codex, &copy).unwrap();
        let sample = |output| json!({"timestamp":"2026-04-03T10:00:00Z","sessionId":"claude1","cwd":project,"type":"assistant","message":{"id":"msg_1","model":"test-model","usage":{"input_tokens":20,"cache_read_input_tokens":10,"cache_creation_input_tokens":4,"output_tokens":output}}});
        fs::write(
            &claude,
            [sample(4), sample(6)].map(|v| v.to_string()).join("\n"),
        )
        .unwrap();
        let files = [codex, copy, claude];
        let mut report = UsageReport::default();
        report.index(&files, 2, &[other]);
        assert!(report.records.is_empty());
        report.index(&files, 2, &[canonical(&project)]);
        assert_eq!(report.records.len(), 2);
        assert_eq!(
            report.records.iter().map(|r| r.count.total).sum::<u64>(),
            140
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn cached_tokens_are_charged_once_for_each_provider() {
        let c=Count::codex(&serde_json::json!({"total_tokens":140,"input_tokens":100,"cached_input_tokens":30,"output_tokens":40})).unwrap();
        let a=Count::claude(&serde_json::json!({"input_tokens":60,"cache_read_input_tokens":30,"cache_creation_input_tokens":10,"output_tokens":40})).unwrap();
        assert_eq!((c.input, c.cached, c.total), (70, 30, 140));
        assert_eq!((a.input, a.cached, a.written, a.total), (60, 30, 10, 140));
        assert!((Rate::new([1., 0.1, 2., 4.]).usd(a).unwrap() * 1e6 - 243.).abs() < 1e-8);
    }
    #[test]
    fn cumulative_repeat_is_zero_and_resets_do_not_underflow() {
        let current = Count {
            total: 500,
            input: 400,
            output: 100,
            complete: true,
            ..Default::default()
        };
        assert_eq!(current.delta(current).unwrap().total, 0);
        assert!(Count::default().delta(current).is_none());
    }
}
