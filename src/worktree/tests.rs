use super::*;
use std::io::Write;
use uuid::Uuid;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nw-worktree-{}", Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn status_consumes_both_paths_of_a_rename() {
    let data = b"# branch.oid abc\0# branch.head feature\x002 R. new\0# branch.head old\0? other\0";
    assert_eq!(status(data), ("abc", Some("feature"), 2));
    assert_eq!(status(b"# branch.head (detached)\0"), ("", None, 0));
}

#[test]
fn rollout_retries_partial_rows_skips_large_rows_and_recovers_after_replacement() {
    let dir = Temp::new();
    let path = dir.0.join("rollout.jsonl");
    let event = |cwd: &str| {
        serde_json::json!({
            "payload": { "item": { "type": "CommandExecution", "cwd": cwd } }
        })
        .to_string()
    };
    fs::write(
        &path,
        format!(
            "{}\n{}",
            event("/first"),
            event("file://localhost/two%20words")
        ),
    )
    .unwrap();
    let mut rollout = history::Rollout::default();
    let first = PathBuf::from("/first");
    assert_eq!(
        rollout.update(&path, None, &|| false).unwrap(),
        std::slice::from_ref(&first)
    );
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(
        file,
        "\n{}\n{}",
        "x".repeat(1024 * 1024 + 1),
        event("/third")
    )
    .unwrap();
    assert!(rollout.update(&path, None, &|| true).is_err());
    let paths = [first, PathBuf::from("/two words"), PathBuf::from("/third")];
    assert_eq!(rollout.update(&path, None, &|| false).unwrap(), paths);
    assert_eq!(rollout.update(&path, None, &|| false).unwrap(), paths);
    let replacement = dir.0.join("new.jsonl");
    fs::write(&replacement, format!("{}\n", event("/replacement"))).unwrap();
    fs::rename(&replacement, &path).unwrap();
    assert_eq!(
        rollout.update(&path, None, &|| false).unwrap(),
        [PathBuf::from("/replacement")]
    );
    fs::write(&path, b"").unwrap();
    assert!(rollout.update(&path, None, &|| false).unwrap().is_empty());
    let link = dir.0.join("link.jsonl");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(rollout.update(&link, None, &|| false).is_err());
}

#[test]
fn live_paths_are_bounded_and_keep_recent_directories() {
    let mut hints = history::Hints::default();
    for index in 0..300 {
        let path = format!("/project/{index}");
        let dirs = hints.record(None, Some(&path), &[]).unwrap();
        assert!(dirs.len() <= 256);
        assert_eq!(dirs.last().unwrap(), Path::new(&path));
        assert!(hints.record(None, Some(&path), &[]).is_none());
    }
}

#[test]
fn terminal_lookups_scope_identity_and_select_numeric_index_version() {
    let home = Temp::new();
    let project = Temp::new();
    let other = Temp::new();
    let id = "12345678-1234-4234-8234-123456789abc";
    let second = "12345678-1234-4234-8234-12345abcdef0";
    fs::write(home.0.join("state_9.sqlite"), b"invalid").unwrap();
    let db = rusqlite::Connection::open(home.0.join("state_10.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE threads(id TEXT PRIMARY KEY,cwd TEXT,source TEXT,archived INTEGER,updated_at INTEGER);").unwrap();
    let insert = |key| {
        db.execute(
            "INSERT INTO threads VALUES(?1,?2,'cli',0,1)",
            [key, project.0.to_str().unwrap()],
        )
        .unwrap();
    };
    insert(id);
    assert!(
        terminal::by_prefix(&home.0, &project.0, &id[..29], false, &|| false)
            .unwrap()
            .is_some()
    );
    assert!(terminal::by_prefix(&home.0, &other.0, id, false, &|| false)
        .unwrap()
        .is_none());
    insert(second);
    assert!(
        terminal::by_prefix(&home.0, &project.0, &id[..29], false, &|| false)
            .unwrap()
            .is_none()
    );
    let known = HashSet::from([id.to_owned(), second.to_owned()]);
    assert_eq!(
        terminal::latest(&home.0, &project.0, &known, &|| false).unwrap(),
        None
    );
    db.execute("UPDATE threads SET updated_at=2 WHERE id=?1", [id])
        .unwrap();
    assert_eq!(
        terminal::latest(&home.0, &project.0, &known, &|| false)
            .unwrap()
            .as_deref(),
        Some(id)
    );

    let claude = home.0.join("projects/example");
    fs::create_dir_all(&claude).unwrap();
    fs::write(
        claude.join(format!("{id}.jsonl")),
        serde_json::json!({
            "sessionId":id, "cwd":project.0
        })
        .to_string(),
    )
    .unwrap();
    assert!(terminal::has_claude(&home.0, &project.0, id, &|| false).unwrap());
    assert!(!terminal::has_claude(&home.0, &other.0, id, &|| false).unwrap());
}
