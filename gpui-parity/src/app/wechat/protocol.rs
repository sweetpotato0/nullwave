use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{SystemTime, UNIX_EPOCH},
};
use unicode_segmentation::UnicodeSegmentation;
use uuid::Uuid;

pub const DEFAULT_BASE: &str = "https://ilinkai.weixin.qq.com";
pub const INPUT_LIMIT: usize = 8192;
pub const RESPONSE_LIMIT: usize = 1 << 20;
pub const INVALID_CONTEXT: &str = "回复凭据已失效，请在微信中重新发一条消息。";
pub const EXPIRED: &str = "微信登录已失效，请重新扫码绑定。";
pub const INVALID: &str = "微信返回的数据无法识别，请稍后重试。";
pub type Outcome<T> = Result<T, &'static str>;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

// Accept a host only. Never send the bearer token to a server-provided path or port.
pub fn base_url(raw: &str) -> &str {
    let base = raw.strip_suffix('/').unwrap_or(raw);
    if let Some(host) = base.strip_prefix("https://")
        && host.len() <= 253
        && host.ends_with(".weixin.qq.com")
        && host.split('.').all(|part| {
            (1..=63).contains(&part.len())
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
    {
        base
    } else {
        DEFAULT_BASE
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    pub bot_token: String,
    #[serde(rename = "baseURL")]
    pub base: String,
    #[serde(rename = "accountID")]
    pub account: String,
    #[serde(rename = "userID", default, deserialize_with = "optional_user")]
    pub user: String,
    pub saved_at: f64,
}

fn optional_user<'de, D: serde::Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(de)?.unwrap_or_default())
}

impl Credentials {
    pub fn valid(&self) -> bool {
        [&self.account, &self.user, &self.bot_token]
            .iter()
            .all(|s| !s.trim().is_empty() && s.len() <= 8192 && !s.chars().any(char::is_control))
    }
    pub fn message(&self, context: &str, text: &str) -> Value {
        json!({"msg":{"from_user_id":"","to_user_id":self.user,
           "client_id":format!("nullwave-{}",Uuid::new_v4()),"message_type":2,"message_state":2,
           "context_token":context,"item_list":[{"type":1,"text_item":{"text":text}}]}})
    }
}

fn field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key].as_str().or_else(|| v["data"][key].as_str())
}

pub fn qr(v: &Value) -> Outcome<(&str, &str)> {
    let id = field(v, "qrcode")
        .or_else(|| field(v, "qrcode_id"))
        .unwrap_or_default();
    let data = field(v, "qrcode_img_content")
        .or_else(|| field(v, "qrcode_url"))
        .unwrap_or_default();
    if !(1..=4096).contains(&id.len()) || !(1..=2048).contains(&data.len()) {
        return Err("微信没有返回有效的二维码，请稍后重试。");
    }
    Ok((id, data))
}

pub enum Pairing {
    Waiting,
    Scanned,
    Redirect(String),
    Verify,
    Expired,
    Confirmed(Credentials),
}
pub fn pairing(v: &Value, base: &str) -> Outcome<Pairing> {
    Ok(
        match field(v, "status")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "scaned" | "scanned" => Pairing::Scanned,
            "scaned_but_redirect" => Pairing::Redirect(
                base_url(&format!(
                    "https://{}",
                    field(v, "redirect_host").unwrap_or_default()
                ))
                .into(),
            ),
            "need_verifycode" => Pairing::Verify,
            "verify_code_blocked" => return Err("配对码错误次数过多，请稍后重新扫码。"),
            "binded_redirect" => return Err("微信已绑定，请关闭后重新开启插件以恢复连接。"),
            "expired" => Pairing::Expired,
            "confirmed" => {
                let saved = Credentials {
                    bot_token: field(v, "bot_token").unwrap_or_default().into(),
                    account: field(v, "ilink_bot_id").unwrap_or_default().into(),
                    user: field(v, "ilink_user_id").unwrap_or_default().into(),
                    base: base_url(field(v, "baseurl").unwrap_or(base)).into(),
                    // Swift JSONEncoder stores Date as seconds since 2001-01-01.
                    saved_at: now_ms() as f64 / 1000. - 978307200.,
                };
                if !saved.valid() {
                    return Err("微信确认成功，但没有返回完整的连接凭据。");
                }
                Pairing::Confirmed(saved)
            }
            _ => Pairing::Waiting,
        },
    )
}
pub fn validate(v: &Value) -> Outcome<()> {
    if !v.is_object() {
        return Err(INVALID);
    }
    let mut codes = [0; 2];
    for (i, key) in ["ret", "errcode"].iter().enumerate() {
        if !v[*key].is_null() {
            codes[i] = v[*key].as_i64().ok_or(INVALID)?;
        }
    }
    if codes.contains(&-14) {
        Err(EXPIRED)
    } else if codes.contains(&-2) {
        Err(INVALID_CONTEXT)
    } else if codes != [0, 0] {
        Err("微信服务暂时不可用，请稍后重试。")
    } else {
        Ok(())
    }
}

pub struct Letter {
    pub context: String,
    pub text: Option<String>,
    pub id: String,
    pub sender: String,
    pub time: i64,
}

