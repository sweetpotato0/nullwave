use super::*;
use regex::Regex;
use std::{collections::HashSet, path::Path, sync::LazyLock};

#[derive(Clone, Default)]
pub(in crate::app) struct Parts {
    pub paths: Vec<String>,
    pub images: Vec<chat::Attachment>,
    pub local_images: Vec<Arc<str>>,
}

impl Parts {
    // Keep references lazy. Restoring history itself must not read files or use the network.
    pub(in crate::app) fn restore_image(&mut self, part: &Value) -> bool {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        if self.images.len() + self.local_images.len() >= 8 {
            return false;
        }
        let source = part["url"]
            .as_str()
            .or_else(|| part["image_url"].as_str())
            .or_else(|| part["imageUrl"].as_str())
            .or_else(|| part["path"].as_str());
        if let Some(url) = source.filter(|s| {
            !s.is_empty()
                && s.len() <= 8192
                && !s.starts_with("data:")
                && (s.starts_with("https://") || s.starts_with("file://") || !s.contains("://"))
        }) {
            self.local_images.push(Arc::from(url));
            return true;
        }
        let inline = source
            .and_then(|url| url.strip_prefix("data:"))
            .and_then(|data| data.split_once(";base64,"));
        let claude = &part["source"];
        let Some((mime, encoded)) = inline.or_else(|| {
            if let Some(mime) = part["mimeType"].as_str() {
                return Some((mime, part["data"].as_str()?));
            }
            if claude["type"] != "base64" {
                return None;
            }
            Some((claude["media_type"].as_str()?, claude["data"].as_str()?))
        }) else {
            return false;
        };
        let Some(format) = gpui::ImageFormat::from_mime_type(mime) else {
            return false;
        };
        let remaining =
            chat::IMAGE_BYTES.saturating_sub(self.images.iter().map(|i| i.bytes.len()).sum());
        if encoded.len() > remaining.div_ceil(3) * 4 {
            return false;
        }
        let Ok(bytes) = STANDARD.decode(encoded) else {
            return false;
        };
        if bytes.len() > remaining {
            return false;
        }
        let name = format!("图片 {}.{}", self.images.len() + 1, format.extension());
        let Ok(image) = composer::images::decode(name, bytes) else {
            return false;
        };
        if image.mime != format.mime_type() {
            return false;
        }
        self.images.push(image);
        true
    }
}

impl Chat {
    pub(in crate::app) fn keep_attachments(&mut self, prompt: chat::Submission) {
        let paths = prompt
            .skills
            .into_iter()
            .map(|s| s.path)
            .collect::<Vec<_>>();
        if paths.is_empty() && prompt.images.is_empty() {
            return;
        }
        self.keep_parts(Parts {
            paths,
            images: prompt.images,
            local_images: vec![],
        });
    }

    pub(in crate::app) fn keep_parts(&mut self, parts: Parts) {
        let Some(index) = self.messages.len().checked_sub(1) else {
            return;
        };
        self.transcript.invalidate(index);
        self.source_parts.insert(index, parts);
        // Compressed input alone cannot bound the size of decoded thumbnails.
        let mut left = 2 * chat::IMAGE_BYTES;
        let mut pixels = 8_000_000u64;
        let mut count = 64;
        for (&i, part) in self.source_parts.iter_mut().rev() {
            let count_before = part.images.len();
            part.images.retain(|image| {
                let size = u64::from(image.dimensions.0) * u64::from(image.dimensions.1);
                if image.bytes.len() > left || size > pixels || count == 0 {
                    return false;
                }
                left -= image.bytes.len();
                pixels -= size;
                count -= 1;
                true
            });
            if count_before != part.images.len() {
                self.transcript.invalidate(i);
            }
        }
    }
}

#[derive(Clone)]
pub(in crate::app) enum Target {
    File(PathBuf, Option<usize>),
    Web(String),
    Image(chat::Attachment),
}

#[derive(Clone)]
pub(in crate::app) struct Reference {
    pub title: String,
    pub detail: String,
    pub target: Target,
}

pub(super) type Prompts = Vec<(String, Parts)>;

impl Slot {
    pub(in crate::app) fn prompt_count(&self) -> usize {
        match &self.kind {
            Kind::Chat(chat) => chat.messages.iter().filter(|(r, _)| r == "你").count(),
            Kind::Cli(_, term) => term.iter().flat_map(|t| t.prompts()).count(),
        }
    }
    pub(super) fn prompts(&self) -> Prompts {
        match &self.kind {
            Kind::Chat(chat) => chat
                .messages
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, (role, _))| role == "你")
                .map(|(i, (_, text))| {
                    (
                        text.clone(),
                        chat.source_parts.get(&i).cloned().unwrap_or_default(),
                    )
                })
                .collect(),
            Kind::Cli(_, term) => term
                .iter()
                .flat_map(|t| t.prompts())
                .map(|text| (text.clone(), Parts::default()))
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect(),
        }
    }
}

