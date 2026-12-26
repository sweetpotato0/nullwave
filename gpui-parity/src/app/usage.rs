//! Dashboard data is read once per refresh. Filters run over the same immutable
//! snapshot off the UI thread. Persisted and live token totals overlap.
use super::*;
use jiff::{Timestamp, ToSpan, Zoned, civil::Date, tz::TimeZone};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use store::{Metadata, RolloutQuotaWindow, RolloutUsageEntry, RolloutUsageSample};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Project,
    Model,
    Agent,
}
#[derive(Clone, Default)]
pub struct Filter {
    pub period: UsagePeriod,
    pub project: Option<PathBuf>,
    pub model: Option<String>,
    pub agent: Option<String>,
}
#[derive(Default)]
pub struct Dashboard {
    pub filter: Filter,
    pub menu: Option<Menu>,
    pub measure: UsageMeasure,
    pub group: UsageGroup,
    pub composition: bool,
    pub show_all: bool,
    pub selection: Option<i32>,
    pub loading: bool,
    pub stats: Arc<Stats>,
    source: Option<Arc<Source>>,
    calculation: Revision,
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Meter {
    pub count: u64,
    pub total: u64,
    input: Option<u64>,
    cached: Option<u64>,
    written: Option<u64>,
    output: Option<u64>,
}
impl Meter {
    fn add(&mut self, sample: &RolloutUsageSample) {
        let part = |old: Option<u64>, new: Option<i64>| {
            let base = if self.count == 0 { 0 } else { old? };
            Some(base.saturating_add(u64::try_from(new?).ok()?))
        };
        self.input = part(self.input, sample.input);
        self.cached = part(self.cached, sample.cached);
        self.written = part(self.written, sample.written);
        self.output = part(self.output, sample.output);
        self.total = self.total.saturating_add(sample.total.max(0) as u64);
        self.count += 1;
    }
    pub fn hit(&self) -> Option<String> {
        let input = self.input.filter(|&v| v > 0)?;
        Some(format!("{:.1}%", self.cached? as f64 * 100. / input as f64))
    }
    pub fn parts(&self) -> [Option<u64>; 5] {
        let input = self.input.zip(self.cached).map(|(i, c)| {
            i.saturating_sub(c)
                .saturating_sub(self.written.unwrap_or(0))
        });
        let other = self
            .input
            .zip(self.output)
            .map(|(i, o)| self.total.saturating_sub(i).saturating_sub(o));
        [input, self.cached, self.written, self.output, other]
    }
}
#[derive(Default)]
pub struct Bucket {
    pub meter: Meter,
    pub sessions: usize,
}
pub struct Group {
    pub name: String,
    pub data: Bucket,
}
#[derive(Clone)]
pub struct Range {
    pub start: Date,
    pub last: Date,
    pub hourly: bool,
    pub count: i32,
    zone: TimeZone,
    first_hour: i64,
}
impl Range {
    fn new(period: UsagePeriod, now: &Zoned, earliest: Date) -> Self {
        let today = now.date();
        let last = if period == UsagePeriod::Yesterday {
            today.yesterday().unwrap()
        } else {
            today
        };
        let end = last.tomorrow().unwrap();
        let start = match period {
            UsagePeriod::Overview => earliest.min(today),
            UsagePeriod::Today | UsagePeriod::Yesterday => last,
            UsagePeriod::SevenDays => end - 7.days(),
            UsagePeriod::ThirtyDays => end - 30.days(),
            UsagePeriod::Year => end - 1.year(),
        };
        let zone = now.time_zone().clone();
        let hourly = matches!(period, UsagePeriod::Today | UsagePeriod::Yesterday);
        let midnight = |day: Date| day.to_zoned(zone.clone()).unwrap().timestamp().as_second();
        let first_hour = midnight(start);
        let count = if hourly {
            ((midnight(end) - first_hour + 3599) / 3600) as i32
        } else {
            start.until(end).unwrap().get_days()
        };
        Self {
            start,
            last,
            hourly,
            count,
            zone,
            first_hour,
        }
    }
    pub fn day_index(&self, day: Date) -> i32 {
        self.start.until(day).unwrap().get_days()
    }
    fn index(&self, time: &Zoned) -> Option<i32> {
        if time.date() < self.start || time.date() > self.last {
            return None;
        }
        Some(if self.hourly {
            ((time.timestamp().as_second() - self.first_hour) / 3600) as i32
        } else {
            self.day_index(time.date())
        })
    }
    pub fn label(&self, index: i32) -> String {
        if self.hourly {
            let time = Timestamp::from_second(self.first_hour + i64::from(index) * 3600)
                .unwrap()
                .to_zoned(self.zone.clone());
            format!("{:02}:{:02}", time.hour(), time.minute())
        } else {
            let day = self.start + index.days();
            format!("{}月{}日", day.month(), day.day())
        }
    }
}
impl Default for Range {
    fn default() -> Self {
        let now = Zoned::now();
        Self::new(UsagePeriod::Overview, &now, now.date())
    }
}
#[derive(Default)]
pub struct Stats {
    pub range: Range,
    pub rows: usize,
    pub days: usize,
    pub active: usize,
    pub known: usize,
    pub partial: bool,
    pub total: Meter,
    pub buckets: BTreeMap<i32, Bucket>,
    pub models: BTreeSet<String>,
    pub agents: BTreeSet<String>,
    pub unmetered_agents: BTreeSet<String>,
    pub by_model: Vec<Group>,
    pub by_project: Vec<Group>,
    pub by_agent: Vec<Group>,
    pub quota: Option<(f64, Vec<RolloutQuotaWindow>)>,
}
struct ProjectRows {
    root: PathBuf,
    history: Vec<History>,
    hidden: HashSet<String>,
}
#[derive(Default)]
struct Source {
    projects: Vec<(PathBuf, Vec<History>)>,
    logs: HashMap<String, RolloutUsageEntry>,
    partial: bool,
    activity_only_agents: BTreeSet<String>,
}
type Live = HashMap<(PathBuf, String), Vec<(u64, RolloutUsageSample)>>;
fn local(seconds: f64, zone: &TimeZone) -> Option<Zoned> {
    Timestamp::from_second(seconds.floor() as i64)
        .ok()
        .map(|v| v.to_zoned(zone.clone()))
}
fn metadata_time(row: &History, key: &str, zone: &TimeZone) -> Option<Zoned> {
    schedule::local_time(row.metadata.get(key)?.as_f64()?, zone)
}
impl Source {
    fn read(projects: Vec<ProjectRows>, cancel: &dyn Fn() -> bool) -> Result<Self> {
        let mut source = Self::default();
        for project in projects {
            ensure!(!cancel(), "已取消");
            let mut rows: BTreeMap<_, _> = project
                .history
                .into_iter()
                .map(|row| (row.id.clone(), row))
                .collect();
            match store::history_for_project(&project.root, cancel) {
                Ok(fresh) => {
                    for row in fresh {
                        if !project.hidden.contains(&row.id) {
                            if let Some(old) = rows.get_mut(&row.id) {
                                old.metadata.extend(row.metadata);
                            } else {
                                rows.insert(row.id.clone(), row);
                            }
                        }
                    }
                }
                Err(_) => source.partial = true,
            }
            source
                .projects
                .push((project.root, rows.into_values().collect()));
        }
        ensure!(!cancel(), "已取消");
        let entries = store::rollout_usage(&source.projects, cancel)?;
        source.logs = entries
            .into_iter()
            .map(|row| (row.id.clone(), row))
            .collect();
        for (agent, read) in [
            ("Claude Code", store::claude_usage(&source.projects, cancel)),
            ("Cursor", store::cursor_usage(&source.projects, cancel)),
            (
                "Antigravity",
                store::antigravity_usage(&source.projects, cancel),
            ),
            ("Grok", store::grok_usage(&source.projects, cancel)),
            (
                "CodeBuddy",
                store::codebuddy_usage(&source.projects, cancel),
            ),
        ] {
            match read {
                Ok(entries) => {
                    let activity_only = agent != "Claude Code";
                    for (project, entry) in entries {
                        let Some((_, rows)) = source
                            .projects
                            .iter_mut()
                            .find(|(root, _)| root == &project)
                        else {
                            continue;
                        };
                        let mut metadata = Metadata::new();
                        metadata.insert("agent".into(), json!(agent));
                        if let Some(model) = &entry.latest_model {
                            metadata.insert("model".into(), json!(model));
                        }
                        rows.push(History {
                            id: entry.id.clone(),
                            title: agent.into(),
                            metadata,
                        });
                        if activity_only {
                            source.activity_only_agents.insert(agent.into());
                        }
                        source.logs.insert(entry.id.clone(), entry);
                    }
                }
                Err(error) if error.to_string() == "已取消" => return Err(error),
                Err(_) => source.partial = true,
            }
        }
        Ok(source)
    }
    fn aggregate(
        &self,
        filter: &Filter,
        live: &Live,
        now: &Zoned,
        cancel: &dyn Fn() -> bool,
    ) -> Option<Stats> {
        let zone = now.time_zone();
        let visible = || {
            self.projects
                .iter()
                .filter(|(root, _)| filter.project.as_ref().is_none_or(|p| p == root))
        };
        let mut earliest = now.date();
        for (_, rows) in visible() {
            for row in rows {
                if let Some(date) = metadata_time(row, "createdAt", zone)
                    .or_else(|| metadata_time(row, "updatedAt", zone))
                {
                    earliest = earliest.min(date.date());
                }
                if let Some(log) = self.logs.get(&row.id) {
                    for stamp in [
                        log.usage.first().map(|v| v.date),
                        log.activity.first().map(|v| v.date),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        if let Some(t) = local(stamp, zone) {
                            earliest = earliest.min(t.date());
                        }
                    }
                }
            }
        }
        let mut stats = Stats {
            range: Range::new(filter.period, now, earliest),
            partial: self.partial,
            ..Default::default()
        };
        let mut models = BTreeMap::<String, Bucket>::new();
        let mut projects = BTreeMap::<String, Bucket>::new();
        let mut agents = BTreeMap::<String, Bucket>::new();
        let mut days = HashSet::new();
        for (root, rows) in visible() {
            let project = root.to_string_lossy().to_string();
            stats.rows += rows.len();
            for row in rows {
                if cancel() {
                    return None;
                }
                let log = self.logs.get(&row.id);
                let agent = row
                    .metadata
                    .get("agent")
                    .and_then(Value::as_str)
                    .unwrap_or("Codex");
                stats.agents.insert(agent.into());
                if let Some(model) = row.metadata.get("model").and_then(Value::as_str) {
                    stats.models.insert(model.into());
                }
                if let Some(log) = log {
                    stats.partial |= log.has_gap;
                    if let Some(stamp) = log.quota_stamp
                        && stats.quota.as_ref().is_none_or(|(s, _)| stamp > *s)
                    {
                        stats.quota = Some((stamp, log.quota.clone()));
                    }
                }
                let mut seen_models = HashSet::new();
                let mut seen_buckets = HashSet::new();
                let mut agent_counted = false;
                let mut known = false;
                let mut add = |time: Zoned, model: &str, sample: Option<&RolloutUsageSample>| {
                    if !model.is_empty() && !stats.models.contains(model) {
                        stats.models.insert(model.into());
                    }
                    if filter
                        .agent
                        .as_ref()
                        .is_some_and(|selected| selected != agent)
                    {
                        return false;
                    }
                    if filter.model.as_ref().is_some_and(|m| m != model) {
                        return false;
                    }
                    let Some(index) = stats.range.index(&time) else {
                        return false;
                    };
                    days.insert(time.date());
                    let bucket = stats.buckets.entry(index).or_default();
                    let mut m = (!model.is_empty()).then(|| models.entry(model.into()).or_default());
                    let p = projects.entry(project.clone()).or_default();
                    let a = agents.entry(agent.into()).or_default();
                    if seen_buckets.is_empty() {
                        p.sessions += 1;
                    }
                    if seen_buckets.insert(index) {
                        bucket.sessions += 1;
                    }
                    if let Some(m) = m.as_deref_mut()
                        && seen_models.insert(model.to_owned())
                    {
                        m.sessions += 1;
                    }
                    if !agent_counted {
                        a.sessions += 1;
                        agent_counted = true;
                    }
                    if let Some(sample) = sample {
                        for meter in [&mut stats.total, &mut p.meter, &mut a.meter, &mut bucket.meter] {
                            meter.add(sample);
                        }
                        if let Some(m) = m {
                            m.meter.add(sample);
                        }
                        known = true;
                    }
                    true
                };
                if let Some(log) = log {
                    for activity in &log.activity {
                        if !activity.turn.is_empty()
                            && let Some(time) = local(activity.date, zone)
                        {
                            add(time, &activity.model, None);
                        }
                    }
                    for sample in &log.usage {
                        if let Some(time) = local(sample.date, zone) {
                            add(time, &sample.model, Some(sample));
                        }
                    }
                } else if let Some(time) = metadata_time(row, "updatedAt", zone) {
                    stats.partial |= add(
                        time,
                        row.metadata
                            .get("model")
                            .and_then(Value::as_str)
                            .unwrap_or("未标记模型"),
                        None,
                    );
                }
                let persisted = log.and_then(|l| l.latest_total).unwrap_or_default().max(0) as u64;
                if let Some(samples) = live.get(&(root.clone(), row.id.clone())) {
                    for (total, sample) in samples {
                        if *total > persisted
                            && let Some(time) = local(sample.date, zone)
                        {
                            add(time, &sample.model, Some(sample));
                        }
                    }
                }
                stats.active += usize::from(!seen_buckets.is_empty());
                stats.known += usize::from(known);
                if !seen_buckets.is_empty() && self.activity_only_agents.contains(agent) {
                    stats.unmetered_agents.insert(agent.into());
                }
            }
        }
        stats.days = days.len();
        let sorted = |groups: BTreeMap<String, Bucket>| {
            let mut rows: Vec<_> = groups
                .into_iter()
                .map(|(name, data)| Group { name, data })
                .collect();
            rows.sort_by_key(|r| std::cmp::Reverse((r.data.meter.count, r.data.meter.total)));
            rows
        };
        stats.by_model = sorted(models);
        stats.by_project = sorted(projects);
        stats.by_agent = sorted(agents);
        Some(stats)
    }
}
impl NullwaveApp {
    pub(super) fn refresh_usage(&mut self, cx: &mut Context<Self>) {
        let projects = self
            .projects
            .iter()
            .map(|project| {
                let mut history = project.history.clone();
                for slot in &project.slots {
                    if let Kind::Chat(chat) = &slot.kind
                        && let Some(id) = &chat.id
                        && !history.iter().any(|h| h.id == *id)
                    {
                        history.push(History {
                            id: id.clone(),
                            title: chat.title.clone(),
                            metadata: Default::default(),
                        });
                    }
                }
                ProjectRows {
                    root: project.root.clone(),
                    history,
                    hidden: restore::hidden_threads(&project.retained.metadata)
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                }
            })
            .collect::<Vec<_>>();
        let token = self.panel_revision.next();
        let cancel = token.clone();
        self.usage.loading = true;
        self.usage.calculation.cancel();
        self.usage.source = None;
        let task = cx.background_spawn(async move {
            Source::read(projects, &|| cancel.load(Ordering::Acquire))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.panel != Some(Panel::Usage) || !app.panel_revision.accepts(&token) {
                    return;
                }
                match result {
                    Ok(source) => {
                        app.usage.source = Some(Arc::new(source));
                        app.calculate_usage(cx);
                    }
                    Err(error) => {
                        app.notice = format!("读取会话用量失败 · {error}");
                        app.usage.loading = false;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn filter_usage(&mut self, cx: &mut Context<Self>) {
        self.usage.selection = None;
        self.usage.menu = None;
        self.calculate_usage(cx);
    }
    pub(super) fn calculate_usage(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.usage.source.clone() else {
            return;
        };
        let filter = self.usage.filter.clone();
        let mut live = Live::new();
        for p in &self.projects {
            for slot in &p.slots {
                if let Kind::Chat(chat) = &slot.kind
                    && let Some(id) = &chat.id
                    && !chat.live_usage.is_empty()
                {
                    live.entry((p.root.clone(), id.clone()))
                        .or_insert_with(|| chat.live_usage.clone());
                }
            }
        }
        self.usage.loading = true;
        let token = self.usage.calculation.next();
        let cancel = token.clone();
        let task = cx.background_spawn(async move {
            source.aggregate(&filter, &live, &Zoned::now(), &|| {
                cancel.load(Ordering::Acquire)
            })
        });
        cx.spawn(async move |this, cx| {
            let Some(stats) = task.await else { return };
            let _ = this.update(cx, |app, cx| {
                if app.panel == Some(Panel::Usage) && app.usage.calculation.accepts(&token) {
                    app.usage.stats = Arc::new(stats);
                    app.usage.loading = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_hours_follow_dst_and_calendar_years() {
        let spring: Zoned = "2024-03-10T12:00[America/New_York]".parse().unwrap();
        let fall: Zoned = "2024-11-04T12:00[America/New_York]".parse().unwrap();
        let today = Range::new(UsagePeriod::Today, &spring, spring.date());
        assert_eq!(today.count, 23);
        assert_eq!(today.label(2), "03:00");
        let yesterday = Range::new(UsagePeriod::Yesterday, &fall, fall.date());
        assert_eq!(yesterday.count, 25);
        assert_eq!(yesterday.index(&fall), None);
        assert_eq!(
            Range::new(UsagePeriod::Year, &spring, spring.date()).count,
            366
        );
    }
    #[test]
    fn filters_keep_quota_and_count_each_thread_and_cumulative_sample_once() {
        let now: Zoned = "2026-12-23T00:10[Asia/Shanghai]".parse().unwrap();
        let t = now.timestamp().as_second();
        let source=Source{projects:vec![("/a".into(),vec![serde_json::from_value(json!({"id":"one","title":"1","createdAt":t-978307200-86400*40})).unwrap()]),("/b".into(),vec![serde_json::from_value(json!({"id":"two","title":"2","updatedAt":t-978307200})).unwrap()])],logs:HashMap::from([("one".into(),serde_json::from_value(json!({"id":"one","activity":[{"date":t,"model":"a","turn":"x"}],"usage":[{"date":t-3600,"model":"b","total":200},{"date":t,"model":"a","total":100,"input":80,"cached":40,"written":10,"output":18}],"latestTotal":300,"hasGap":false,"quotaStamp":t-3600,"quota":[{"name":"周","used":50}]})).unwrap())]),partial:false,activity_only_agents:BTreeSet::new()};
        let sample = source.logs["one"].usage[1].clone();
        let live = Live::from([(
            ("/a".into(), "one".into()),
            vec![(300, sample.clone()), (400, sample)],
        )]);
        let stats = source
            .aggregate(&Filter::default(), &live, &now, &|| false)
            .unwrap();
        assert_eq!(
            (
                stats.range.count,
                stats.total.total,
                stats.active,
                stats.known,
                stats.days
            ),
            (41, 400, 2, 1, 2)
        );
        assert_eq!(stats.total.parts(), [None; 5]);
        assert!(stats.partial);
        let filter = Filter {
            project: Some("/a".into()),
            model: Some("a".into()),
            agent: None,
            period: UsagePeriod::Today,
        };
        let stats = source.aggregate(&filter, &live, &now, &|| false).unwrap();
        assert_eq!(
            (stats.total.count, stats.active, stats.buckets[&0].sessions),
            (2, 1, 1)
        );
        assert_eq!(
            stats.total.parts(),
            [Some(60), Some(80), Some(20), Some(36), Some(4)]
        );
        assert_eq!(stats.total.hit().as_deref(), Some("50.0%"));
        assert!(!stats.partial);
        assert_eq!(stats.quota.unwrap().1[0].name, "周");
        assert!(source.aggregate(&filter, &live, &now, &|| true).is_none());
    }

    #[test]
    fn activity_only_agents_count_sessions_without_fabricating_usage() {
        let now: Zoned = "2026-12-23T00:10[Asia/Shanghai]".parse().unwrap();
        let t = now.timestamp().as_second();
        let activity: RolloutUsageEntry = serde_json::from_value(json!({
            "id":"cursor:one",
            "activity":[{"date":t,"model":"未提供模型","turn":"Cursor-activity"}],
            "usage":[],
            "quota":[],
            "hasGap":false
        }))
        .unwrap();
        let source = Source {
            projects: vec![(
                "/a".into(),
                vec![
                    serde_json::from_value(
                        json!({"id":"cursor:one","title":"Cursor","agent":"Cursor"}),
                    )
                    .unwrap(),
                    serde_json::from_value(
                        json!({"id":"cursor:two","title":"Cursor","agent":"Cursor"}),
                    )
                    .unwrap(),
                ],
            )],
            logs: HashMap::from([
                ("cursor:one".into(), activity.clone()),
                (
                    "cursor:two".into(),
                    serde_json::from_value(json!({
                        "id":"cursor:two",
                        "activity":[{"date":t,"model":"未提供模型","turn":"Cursor-activity"}],
                        "usage":[],
                        "quota":[],
                        "hasGap":false
                    }))
                    .unwrap(),
                ),
            ]),
            partial: false,
            activity_only_agents: BTreeSet::from(["Cursor".into()]),
        };
        let stats = source
            .aggregate(&Filter::default(), &Live::default(), &now, &|| false)
            .unwrap();
        assert_eq!(stats.total.count, 0);
        assert_eq!(stats.total.total, 0);
        assert_eq!(stats.active, 2);
        assert_eq!(stats.by_agent[0].data.sessions, 2);
        assert_eq!(stats.unmetered_agents, BTreeSet::from(["Cursor".into()]));

        let filter = Filter {
            agent: Some("Cursor".into()),
            ..Default::default()
        };
        let stats = source
            .aggregate(&filter, &Live::default(), &now, &|| false)
            .unwrap();
        assert_eq!(stats.active, 2);
        assert_eq!(stats.total.count, 0);
    }
}