pub struct Inbox {
    pub started: i64,
    seen: HashMap<String, i64>,
}
fn id_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}
impl Inbox {
    pub fn new(started: i64) -> Self {
        Self {
            started,
            seen: HashMap::new(),
        }
    }
    pub fn accept(&mut self, msg: &Value, account: &Credentials, now: i64) -> Option<Letter> {
        let sender = msg["from_user_id"].as_str()?;
        let context = msg["context_token"].as_str()?;
        if sender.is_empty()
            || sender != account.user
            || msg["message_type"] != 1
            || (!msg["to_user_id"].is_null()
                && msg["to_user_id"] != ""
                && msg["to_user_id"] != account.account)
            || (!msg["group_id"].is_null() && msg["group_id"] != "")
            || (!msg["message_state"].is_null()
                && msg["message_state"] != 0
                && msg["message_state"] != 2)
            || (!msg["delete_time_ms"].is_null()
                && !matches!(id_str(&msg["delete_time_ms"]).as_deref(), Some("0")))
            || !(1..=8192).contains(&context.len())
        {
            return None;
        }
        let items = msg["item_list"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let id = id_str(&msg["message_id"]).or_else(|| id_str(&items.first()?["msg_id"]))?;
        let time: i64 = id_str(&msg["create_time_ms"])
            .or_else(|| id_str(&items.first()?["create_time_ms"]))?
            .parse()
            .ok()?;
        if !(1..=128).contains(&id.len())
            || self.seen.contains_key(&id)
            || time < self.started
            || !(-30_000..=300_000).contains(&now.saturating_sub(time))
        {
            return None;
        }
        if self.seen.len() >= 1024 {
            self.seen.retain(|_, t| now.saturating_sub(*t) <= 300_000);
            if self.seen.len() >= 1024 {
                return None;
            }
        }
        self.seen.insert(id.clone(), time);
        let text = (!items.is_empty() && items.iter().all(|v| v["type"] == 1)).then(|| {
            items
                .iter()
                .filter_map(|v| v["text_item"]["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        });
        Some(Letter {
            context: context.into(),
            text,
            id,
            sender: sender.into(),
            time,
        })
    }
}

pub fn chunks(text: &str) -> Vec<String> {
    const SUFFIX: &str = "\n…内容已截断，请在 Mac 查看全文。";
    let mut result = vec![];
    let mut part = String::new();
    let mut used = 0;
    for c in text.graphemes(true) {
        let end = c.len() > 3500 || used + c.len() > 12000;
        let piece = if end { SUFFIX } else { c };
        if part.len() + piece.len() > 3500 {
            result.push(std::mem::take(&mut part));
        }
        part.push_str(piece);
        if end {
            break;
        }
        used += piece.len();
    }
    if !part.is_empty() {
        result.push(part)
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn account() -> Credentials {
        serde_json::from_value(json!({"accountID":"bot","userID":"me","botToken":"sample","savedAt":12.5,"baseURL":DEFAULT_BASE})).unwrap()
    }
    #[test]
    fn pairing_handles_nested_fields_and_restricts_origins() {
        assert_eq!(
            qr(&json!({"data":{"qrcode_id":"test","qrcode_url":"link"}})).unwrap(),
            ("test", "link")
        );
        assert!(qr(&json!({"qrcode":"a","qrcode_url":"b".repeat(2049)})).is_err());
        assert!(pairing(&json!({"status":"confirmed"}), DEFAULT_BASE).is_err());
        let Pairing::Confirmed(account)=pairing(&json!({"data":{"status":"confirmed","ilink_bot_id":"b","ilink_user_id":"u","bot_token":"sample","baseurl":"https://a.weixin.qq.com/"}}),DEFAULT_BASE).unwrap() else {panic!()};
        assert_eq!(account.base, "https://a.weixin.qq.com");
        assert_eq!(serde_json::to_value(account).unwrap()["userID"], "u");
        for bad in [
            "http://a.weixin.qq.com",
            "https://a.weixin.qq.com:443",
            "https://a.weixin.qq.com/other",
            "https://a.weixin.qq.com.attacker.org",
            "https://u@a.weixin.qq.com",
            "https://evil.com/.weixin.qq.com",
            "https://a..weixin.qq.com",
        ] {
            assert_eq!(base_url(bad), DEFAULT_BASE);
        }
        assert_eq!(validate(&json!({"ret":-2,"errcode":-14})), Err(EXPIRED));
    }
    #[test]
    fn accepts_only_fresh_direct_text_and_deduplicates_mixed_ids() {
        let mut inbox = Inbox::new(500_000);
        let a = account();
        let now = 900_000;
        let mut msg = json!({"from_user_id":"me","to_user_id":"bot","message_id":1234,"message_type":1,
          "context_token":"ctx","create_time_ms":"899990","item_list":[{"type":1,"text_item":{"text":"/s"}}]});
        for (key, bad) in [
            ("from_user_id", json!("other")),
            ("to_user_id", json!("other")),
            ("group_id", json!("group")),
            ("delete_time_ms", json!(1)),
            ("create_time_ms", json!(599999)),
            ("create_time_ms", json!(930001)),
            ("message_state", json!(1)),
            ("context_token", json!("")),
        ] {
            let mut m = msg.clone();
            m[key] = bad;
            assert!(inbox.accept(&m, &a, now).is_none());
        }
        assert_eq!(
            inbox.accept(&msg, &a, now).unwrap().text.as_deref(),
            Some("/s")
        );
        msg["message_id"] = json!("1234");
        assert!(inbox.accept(&msg, &a, now).is_none());
        msg["message_id"] = json!("next");
        msg["item_list"][0]["type"] = json!(2);
        assert!(inbox.accept(&msg, &a, now).unwrap().text.is_none());
    }
    #[test]
    fn replies_preserve_graphemes_and_have_bounded_chunks() {
        let s = "👩‍💻".repeat(1090);
        assert_eq!(chunks(&s).concat(), s);
        let parts = chunks(&s.repeat(2));
        assert!(parts.iter().all(|v| v.len() <= 3500));
        assert!(parts.last().unwrap().ends_with("请在 Mac 查看全文。"));
        assert_eq!(account().message("ctx", "消息")["msg"]["to_user_id"], "me");
    }
}
