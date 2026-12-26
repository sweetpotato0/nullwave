use super::model::SCHEMA_VERSION;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Only in-process content can use the larger budget. The line worker still
/// bounds every frame, including escaped strings and control metadata.
pub const MAX_CONTENT_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_LINE_BYTES: usize = 1024 * 1024;
pub const MAX_STRING_BYTES: usize = 256 * 1024;
pub const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

pub fn validate_payload(payload: &Value, body: bool) -> bool {
    if body {
        if let Some(object) = payload.as_object() {
            if let Some(content) = object.get("content").and_then(Value::as_str) {
                if content.len() > MAX_CONTENT_BYTES {
                    return false;
                }
                let metadata = object
                    .iter()
                    .filter(|(key, _)| key.as_str() != "content")
                    .collect::<std::collections::BTreeMap<_, _>>();
                return serde_json::to_vec(&metadata).is_ok_and(|v| v.len() <= MAX_STRING_BYTES);
            }
        }
    }
    payload.to_string().len() <= MAX_STRING_BYTES
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub schema_version: u32,
    pub request_id: String,
    pub operation: String,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub project_path: Option<String>,
    #[serde(default)]
    pub payload: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    pub schema_version: u32,
    pub request_id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorObject>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorObject {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_revision: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventEnvelope {
    pub schema_version: u32,
    pub event: String,
    pub workspace_id: String,
    pub revision: i64,
    pub payload: Value,
}

impl Response {
    pub fn success(request_id: impl Into<String>, result: Value) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            request_id: request_id.into(),
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn failure(request_id: impl Into<String>, error: ErrorObject) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            request_id: request_id.into(),
            ok: false,
            result: None,
            error: Some(error),
        }
    }
}

impl ErrorObject {
    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: "invalid_request".to_owned(),
            message: message.into(),
            current_revision: None,
            details: None,
        }
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self {
            code: "not_found".to_owned(),
            message: message.into(),
            current_revision: None,
            details: None,
        }
    }
    pub fn conflict(message: impl Into<String>, current_revision: Option<i64>) -> Self {
        Self {
            code: "conflict".to_owned(),
            message: message.into(),
            current_revision,
            details: None,
        }
    }
    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            code: "internal".to_owned(),
            message: message.into(),
            current_revision: None,
            details: None,
        }
    }
}

pub fn validate_request(request: &Request) -> Result<(), ErrorObject> {
    if request.schema_version != SCHEMA_VERSION {
        return Err(ErrorObject {
            code: "unsupported_schema".to_owned(),
            message: format!(
                "unsupported schema version {}, expected {}",
                request.schema_version, SCHEMA_VERSION
            ),
            current_revision: None,
            details: None,
        });
    }
    if request.request_id.trim().is_empty() || request.request_id.len() > 128 {
        return Err(ErrorObject::invalid("requestId must be 1..128 bytes"));
    }
    if request.operation.trim().is_empty() || request.operation.len() > 128 {
        return Err(ErrorObject::invalid("operation must be 1..128 bytes"));
    }
    if let Some(workspace_id) = &request.workspace_id {
        if workspace_id.len() > 128 {
            return Err(ErrorObject::invalid("workspaceId is too long"));
        }
    }
    let project_path_invalid = request
        .project_path
        .as_deref()
        .or_else(|| request.payload.get("projectPath").and_then(Value::as_str))
        .is_some_and(|path| path.len() > 4096 || path.contains('\0'));
    if project_path_invalid {
        return Err(ErrorObject::invalid(
            "projectPath must be at most 4096 bytes",
        ));
    }
    if !validate_payload(
        &request.payload,
        matches!(
            request.operation.as_str(),
            "message.create" | "message.respond" | "artifact.submit" | "artifact.version.create"
        ),
    ) {
        return Err(ErrorObject::invalid(
            "payload exceeds the collaboration request limit",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn body_budget_is_not_a_metadata_or_frame_budget() {
        let large = "文".repeat(MAX_STRING_BYTES / 3 + 1);
        assert!(validate_payload(&json!({"content":large}), true));
        assert!(!validate_payload(&json!({"content":large}), false));
        assert!(!validate_payload(
            &json!({"content":"ok","evidence":large}),
            true
        ));
        assert_eq!(MAX_LINE_BYTES, 1024 * 1024);
        assert_eq!(MAX_RESPONSE_BYTES, 4 * 1024 * 1024);
    }

    #[test]
    fn request_round_trip() {
        let request = Request {
            schema_version: SCHEMA_VERSION,
            request_id: "r1".into(),
            operation: "health".into(),
            workspace_id: None,
            project_path: None,
            payload: json!({"x": 1}),
        };
        let encoded = serde_json::to_string(&request).unwrap();
        let decoded: Request = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.request_id, "r1");
        validate_request(&decoded).unwrap();
    }

    #[test]
    fn rejects_wrong_version() {
        let request = Request {
            schema_version: 99,
            request_id: "r1".into(),
            operation: "health".into(),
            workspace_id: None,
            project_path: None,
            payload: Value::Null,
        };
        assert_eq!(
            validate_request(&request).unwrap_err().code,
            "unsupported_schema"
        );
    }
}