// Recognize a Markdown destination as a unit before scanning for a bare URL
// or an @-reference within it. Quoting mirrors composer::reference.
static DESTINATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?ix)
       \]\(\s*(?:<([^>\n]+)>|([^\s)]+))
       |(?:https?://|file:///|www\.)[^\s<>"，。！？；、）】]+
       |@"((?:\\.|[^"\\\n])+)"
       |(?:@|(?:^|[\s(（])(?:\./|/))[^\s<>"，。！？；、）】]+
       |(?:^|[\s(（])(?:[\pL\pN_.+-]+/)+[\pL\pN_.+-]+\.[a-z0-9]{1,12}(?:\#L[0-9-]+|:[0-9:]+)?
    "#,
    )
    .unwrap()
});

fn reference(root: &Path, text: &str, literal: bool) -> Option<Reference> {
    if text.is_empty() || text.len() > 8192 || text.chars().any(char::is_control) {
        return None;
    }
    if !literal
        && (text.contains("://")
            || text
                .get(..4)
                .is_some_and(|s| s.eq_ignore_ascii_case("www.")))
        && !text.starts_with("file://")
    {
        let addr = if text
            .get(..4)
            .is_some_and(|s| s.eq_ignore_ascii_case("www."))
        {
            format!("https://{text}")
        } else {
            text.to_owned()
        };
        let url = reqwest::Url::parse(&addr).ok()?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return None;
        }
        return Some(Reference {
            title: url.host_str()?.to_owned(),
            detail: url.to_string(),
            target: Target::Web(url.to_string()),
        });
    }
    let (path, line) = if literal {
        let raw = Path::new(text);
        let path = if raw.is_absolute() {
            raw.strip_prefix(root).ok()?
        } else {
            raw
        };
        files::validate(path).ok()?;
        (path.to_owned(), None)
    } else {
        file_link::resolve(root, None, text).ok()?
    };
    let mut title = path.file_name()?.to_string_lossy().into_owned();
    if let Some(n) = line {
        title.push_str(&format!(":{n}"));
    }
    Some(Reference {
        title,
        detail: root.join(&path).display().to_string(),
        target: Target::File(path, line),
    })
}

pub(super) fn collect(root: &Path, prompts: Prompts, cancel: &dyn Fn() -> bool) -> Vec<Reference> {
    let mut seen = HashSet::new();
    let mut result = vec![];
    let mut budget = 2 * 1024 * 1024;
    for (text, parts) in prompts {
        if cancel() || result.len() >= 1024 {
            break;
        }
        for image in parts.images {
            result.push(Reference {
                title: image.name.clone(),
                detail: String::new(),
                target: Target::Image(image),
            });
        }
        let mut add = |s: &str, literal: bool| {
            if let Some(r) = reference(root, s, literal)
                && r.detail.len() <= budget
                && seen.len() < 1024
                && seen.insert(r.detail.clone())
            {
                budget -= r.detail.len();
                result.push(r);
            }
        };
        for path in parts.paths {
            add(&path, true);
        }
        let mut body = text.as_str();
        if body
            .trim_start()
            .starts_with("# Files mentioned by the user:")
            && let Some((manifest, request)) = body.split_once("\n## My request:")
        {
            for line in manifest.lines().take(64) {
                if let Some((_, path)) = line.strip_prefix("## ").and_then(|s| s.split_once(": ")) {
                    add(path.trim(), true);
                }
            }
            body = request;
        }
        for hit in DESTINATION.captures_iter(body).take(512) {
            if cancel() {
                return vec![];
            }
            if let Some(path) = hit.get(1).or_else(|| hit.get(2)) {
                add(path.as_str(), false);
            } else if let Some(value) = hit.get(3) {
                let unquoted = value.as_str().replace("\\\"", "\"").replace("\\\\", "\\");
                add(&unquoted, true);
            } else {
                let whole = hit.get(0).unwrap();
                let s = whole
                    .as_str()
                    .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '(' | '（'));
                if s.starts_with('@')
                    && body[..whole.start()]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric())
                {
                    continue;
                }
                let value = s
                    .trim_start_matches('@')
                    .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '\'']);
                if !s.starts_with('@') && !value.contains('.') && !value.contains("://") {
                    continue;
                }
                add(value, false);
            }
        }
    }
    result.truncate(1024);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn newest_first_user_references_only() {
        let mut chat = Chat::default();
        chat.messages=vec![
            ("你".into(),"@src/lib.rs:4 www.example.com".into()),
            ("Codex".into(),"@do-not-include.rs https://ignored.org".into()),
            ("命令".into(),"/repo/log.txt".into()),
            ("你".into(),r#"看 @"文档/有 空格.md" [入口](src/lib.rs#L21) https://example.org/a.rs，@src/lib.rs"#.into()),
        ];
        let slot = Slot::new(Kind::Chat(chat));
        let rows = collect(Path::new("/repo"), slot.prompts(), &|| false);
        assert_eq!(
            rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
            ["有 空格.md", "lib.rs:21", "example.org", "www.example.com"]
        );
        assert_eq!(rows[1].detail, "/repo/src/lib.rs");
        assert!(collect(Path::new("/repo"), slot.prompts(), &|| true).is_empty());
    }

    #[test]
    fn rejects_outside_paths_and_credential_urls() {
        let text = "name@mail.com @../escape @/repo2/password file:///etc/passwd https://name:pass@example.com [bad](javascript:alert) [bad](%2E%2E/escape) https://example.org/";
        let rows = collect(
            Path::new("/repo"),
            vec![(text.into(), Parts::default())],
            &|| false,
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "example.org");
    }

    #[test]
    fn restored_attachments_and_manifests_are_not_lost() {
        let text =
            "# Files mentioned by the user:\n## 中文: /repo/文档 1.md\n## My request:\n看一下";
        let rows = collect(
            Path::new("/repo"),
            vec![(
                text.into(),
                Parts {
                    paths: vec!["notes.md".into()],
                    ..Default::default()
                },
            )],
            &|| false,
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].detail, "/repo/文档 1.md");
    }
}
