use rusqlite::{params, Connection, Result};
use serde_json::{json, Value};

pub const CURRENT_VERSION: i64 = 14;

pub fn migrate(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;
         CREATE TABLE IF NOT EXISTS schema_meta (
           key TEXT PRIMARY KEY NOT NULL,
           value TEXT NOT NULL
         );
         INSERT OR IGNORE INTO schema_meta(key, value) VALUES ('version', '0');",
    )?;
    let version: i64 = connection.query_row(
        "SELECT CAST(value AS INTEGER) FROM schema_meta WHERE key='version'",
        [],
        |row| row.get(0),
    )?;
    if version < 1 {
        migration_batch(connection,
            "CREATE TABLE IF NOT EXISTS workspaces (
               id TEXT PRIMARY KEY NOT NULL,
               project_path TEXT NOT NULL,
               name TEXT NOT NULL,
               created_at TEXT NOT NULL,
               updated_at TEXT NOT NULL,
               revision INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS tasks (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               parent_id TEXT REFERENCES tasks(id) ON DELETE SET NULL,
               title TEXT NOT NULL,
               objective TEXT NOT NULL,
               kind TEXT NOT NULL,
               status TEXT NOT NULL,
               owner_agent_id TEXT,
               success_conditions TEXT NOT NULL DEFAULT '[]',
               required_artifacts TEXT NOT NULL DEFAULT '[]',
               risk_level TEXT NOT NULL DEFAULT 'normal',
               auto_complete_allowed INTEGER NOT NULL DEFAULT 0,
               revision INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL,
               updated_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS tasks_workspace_status ON tasks(workspace_id, status, updated_at);
             CREATE INDEX IF NOT EXISTS tasks_workspace_status_created ON tasks(workspace_id, status, created_at, id);
             CREATE INDEX IF NOT EXISTS tasks_parent ON tasks(parent_id);
             CREATE TABLE IF NOT EXISTS agents (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               role TEXT NOT NULL,
               name TEXT NOT NULL,
               capability TEXT NOT NULL DEFAULT '',
               status TEXT NOT NULL DEFAULT 'idle',
               policy_json TEXT NOT NULL DEFAULT '{}',
               created_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS agents_workspace ON agents(workspace_id, status);
             CREATE TABLE IF NOT EXISTS task_relations (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               from_task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
               to_task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
               relation_type TEXT NOT NULL,
               created_at TEXT NOT NULL,
               UNIQUE(from_task_id, to_task_id, relation_type)
             );
             CREATE INDEX IF NOT EXISTS relations_from ON task_relations(from_task_id);
             CREATE INDEX IF NOT EXISTS relations_to ON task_relations(to_task_id);
             CREATE TABLE IF NOT EXISTS messages (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
               reply_to_id TEXT REFERENCES messages(id) ON DELETE SET NULL,
               sender_id TEXT NOT NULL,
               recipient_id TEXT,
               message_type TEXT NOT NULL,
               status TEXT NOT NULL,
               content TEXT NOT NULL,
               expected_action TEXT,
               priority TEXT NOT NULL DEFAULT 'normal',
               due_at TEXT,
               evidence_json TEXT NOT NULL DEFAULT '{}',
               created_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS messages_task ON messages(task_id, created_at);
             CREATE INDEX IF NOT EXISTS messages_reply ON messages(reply_to_id, created_at);
             CREATE INDEX IF NOT EXISTS messages_workspace_status_created ON messages(workspace_id, status, created_at, id);
             CREATE TABLE IF NOT EXISTS artifacts (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
               producer_id TEXT NOT NULL,
               artifact_type TEXT NOT NULL,
               title TEXT NOT NULL,
               status TEXT NOT NULL,
               required INTEGER NOT NULL DEFAULT 0,
               latest_version INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS artifacts_task ON artifacts(task_id, status);
             CREATE TABLE IF NOT EXISTS artifact_versions (
               id TEXT PRIMARY KEY NOT NULL,
               artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
               version INTEGER NOT NULL,
               content TEXT NOT NULL,
               content_ref TEXT,
               evidence_json TEXT NOT NULL DEFAULT '{}',
               created_at TEXT NOT NULL,
               UNIQUE(artifact_id, version)
             );
             CREATE TABLE IF NOT EXISTS reviews (
               id TEXT PRIMARY KEY NOT NULL,
               artifact_id TEXT NOT NULL REFERENCES artifacts(id) ON DELETE CASCADE,
               version INTEGER NOT NULL,
               reviewer_id TEXT NOT NULL,
               result TEXT NOT NULL,
               comment TEXT NOT NULL DEFAULT '',
               created_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS reviews_artifact ON reviews(artifact_id, version, created_at);
             CREATE TABLE IF NOT EXISTS approvals (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               task_id TEXT REFERENCES tasks(id) ON DELETE CASCADE,
               run_id TEXT,
               kind TEXT NOT NULL,
               status TEXT NOT NULL,
               title TEXT NOT NULL,
               detail TEXT NOT NULL,
               requested_by TEXT NOT NULL,
               resolved_by TEXT,
               response TEXT,
               created_at TEXT NOT NULL,
               resolved_at TEXT
             );
             CREATE INDEX IF NOT EXISTS approvals_pending ON approvals(workspace_id, status, created_at);
             CREATE TABLE IF NOT EXISTS runs (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
               agent_id TEXT NOT NULL,
               status TEXT NOT NULL,
               input_json TEXT NOT NULL DEFAULT '{}',
               output_json TEXT NOT NULL DEFAULT '{}',
               attempt INTEGER NOT NULL DEFAULT 1,
               started_at TEXT,
               finished_at TEXT,
               created_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS runs_task ON runs(task_id, created_at);
             CREATE INDEX IF NOT EXISTS runs_workspace_task_created ON runs(workspace_id, task_id, created_at, id);
             CREATE TABLE IF NOT EXISTS events (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               object_type TEXT NOT NULL,
               object_id TEXT NOT NULL,
               actor_kind TEXT NOT NULL,
               actor_id TEXT NOT NULL,
               event_type TEXT NOT NULL,
               payload TEXT NOT NULL DEFAULT '{}',
               reason TEXT,
               revision INTEGER NOT NULL,
               created_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS events_workspace_revision ON events(workspace_id, revision, id);
             CREATE INDEX IF NOT EXISTS events_object ON events(object_type, object_id, revision);
             CREATE TABLE IF NOT EXISTS usage (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               task_id TEXT,
               run_id TEXT,
               metric TEXT NOT NULL,
               amount REAL NOT NULL,
               unit TEXT NOT NULL,
               source TEXT NOT NULL,
               exact INTEGER NOT NULL DEFAULT 0,
               created_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS usage_workspace_metric ON usage(workspace_id, metric, created_at);
             CREATE TABLE IF NOT EXISTS policies (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               project_id TEXT NOT NULL DEFAULT '',
               task_id TEXT NOT NULL DEFAULT '',
               agent_id TEXT NOT NULL DEFAULT '',
               values_json TEXT NOT NULL DEFAULT '{}',
               revision INTEGER NOT NULL DEFAULT 0,
               UNIQUE(workspace_id, project_id, task_id, agent_id)
             );
             CREATE TABLE IF NOT EXISTS memory_proposals (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               proposer_id TEXT NOT NULL,
               content TEXT NOT NULL,
               scope TEXT NOT NULL,
               status TEXT NOT NULL DEFAULT 'proposed',
               source_json TEXT NOT NULL DEFAULT '{}',
               created_at TEXT NOT NULL,
               resolved_at TEXT
             );
             CREATE INDEX IF NOT EXISTS memories_workspace_status ON memory_proposals(workspace_id, status, created_at);
             CREATE TABLE IF NOT EXISTS request_log (
               request_id TEXT PRIMARY KEY NOT NULL,
               response_json TEXT NOT NULL,
               created_at TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS plugins (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               manifest_json TEXT NOT NULL,
               enabled INTEGER NOT NULL DEFAULT 0,
               updated_at TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS triggers (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               trigger_type TEXT NOT NULL,
               config_json TEXT NOT NULL,
               enabled INTEGER NOT NULL DEFAULT 1,
               updated_at TEXT NOT NULL
             );
             UPDATE schema_meta SET value = '1' WHERE key = 'version';",
        )?;
    }
    if version < 2 {
        migration_batch(connection,
            "CREATE TABLE IF NOT EXISTS external_nonces (
               nonce TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               source TEXT NOT NULL,
               request_id TEXT NOT NULL,
               received_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS external_nonces_workspace ON external_nonces(workspace_id, received_at);
             UPDATE schema_meta SET value = '2' WHERE key = 'version';",
        )?;
    }
    if version < 3 {
        migration_transaction(connection, || {
            if !has_column(connection, "usage", "idempotency_key")? {
                connection.execute_batch("ALTER TABLE usage ADD COLUMN idempotency_key TEXT;")?;
            }
            connection.execute_batch(
                "CREATE UNIQUE INDEX IF NOT EXISTS usage_idempotency_key ON usage(workspace_id, idempotency_key) WHERE idempotency_key IS NOT NULL;
             CREATE TABLE IF NOT EXISTS workspace_external_secrets (
               workspace_id TEXT PRIMARY KEY NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               secret_ref TEXT NOT NULL,
               created_at TEXT NOT NULL
             );
             UPDATE schema_meta SET value = '3' WHERE key = 'version';",
            )
        })?;
    }
    if version < 4 {
        migration_transaction(connection, || {
            if !has_column(connection, "tasks", "workspace_mode")? {
                connection.execute_batch(
                    "ALTER TABLE tasks ADD COLUMN workspace_mode TEXT NOT NULL DEFAULT 'shared_write';",
                )?;
            }
            if !has_column(connection, "tasks", "worktree_enabled")? {
                connection.execute_batch(
                    "ALTER TABLE tasks ADD COLUMN worktree_enabled INTEGER NOT NULL DEFAULT 0;",
                )?;
            }
            if !has_column(connection, "tasks", "worktree_path")? {
                connection.execute_batch("ALTER TABLE tasks ADD COLUMN worktree_path TEXT;")?;
            }
            connection.execute_batch("UPDATE schema_meta SET value = '4' WHERE key = 'version';")
        })?;
    }
    if version < 5 {
        migration_batch(connection,
            "CREATE TABLE IF NOT EXISTS project_memories (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               proposal_id TEXT NOT NULL UNIQUE REFERENCES memory_proposals(id) ON DELETE CASCADE,
               content TEXT NOT NULL,
               scope TEXT NOT NULL,
               source_json TEXT NOT NULL DEFAULT '{}',
               status TEXT NOT NULL DEFAULT 'active',
               valid_until TEXT,
               created_at TEXT NOT NULL,
               updated_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS project_memories_workspace_status ON project_memories(workspace_id, status, updated_at);
             CREATE TABLE IF NOT EXISTS memory_references (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               memory_id TEXT NOT NULL REFERENCES project_memories(id) ON DELETE CASCADE,
               task_id TEXT REFERENCES tasks(id) ON DELETE CASCADE,
               artifact_id TEXT REFERENCES artifacts(id) ON DELETE CASCADE,
               actor_id TEXT NOT NULL,
               created_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS memory_references_memory ON memory_references(memory_id, created_at);
             UPDATE schema_meta SET value = '5' WHERE key = 'version';",
        )?;
    }
    if version < 6 {
        migration_batch(
            connection,
            "CREATE INDEX IF NOT EXISTS runs_workspace_task_created ON runs(workspace_id, task_id, created_at, id);
             CREATE INDEX IF NOT EXISTS tasks_workspace_status_created ON tasks(workspace_id, status, created_at, id);
             UPDATE schema_meta SET value = '6' WHERE key = 'version';",
        )?;
    }
    if version < 7 {
        migration_transaction(connection, || {
            if !has_column(connection, "messages", "reply_to_id")? {
                connection.execute_batch(
                    "ALTER TABLE messages ADD COLUMN reply_to_id TEXT REFERENCES messages(id) ON DELETE SET NULL;",
                )?;
            }
            connection.execute_batch(
                "CREATE INDEX IF NOT EXISTS messages_reply ON messages(reply_to_id, created_at);
                 CREATE INDEX IF NOT EXISTS messages_workspace_status_created ON messages(workspace_id, status, created_at, id);
                 UPDATE schema_meta SET value = '7' WHERE key = 'version';",
            )
        })?;
    }
    if version < 8 {
        migration_transaction(connection, || {
            connection.execute_batch(
                "CREATE TABLE IF NOT EXISTS plugin_versions (
               id TEXT PRIMARY KEY NOT NULL,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               plugin_id TEXT NOT NULL REFERENCES plugins(id) ON DELETE CASCADE,
               version TEXT NOT NULL,
               manifest_json TEXT NOT NULL,
               created_by TEXT NOT NULL,
               created_at TEXT NOT NULL,
               UNIQUE(workspace_id, plugin_id, version)
             );
             CREATE INDEX IF NOT EXISTS plugin_versions_history ON plugin_versions(workspace_id, plugin_id, created_at, id);",
            )?;
            migrate_legacy_plugin_manifests(connection)?;
            connection.execute_batch("UPDATE schema_meta SET value = '8' WHERE key = 'version';")
        })?;
    }
    if version < 9 {
        migration_transaction(connection, || {
            connection.execute_batch(
                "CREATE TABLE IF NOT EXISTS task_plugin_grants (
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
               plugin_id TEXT NOT NULL REFERENCES plugins(id) ON DELETE CASCADE,
               enabled INTEGER NOT NULL DEFAULT 1,
               capabilities_json TEXT NOT NULL DEFAULT '[]',
               actor_id TEXT NOT NULL,
               created_at TEXT NOT NULL,
               updated_at TEXT NOT NULL,
               PRIMARY KEY(workspace_id, task_id, plugin_id)
             );
             CREATE INDEX IF NOT EXISTS task_plugin_grants_task ON task_plugin_grants(workspace_id, task_id, enabled);
             UPDATE schema_meta SET value = '9' WHERE key = 'version';",
            )
        })?;
    }
    if version < 10 {
        migration_transaction(connection, || {
            connection.execute_batch(
                "CREATE TABLE IF NOT EXISTS budget_authorizations (
               approval_id TEXT PRIMARY KEY NOT NULL REFERENCES approvals(id) ON DELETE CASCADE,
               workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
               task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
               agent_id TEXT NOT NULL,
               metric TEXT NOT NULL,
               consumed_run_id TEXT,
               consumed_at TEXT,
               created_at TEXT NOT NULL
             );
             CREATE INDEX IF NOT EXISTS budget_authorizations_available
               ON budget_authorizations(workspace_id, task_id, agent_id, metric, consumed_at);
             UPDATE schema_meta SET value = '10' WHERE key = 'version';",
            )
        })?;
    }
    if version < 11 {
        migration_transaction(connection, || {
            if !has_column(connection, "messages", "session_thread_id")? {
                connection
                    .execute_batch("ALTER TABLE messages ADD COLUMN session_thread_id TEXT;")?;
            }
            connection.execute_batch(
                "CREATE TABLE IF NOT EXISTS message_mentions (
                   message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                   agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
                   status TEXT NOT NULL DEFAULT 'open',
                   PRIMARY KEY(message_id, agent_id)
                 );
                 CREATE INDEX IF NOT EXISTS message_mentions_agent_status
                   ON message_mentions(agent_id, status, message_id);
                 UPDATE schema_meta SET value = '11' WHERE key = 'version';",
            )
        })?;
    }
    if version < 12 {
        migration_transaction(connection, || {
            connection.execute_batch(
                "CREATE TABLE IF NOT EXISTS agent_templates (
                   id TEXT PRIMARY KEY NOT NULL,
                   workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
                   role TEXT NOT NULL,
                   name TEXT NOT NULL,
                   capability TEXT NOT NULL DEFAULT '',
                   is_builtin INTEGER NOT NULL DEFAULT 0,
                   created_at TEXT NOT NULL,
                   updated_at TEXT NOT NULL
                 );
                 CREATE INDEX IF NOT EXISTS agent_templates_workspace
                   ON agent_templates(workspace_id, is_builtin DESC, role, name);
                 CREATE TABLE IF NOT EXISTS task_agent_profiles (
                   workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
                   task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
                   agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
                   role TEXT NOT NULL,
                   name TEXT NOT NULL,
                   capability TEXT NOT NULL DEFAULT '',
                   template_id TEXT REFERENCES agent_templates(id) ON DELETE SET NULL,
                   updated_at TEXT NOT NULL,
                   PRIMARY KEY(workspace_id, task_id, agent_id)
                 );
                 CREATE INDEX IF NOT EXISTS task_agent_profiles_task
                   ON task_agent_profiles(workspace_id, task_id, agent_id);
                 UPDATE schema_meta SET value = '12' WHERE key = 'version';",
            )
        })?;
    }
    if version < 13 {
        migration_transaction(connection, || {
            if !has_column(connection, "agents", "scope_task_id")? {
                connection.execute_batch(
                    "ALTER TABLE agents ADD COLUMN scope_task_id TEXT
                     REFERENCES tasks(id) ON DELETE CASCADE;",
                )?;
            }
            connection.execute_batch(
                "CREATE INDEX IF NOT EXISTS agents_task_scope
                   ON agents(workspace_id, scope_task_id, status);
                 UPDATE schema_meta SET value = '13' WHERE key = 'version';",
            )
        })?;
    }
    if version < 14 {
        migration_transaction(connection, || {
            if !has_column(connection, "agent_templates", "model")? {
                connection.execute_batch("ALTER TABLE agent_templates ADD COLUMN model TEXT;")?;
            }
            if !has_column(connection, "task_agent_profiles", "model")? {
                connection
                    .execute_batch("ALTER TABLE task_agent_profiles ADD COLUMN model TEXT;")?;
            }
            connection.execute_batch("UPDATE schema_meta SET value = '14' WHERE key = 'version';")
        })?;
    }
    if version > CURRENT_VERSION {
        return Err(rusqlite::Error::InvalidQuery);
    }
    Ok(())
}

fn migrate_legacy_plugin_manifests(connection: &Connection) -> Result<()> {
    let mut statement = connection.prepare(
        "SELECT id, workspace_id, manifest_json, updated_at FROM plugins ORDER BY workspace_id, id",
    )?;
    let plugins = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);

    for (id, workspace_id, manifest_json, updated_at) in plugins {
        let existing: i64 = connection.query_row(
            "SELECT COUNT(*) FROM plugin_versions WHERE workspace_id=?1 AND plugin_id=?2",
            params![workspace_id, id],
            |row| row.get(0),
        )?;
        if existing > 0 {
            continue;
        }
        let mut manifest = serde_json::from_str::<Value>(&manifest_json)
            .unwrap_or_else(|_| json!({"id": id.clone()}));
        if !manifest.is_object() {
            manifest = json!({"id": id.clone(), "legacyManifest": manifest});
        }
        if manifest.get("id").and_then(Value::as_str).is_none() {
            manifest["id"] = json!(id.clone());
        }
        let version = manifest
            .get("version")
            .and_then(Value::as_str)
            .filter(|version| legacy_semver(version))
            .map(ToOwned::to_owned)
            .or_else(|| {
                manifest["version"]
                    .as_u64()
                    .map(|version| format!("{version}.0.0"))
            })
            .unwrap_or_else(|| "0.0.0".into());
        manifest["version"] = json!(version);
        manifest
            .as_object_mut()
            .unwrap()
            .entry("minProtocolVersion")
            .or_insert_with(|| json!(1));
        manifest
            .as_object_mut()
            .unwrap()
            .entry("maxProtocolVersion")
            .or_insert_with(|| json!(1));
        manifest
            .as_object_mut()
            .unwrap()
            .entry("capabilities")
            .or_insert_with(|| json!([]));
        manifest
            .as_object_mut()
            .unwrap()
            .entry("dependencies")
            .or_insert_with(|| json!([]));
        let normalized = manifest.to_string();
        connection.execute(
            "UPDATE plugins SET manifest_json=?1 WHERE id=?2 AND workspace_id=?3",
            params![normalized, id, workspace_id],
        )?;
        connection.execute(
            "INSERT INTO plugin_versions(id, workspace_id, plugin_id, version, manifest_json, created_by, created_at) VALUES(?1,?2,?3,?4,?5,'migration',?6)",
            params![format!("plugin-version-legacy-{id}"), workspace_id, id, version, manifest.to_string(), updated_at],
        )?;
    }
    Ok(())
}

fn legacy_semver(version: &str) -> bool {
    version.split('.').count() == 3
        && version
            .split('.')
            .all(|part| !part.is_empty() && part.parse::<u64>().is_ok())
}

fn migration_batch(connection: &Connection, sql: &str) -> Result<()> {
    migration_transaction(connection, || connection.execute_batch(sql))
}

fn migration_transaction(
    connection: &Connection,
    operation: impl FnOnce() -> Result<()>,
) -> Result<()> {
    connection.execute_batch("BEGIN IMMEDIATE;")?;
    match operation() {
        Ok(()) => match connection.execute_batch("COMMIT;") {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = connection.execute_batch("ROLLBACK;");
                Err(error)
            }
        },
        Err(error) => {
            let _ = connection.execute_batch("ROLLBACK;");
            Err(error)
        }
    }
}

fn has_column(connection: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = statement.query_map([], |row| row.get::<_, String>(1))?;
    for name in names {
        if name? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    #[test]
    fn migration_is_idempotent() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection).unwrap();
        migrate(&connection).unwrap();
        let version: i64 = connection
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM schema_meta WHERE key='version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, CURRENT_VERSION);
    }

    #[test]
    fn task_plugin_scope_migration_upgrades_version_eight() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection).unwrap();
        connection
            .execute_batch(
                "DROP TABLE task_plugin_grants;
                 UPDATE schema_meta SET value='8' WHERE key='version';",
            )
            .unwrap();
        migrate(&connection).unwrap();
        let version: i64 = connection
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM schema_meta WHERE key='version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let table_exists: bool = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='task_plugin_grants')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, CURRENT_VERSION);
        assert!(table_exists);
    }

    #[test]
    fn interrupted_migration_can_be_retried_without_partial_schema() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection).unwrap();
        connection
            .execute_batch(
                "DROP TABLE memory_references;
                 DROP TABLE project_memories;
                 UPDATE schema_meta SET value = '4' WHERE key = 'version';
                 CREATE TRIGGER reject_version_five
                 BEFORE UPDATE ON schema_meta WHEN NEW.value = '5'
                 BEGIN SELECT RAISE(ABORT, 'simulated migration interruption'); END;",
            )
            .unwrap();

        assert!(migrate(&connection).is_err());
        let tables_after_failure: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('project_memories', 'memory_references')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables_after_failure, 0);

        connection
            .execute_batch("DROP TRIGGER reject_version_five;")
            .unwrap();
        migrate(&connection).unwrap();
        let version: i64 = connection
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM schema_meta WHERE key='version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, CURRENT_VERSION);
    }

    #[test]
    fn migration_repairs_columns_from_an_older_partial_upgrade() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection).unwrap();
        connection
            .execute(
                "UPDATE schema_meta SET value = '2' WHERE key = 'version'",
                [],
            )
            .unwrap();

        migrate(&connection).unwrap();
        let version: i64 = connection
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM schema_meta WHERE key='version'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, CURRENT_VERSION);
    }

    #[test]
    fn plugin_version_migration_preserves_legacy_manifests() {
        let connection = Connection::open_in_memory().unwrap();
        migrate(&connection).unwrap();
        connection
            .execute(
                "INSERT INTO workspaces(id, project_path, name, created_at, updated_at) VALUES('workspace-legacy-plugin', '/tmp/legacy-plugin', 'legacy-plugin', '1Z', '1Z')",
                [],
            )
            .unwrap();
        connection
            .execute(
                "INSERT INTO plugins(id, workspace_id, manifest_json, enabled, updated_at) VALUES('internal.legacy', 'workspace-legacy-plugin', '{\"name\":\"Legacy\",\"version\":1}', 1, '2Z')",
                [],
            )
            .unwrap();
        connection
            .execute_batch(
                "DELETE FROM plugin_versions;
                 UPDATE schema_meta SET value='7' WHERE key='version';",
            )
            .unwrap();

        migrate(&connection).unwrap();
        let manifest_json: String = connection
            .query_row(
                "SELECT manifest_json FROM plugins WHERE id='internal.legacy'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&manifest_json).unwrap()["version"],
            "1.0.0"
        );
        let history: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM plugin_versions WHERE plugin_id='internal.legacy' AND version='1.0.0'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(history, 1);
    }
}
