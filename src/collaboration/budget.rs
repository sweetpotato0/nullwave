use super::model::Usage;
use super::store::{CollaborationStore, StoreResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BudgetLimits {
    pub model_cost: Option<f64>,
    pub request_count: Option<f64>,
    pub runtime_seconds: Option<f64>,
    pub concurrency: Option<f64>,
    pub tool_calls: Option<f64>,
    #[serde(default = "default_on_limit")]
    pub on_limit: String,
}

fn default_on_limit() -> String {
    "approval".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BudgetDecision {
    pub allowed: bool,
    pub needs_approval: bool,
    pub reason: String,
    pub used: Value,
}

impl BudgetLimits {
    pub fn from_policy(values: &Value) -> Self {
        let budget = values.get("budget").unwrap_or(values);
        let number = |key: &str| budget.get(key).and_then(Value::as_f64);
        Self {
            model_cost: number("modelCost").or_else(|| number("model_cost")),
            request_count: number("requestCount").or_else(|| number("request_count")),
            runtime_seconds: number("runtimeSeconds").or_else(|| number("runtime_seconds")),
            concurrency: number("concurrency"),
            tool_calls: number("toolCalls").or_else(|| number("tool_calls")),
            on_limit: budget
                .get("onLimit")
                .and_then(Value::as_str)
                .filter(|value| matches!(*value, "approval" | "pause" | "deny"))
                .unwrap_or("approval")
                .into(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.model_cost.is_none()
            && self.request_count.is_none()
            && self.runtime_seconds.is_none()
            && self.concurrency.is_none()
            && self.tool_calls.is_none()
    }
}

pub fn record(store: &mut CollaborationStore, usage: Usage, actor_id: &str) -> StoreResult<()> {
    store.record_usage(usage, actor_id)
}

pub fn evaluate(
    store: &CollaborationStore,
    workspace_id: &str,
    limits: &BudgetLimits,
) -> StoreResult<BudgetDecision> {
    let summary = store.usage_summary(workspace_id)?;
    let used = aggregate_metrics(&summary);
    let checks = [
        ("model_cost", limits.model_cost),
        ("request_count", limits.request_count),
        ("runtime_seconds", limits.runtime_seconds),
        ("concurrency", limits.concurrency),
        ("tool_calls", limits.tool_calls),
    ];
    for (metric, limit) in checks {
        if let Some(limit) = limit {
            if used.get(metric).and_then(Value::as_f64).unwrap_or(0.0) >= limit {
                return Ok(BudgetDecision {
                    allowed: false,
                    needs_approval: true,
                    reason: format!("{metric} reached configured limit"),
                    used: Value::Object(used),
                });
            }
        }
    }
    Ok(BudgetDecision {
        allowed: true,
        needs_approval: false,
        reason: "within configured budget".into(),
        used: Value::Object(used),
    })
}

pub fn evaluate_task_start_excluding(
    store: &CollaborationStore,
    workspace_id: &str,
    _task_id: &str,
    _agent_id: &str,
    limits: &BudgetLimits,
    exemptions: &std::collections::HashSet<String>,
) -> StoreResult<BudgetDecision> {
    if limits.is_empty() {
        return Ok(BudgetDecision {
            allowed: true,
            needs_approval: false,
            reason: "no budget limit configured".into(),
            used: json!({}),
        });
    }
    let summary = store.usage_summary(workspace_id)?;
    let mut used = aggregate_metrics(&summary);
    let active = store.active_run_count(workspace_id, None, None)? as f64;
    used.insert("concurrency".into(), json!(active));
    for (metric, limit) in [
        ("model_cost", limits.model_cost),
        ("request_count", limits.request_count),
        ("runtime_seconds", limits.runtime_seconds),
        ("concurrency", limits.concurrency),
        ("tool_calls", limits.tool_calls),
    ] {
        if exemptions.contains(metric) {
            continue;
        }
        if let Some(limit) = limit {
            if used.get(metric).and_then(Value::as_f64).unwrap_or(0.0) >= limit {
                return Ok(BudgetDecision {
                    allowed: false,
                    needs_approval: true,
                    reason: format!("{metric} reached configured limit"),
                    used: Value::Object(used),
                });
            }
        }
    }
    Ok(BudgetDecision {
        allowed: true,
        needs_approval: false,
        reason: "within configured budget".into(),
        used: Value::Object(used),
    })
}

fn aggregate_metrics(summary: &[Value]) -> serde_json::Map<String, Value> {
    let mut totals = std::collections::BTreeMap::<String, f64>::new();
    for entry in summary {
        if let (Some(metric), Some(amount)) = (entry["metric"].as_str(), entry["amount"].as_f64()) {
            *totals.entry(metric.to_owned()).or_default() += amount;
        }
    }
    totals
        .into_iter()
        .map(|(metric, amount)| (metric, json!(amount)))
        .collect()
}
