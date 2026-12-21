use super::model::Policy;
use super::store::{CollaborationStore, StoreError, StoreResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyDecision {
    Allow,
    Deny,
    NeedsApproval,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActionContext {
    pub category: String,
    pub description: String,
    #[serde(default)]
    pub requested_path: Option<String>,
    #[serde(default)]
    pub risk_level: Option<String>,
}

pub fn evaluate(values: &Value, action: &ActionContext) -> (PolicyDecision, String) {
    let category = action.category.as_str();
    let mode = values
        .get("approvals")
        .and_then(|x| x.get(category))
        .and_then(Value::as_str)
        .unwrap_or("approval");
    match mode {
        "deny" => (PolicyDecision::Deny, format!("policy denies {}", category)),
        "approval" | "needs_approval" => (
            PolicyDecision::NeedsApproval,
            format!("{} requires approval", category),
        ),
        _ if action.risk_level.as_deref() == Some("high") => (
            PolicyDecision::NeedsApproval,
            "high risk action requires approval".into(),
        ),
        _ => (PolicyDecision::Allow, "allowed by inherited policy".into()),
    }
}

pub fn set(store: &mut CollaborationStore, policy: Policy, actor_id: &str) -> StoreResult<Policy> {
    if policy.workspace_id.trim().is_empty() {
        return Err(StoreError::Invalid("workspaceId is required".into()));
    }
    store.upsert_policy(&policy, actor_id)
}

pub fn validate_values(values: &Value) -> StoreResult<()> {
    let Some(object) = values.as_object() else {
        return Err(StoreError::Invalid(
            "policy values must be an object".into(),
        ));
    };
    if let Some(approvals) = object.get("approvals") {
        let Some(approvals) = approvals.as_object() else {
            return Err(StoreError::Invalid(
                "approvals policy must be an object".into(),
            ));
        };
        for (category, value) in approvals {
            if category.trim().is_empty() || category.len() > 128 {
                return Err(StoreError::Invalid(
                    "approval category must be 1..128 bytes".into(),
                ));
            }
            let Some(mode) = value.as_str() else {
                return Err(StoreError::Invalid(format!(
                    "approval policy for {category} must be a string"
                )));
            };
            if !matches!(mode, "allow" | "approval" | "needs_approval" | "deny") {
                return Err(StoreError::Invalid(format!(
                    "unknown approval policy for {category}: {mode}"
                )));
            }
        }
    }
    if let Some(completion) = object.get("completion") {
        if !completion.is_object() {
            return Err(StoreError::Invalid(
                "completion policy must be an object".into(),
            ));
        }
    }
    if let Some(autonomy) = object.get("autonomy") {
        let Some(autonomy) = autonomy.as_object() else {
            return Err(StoreError::Invalid(
                "autonomy policy must be an object".into(),
            ));
        };
        for key in ["allowSubtasks", "allowAgentInvites"] {
            if autonomy.get(key).is_some_and(|value| !value.is_boolean()) {
                return Err(StoreError::Invalid(format!(
                    "autonomy {key} must be boolean"
                )));
            }
        }
    }
    if let Some(budget) = object.get("budget") {
        let Some(budget) = budget.as_object() else {
            return Err(StoreError::Invalid(
                "budget policy must be an object".into(),
            ));
        };
        for key in [
            "modelCost",
            "requestCount",
            "runtimeSeconds",
            "concurrency",
            "toolCalls",
        ] {
            if let Some(value) = budget.get(key) {
                if value.is_null() {
                    continue;
                }
                let Some(limit) = value.as_f64() else {
                    return Err(StoreError::Invalid(format!(
                        "budget {key} must be a number or null"
                    )));
                };
                if !limit.is_finite() || limit < 0.0 {
                    return Err(StoreError::Invalid(format!(
                        "budget {key} must be finite and non-negative"
                    )));
                }
            }
        }
        if let Some(mode) = budget.get("onLimit") {
            let Some(mode) = mode.as_str() else {
                return Err(StoreError::Invalid(
                    "budget onLimit must be a string".into(),
                ));
            };
            if !matches!(mode, "approval" | "pause" | "deny") {
                return Err(StoreError::Invalid(format!(
                    "unknown budget onLimit mode: {mode}"
                )));
            }
        }
    }
    if let Some(shadow_review) = object.get("shadowReview") {
        let Some(shadow_review) = shadow_review.as_object() else {
            return Err(StoreError::Invalid(
                "shadowReview policy must be an object".into(),
            ));
        };
        if shadow_review.values().any(|value| !value.is_boolean()) {
            return Err(StoreError::Invalid(
                "shadowReview values must be booleans".into(),
            ));
        }
    }
    Ok(())
}

pub fn default_values() -> Value {
    json!({
        "completion": {"userConfirmation": true, "lowRiskAutoComplete": false},
        "autonomy": {"allowSubtasks": true, "allowAgentInvites": true},
        "approvals": {
            "file_write": "allow", "command": "approval", "network": "approval",
            "credential": "approval", "external_channel": "approval", "publish": "approval",
            "delete": "approval", "budget": "approval", "conflict": "approval",
            "final_confirmation": "approval"
        },
        "shadowReview": {"security": true, "release": true}
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn action_decision_is_configurable() {
        let action = ActionContext {
            category: "network".into(),
            description: "fetch source".into(),
            requested_path: None,
            risk_level: None,
        };
        assert!(matches!(
            evaluate(&json!({"approvals": {"network": "approval"}}), &action).0,
            PolicyDecision::NeedsApproval
        ));
        assert!(matches!(
            evaluate(&json!({"approvals": {"network": "deny"}}), &action).0,
            PolicyDecision::Deny
        ));
    }

    #[test]
    fn budget_limits_accept_null_as_unlimited() {
        let values = json!({
            "budget": {
                "modelCost": null,
                "requestCount": 12,
                "runtimeSeconds": null,
                "concurrency": 2,
                "toolCalls": null,
                "onLimit": "approval"
            }
        });
        assert!(validate_values(&values).is_ok());
    }

    #[test]
    fn budget_limits_reject_invalid_numbers() {
        for value in [json!("unlimited"), json!(-1)] {
            let values = json!({"budget": {"requestCount": value}});
            assert!(validate_values(&values).is_err());
        }
        assert!(validate_values(&json!({"budget": {"requestCount": 1.5}})).is_ok());
    }
}
