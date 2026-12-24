use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{collections::HashSet, path::Path, sync::Arc};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub path: String,
    pub detail: String,
}
impl Skill {
    pub fn list(result: &Value, root: &Path) -> Vec<Self> {
        let mut seen = HashSet::new();
        let mut output: Vec<_> = result["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|g| g["cwd"].as_str().is_some_and(|s| Path::new(s) == root))
            .flat_map(|g| g["skills"].as_array().into_iter().flatten())
            .filter(|s| s["enabled"] == true)
            .filter_map(|s| {
                let name = s["name"].as_str()?;
                let path = s["path"].as_str()?;
                if name.is_empty()
                    || name.len() > 256
                    || path.is_empty()
                    || path.len() > 4096
                    || !seen.insert(path)
                {
                    return None;
                }
                let detail = [
                    &s["interface"]["shortDescription"],
                    &s["shortDescription"],
                    &s["description"],
                ]
                .into_iter()
                .find_map(Value::as_str)
                .unwrap_or_default();
                Some(Self {
                    name: name.into(),
                    path: path.into(),
                    detail: detail.chars().take(240).collect(),
                })
            })
            .take(1024)
            .collect();
        output.sort_by_cached_key(|s| s.name.to_lowercase());
        output
    }
}
pub const IMAGE_BYTES: usize = 8 * 1024 * 1024;
#[derive(Clone)]
pub struct Attachment {
    pub name: String,
    pub preview: Arc<gpui::Image>,
    pub dimensions: (u32, u32),
    pub mime: &'static str,
    pub bytes: Arc<[u8]>,
}
#[derive(Clone, Default)]
pub struct Submission {
    pub text: String,
    pub skills: Vec<Skill>,
    pub images: Vec<Attachment>,
    pub model: Option<String>,
    pub effort: Option<String>,
}
impl Submission {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.text.trim().is_empty() || !self.images.is_empty(),
            "消息不能为空"
        );
        ensure!(
            self.text.len() <= 65536 && self.skills.len() <= 32,
            "消息超过 64 KiB 或技能过多"
        );
        ensure!(
            self.images.len() <= 8
                && self.images.iter().map(|i| i.bytes.len()).sum::<usize>() <= IMAGE_BYTES,
            "每条消息最多 8 张图片，共 8 MiB"
        );
        Ok(())
    }
    pub fn preview(&self) -> String {
        if self.images.is_empty() {
            self.text.clone()
        } else {
            format!("[{} 张图片] {}", self.images.len(), self.text)
        }
    }
    pub fn input(&self) -> Vec<Value> {
        let mut rows:Vec<_>=self.images.iter().map(|i|json!({"type":"image","url":format!("data:{};base64,{}",i.mime,STANDARD.encode(&i.bytes))})).collect();
        if !self.text.is_empty() {
            rows.push(json!({"type":"text","text":self.text,"text_elements":[]}))
        }
        for s in &self.skills {
            rows.push(json!({"type":"skill","name":s.name,"path":s.path}))
        }
        rows
    }
}
pub fn queue_item(value: &Value) -> Option<super::QueueItem> {
    let id = value["id"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 256)?;
    let client_id = value["clientUserMessageId"]
        .as_str()
        .filter(|value| !value.is_empty() && value.len() <= 256)?;
    let input = value["input"].as_array()?;
    let text = input
        .iter()
        .take(128)
        .filter(|item| matches!(item["type"].as_str(), Some("text" | "input_text")))
        .filter_map(|item| item["text"].as_str())
        .take(32)
        .collect::<Vec<_>>()
        .join("");
    let images = input
        .iter()
        .take(128)
        .filter(|item| item["type"] == "image")
        .count()
        .min(8);
    Some(super::QueueItem {
        id: id.into(),
        client_id: client_id.into(),
        preview: if images == 0 {
            text.chars().take(4096).collect()
        } else {
            format!(
                "[{images} 张图片] {}",
                text.chars().take(4096).collect::<String>()
            )
        },
        image_count: images,
    })
}
pub struct Question {
    pub id: String,
    pub header: String,
    pub prompt: String,
    pub options: Vec<(String, String)>,
    pub free: bool,
    pub secret: bool,
    pub selected: Option<usize>,
    pub text: String,
}
pub struct Questions {
    pub id: Value,
    pub items: Vec<Question>,
}
impl Questions {
    pub fn parse(id: &Value, p: &Value) -> Option<Self> {
        let rows = p["questions"].as_array()?;
        if !(1..=16).contains(&rows.len()) {
            return None;
        }
        let mut seen = HashSet::new();
        let mut items = Vec::new();
        for q in rows {
            let key = q["id"].as_str()?;
            if key.is_empty() || !seen.insert(key) || key.len() > 256 {
                return None;
            }
            let mut options = Vec::new();
            for o in q["options"].as_array().into_iter().flatten() {
                let name = o["label"].as_str()?;
                if name.trim().is_empty() || name.len() > 4096 || options.len() >= 32 {
                    return None;
                }
                options.push((
                    name.into(),
                    o["description"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(1024)
                        .collect(),
                ))
            }
            items.push(Question {
                id: key.into(),
                header: q["header"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(200)
                    .collect(),
                prompt: q["question"].as_str()?.chars().take(4096).collect(),
                free: options.is_empty() || q["isOther"] == true,
                secret: q["isSecret"] == true,
                options,
                selected: None,
                text: String::new(),
            })
        }
        Some(Self {
            id: id.clone(),
            items,
        })
    }
    pub fn answers(&self) -> Option<Value> {
        let mut answer = json!({});
        for q in &self.items {
            let value = if q.free && !q.text.trim().is_empty() {
                q.text.trim()
            } else {
                &q.options.get(q.selected?)?.0
            };
            answer[&q.id] = json!({"answers":[value]})
        }
        Some(answer)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn answers_are_complete_and_skills_are_project_scoped() {
        let value = json!({"questions":[{"id":"choice","question":"选择","options":[{"label":"A"},{"label":"B"}]},{"id":"free","question":"回答","isSecret":true}]});
        let mut q = Questions::parse(&json!(5), &value).unwrap();
        q.items[0].selected = Some(1);
        assert!(q.answers().is_none());
        q.items[1].text = "  value  ".into();
        assert_eq!(
            q.answers().unwrap(),
            json!({"choice":{"answers":["B"]},"free":{"answers":["value"]}})
        );
        let skill = json!({"enabled":true,"name":"check","path":"/p/SKILL.md"});
        let list = Skill::list(
            &json!({"data":[{"cwd":"/other","skills":[{"enabled":true,"name":"wrong","path":"x"}]},{"cwd":"/p","skills":[skill.clone(),skill,{"enabled":false,"name":"off","path":"off"}]}]}),
            Path::new("/p"),
        );
        assert_eq!(list.len(), 1);
        let input = Submission {
            text: "$check".into(),
            skills: list,
            ..Default::default()
        }
        .input();
        assert_eq!(input[1]["path"], "/p/SKILL.md");
    }
}
