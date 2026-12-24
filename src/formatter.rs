//! Format draft text only. Saving and conflict detection stay with the editor.
use std::{io::Write, path::Path, process::Command, time::Duration};

pub const MAX_TEXT_BYTES: usize = 1024 * 1024;
const TOO_LARGE: &str = "格式化内容超过 1 MiB 上限。";

pub fn format_text(
    path: &Path,
    source: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, String> {
    if cancelled() {
        return Err("已取消".into());
    }
    if source.len() > MAX_TEXT_BYTES {
        return Err(TOO_LARGE.into());
    }
    if source.contains('\0') {
        return Err("无法格式化二进制文件。".into());
    }
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut result = match extension.as_str() {
        "json" | "geojson" => {
            let mut json = serde_json::from_str::<serde_json::Value>(source)
                .map_err(|e| format!("文件不是有效的 JSON，无法格式化。{e}"))?;
            json.sort_all_objects();
            // Limit indentation amplification even for deeply nested arrays.
            let mut bytes = vec![0; MAX_TEXT_BYTES];
            let mut output = &mut bytes[..];
            serde_json::to_writer_pretty(&mut output, &json).map_err(|_| TOO_LARGE)?;
            output.write_all(b"\n").map_err(|_| TOO_LARGE)?;
            let size = MAX_TEXT_BYTES - output.len();
            bytes.truncate(size);
            String::from_utf8(bytes).map_err(|_| "无法编码格式化后的文件。")?
        }
        "py" | "pyw" | "pyi" => {
            python(source, &extension, cancelled)?.unwrap_or_else(|| clean(source))
        }
        _ => clean(source),
    };
    if cancelled() {
        return Err("已取消".into());
    }
    if !result.ends_with('\n') {
        result.push('\n');
    }
    if result.len() > MAX_TEXT_BYTES {
        return Err(TOO_LARGE.into());
    }
    Ok(result)
}

fn clean(source: &str) -> String {
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let mut result = String::with_capacity(normalized.len());
    for line in normalized.split_inclusive('\n') {
        result.push_str(line.trim_end_matches([' ', '\t', '\n']));
        result.push('\n');
    }
    result
}

fn python(
    source: &str,
    extension: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<String>, String> {
    let filename = format!("draft.{extension}");
    let attempts: [(&str, &[&str]); 3] = [
        (
            "ruff",
            &["format", "--isolated", "--stdin-filename", &filename, "-"],
        ),
        ("black", &["--quiet", "--stdin-filename", &filename, "-"]),
        // Parsing only. Preserve comments and shebangs if no formatter is installed.
        (
            "python3",
            &[
                "-I",
                "-S",
                "-c",
                "import ast,sys; print(ast.unparse(ast.parse(sys.stdin.read())))",
            ],
        ),
    ];
    for (program, arguments) in attempts {
        if cancelled() {
            return Err("已取消".into());
        }
        if program == "python3" && source.contains('#') {
            continue;
        }
        let mut cmd = Command::new(program);
        cmd.current_dir("/")
            .args(arguments)
            .env_remove("PYTHONPATH");
        let output = match crate::process::capture(
            &mut cmd,
            Some(source.as_bytes()),
            MAX_TEXT_BYTES,
            false,
            Some(cancelled),
            Duration::from_secs(4),
        ) {
            Ok(out) => out,
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound) =>
            {
                continue
            }
            Err(e) => return Err(format!("Python 格式化失败。{e}")),
        };
        if output.status.is_some_and(|s| s.success())
            && !output.stdout.is_empty()
            && !output.stdout.contains(&0)
        {
            if let Ok(text) = String::from_utf8(output.stdout) {
                return Ok(Some(text.replace("\r\n", "\n").replace('\r', "\n")));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formatting_is_bounded_and_cancellable() {
        let json = Path::new("a.GeoJSON");
        let original = r#"{"z":"a/b","a":[true]}"#;
        assert_eq!(
            format_text(json, original, &|| false).unwrap(),
            "{\n  \"a\": [\n    true\n  ],\n  \"z\": \"a/b\"\n}\n"
        );
        assert!(format_text(json, "not-json", &|| false).is_err());
        assert!(format_text(json, original, &|| true).is_err());
        let text = Path::new("a.rs");
        assert_eq!(
            format_text(text, "甲 \t\r\n乙  \r\r", &|| false).unwrap(),
            "甲\n乙\n\n"
        );
        assert!(format_text(text, "a\0b", &|| false).is_err());
        assert!(format_text(text, &"s".repeat(MAX_TEXT_BYTES), &|| false).is_err());
        let nested = format!(
            "{}{}0{}",
            "[".repeat(60),
            "0,".repeat(12000),
            "]".repeat(60)
        );
        assert!(format_text(json, &nested, &|| false).is_err());
    }
    #[test]
    fn python_keeps_comments_and_never_executes_draft() {
        let src = "# 注释\nraise Exception('example')  \n";
        let out = format_text(Path::new("name.py"), src, &|| false).unwrap();
        assert!(out.starts_with("# 注释\n") && out.contains("raise Exception"));
    }
}
