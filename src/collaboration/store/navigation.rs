use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomTaskCursor {
    pub workspace_id: String,
    pub created_at: String,
    pub id: String,
}

#[derive(Clone, Debug)]
pub struct RoomRun {
    pub id: String,
    pub task_id: String,
    pub title: String,
    pub agent_id: String,
    pub name: String,
    pub status: String,
    pub thread: Option<String>,
    pub attempt: i64,
    pub reason: Option<String>,
    pub created_at: String,
}

impl CollaborationStore {
    pub fn room_task_page(
        &self,
        workspace: &str,
        before: Option<&RoomTaskCursor>,
        limit: usize,
    ) -> StoreResult<(Vec<Task>, Option<RoomTaskCursor>)> {
        self.require_workspace(workspace)?;
        if before.is_some_and(|cursor| cursor.workspace_id != workspace) {
            return Err(StoreError::Invalid(
                "task cursor belongs to another project".into(),
            ));
        }
        let limit = limit.clamp(1, 1000);
        let mut stmt=self.connection.prepare("SELECT id,workspace_id,parent_id,title,objective,kind,status,owner_agent_id,success_conditions,required_artifacts,risk_level,auto_complete_allowed,workspace_mode,worktree_enabled,worktree_path,revision,created_at,updated_at FROM tasks WHERE workspace_id=?1 AND (?2 IS NULL OR (created_at,id)<(?2,?3)) ORDER BY created_at DESC,id DESC LIMIT ?4")?;
        let mut tasks = stmt
            .query_map(
                params![
                    workspace,
                    before.map(|c| &c.created_at),
                    before.map(|c| &c.id),
                    (limit + 1) as i64
                ],
                task_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let cursor = if tasks.len() > limit {
            tasks.truncate(limit);
            tasks.last().map(|t| RoomTaskCursor {
                workspace_id: workspace.to_owned(),
                created_at: t.created_at.clone(),
                id: t.id.clone(),
            })
        } else {
            None
        };
        Ok((tasks, cursor))
    }

    /// Resolve legacy object-only events in the same workspace. Only bounded
    /// previews cross the UI boundary, even for very large message bodies.
    pub fn room_events(&self, workspace: &str) -> StoreResult<Vec<Value>> {
        self.require_workspace(workspace)?;
        let mut stmt = self.connection.prepare(
            "WITH recent AS (SELECT id,object_type,object_id,actor_kind,actor_id,event_type,
                    CASE WHEN length(CAST(payload AS BLOB)) <= 65536 AND json_valid(payload)
                         THEN payload ELSE '{}' END AS data,
                    substr(reason,1,512) AS detail,revision,created_at
                FROM events WHERE workspace_id=?1 ORDER BY revision DESC,id DESC LIMIT 200)
             SELECT json_object('id',e.id,'objectType',e.object_type,'objectId',e.object_id,
                'actorKind',e.actor_kind,'actorId',e.actor_id,'eventType',e.event_type,
                'reason',e.detail,'revision',e.revision,'createdAt',e.created_at,
                'taskId',coalesce(CASE WHEN e.object_type IN ('task','plugin_task_grant') THEN e.object_id END,
                    m.task_id,r.task_id,a.task_id,p.task_id,u.task_id,rel.from_task_id,
                    json_extract(data,'$.taskId'),json_extract(data,'$.task.id'),
                    json_extract(data,'$.message.taskId'),json_extract(data,'$.fromTaskId')),
                'toTaskId',coalesce(rel.to_task_id,json_extract(data,'$.toTaskId')),
                'title',substr(coalesce(json_extract(data,'$.title'),json_extract(data,'$.task.title'),
                    json_extract(data,'$.name'),json_extract(data,'$.manifest.name'),
                    json_extract(data,'$.pluginId'),a.title,p.title),1,256),
                'content',substr(coalesce(json_extract(data,'$.message.content'),json_extract(data,'$.comment'),
                    json_extract(data,'$.content'),json_extract(data,'$.path'),
                    json_extract(data,'$.output.error'),json_extract(data,'$.output.text'),m.content),1,512),
                'from',json_extract(data,'$.from'),'status',coalesce(json_extract(data,'$.to'),json_extract(data,'$.result'),json_extract(data,'$.status')),
                'agentId',coalesce(json_extract(data,'$.agentId'),r.agent_id),'metric',json_extract(data,'$.metric'),'amount',json_extract(data,'$.amount'))
             FROM recent e
             LEFT JOIN messages m ON e.object_type='message' AND m.id=e.object_id AND m.workspace_id=?1
             LEFT JOIN runs r ON e.object_type='run' AND r.id=e.object_id AND r.workspace_id=?1
             LEFT JOIN artifacts a ON e.object_type='artifact' AND a.id=e.object_id AND a.workspace_id=?1
             LEFT JOIN approvals p ON e.object_type='approval' AND p.id=e.object_id AND p.workspace_id=?1
             LEFT JOIN usage u ON e.object_type='usage' AND u.id=e.object_id AND u.workspace_id=?1
             LEFT JOIN task_relations rel ON e.object_type='task_relation' AND rel.id=e.object_id AND rel.workspace_id=?1
             ORDER BY e.revision,e.id")?;
        let rows = stmt.query_map([workspace], |r| r.get::<_, String>(0))?;
        rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
    }

    /// Select newest attempts before limiting. Do not decode full transcripts.
    pub fn room_history(&self, workspace: &str, task: Option<&str>) -> StoreResult<Vec<Value>> {
        self.require_workspace(workspace)?;
        let mut stmt=self.connection.prepare(
            "SELECT id,task_id,agent_id,status,attempt,created_at,finished_at,
             CASE WHEN json_valid(input_json) THEN json_extract(input_json,'$.sessionThreadId') END,
             CASE WHEN json_valid(output_json) THEN substr(coalesce(json_extract(output_json,'$.error'),json_extract(output_json,'$.text')),1,512) END
             FROM runs WHERE workspace_id=?1 AND (?2 IS NULL OR task_id=?2) ORDER BY created_at DESC,rowid DESC LIMIT 100")?;
        let rows=stmt.query_map(params![workspace,task], |r| Ok(json!({
            "id":r.get::<_,String>(0)?,"taskId":r.get::<_,String>(1)?,"agentId":r.get::<_,String>(2)?,
            "status":r.get::<_,String>(3)?,"attempt":r.get::<_,i64>(4)?,"createdAt":r.get::<_,String>(5)?,
            "finishedAt":r.get::<_,Option<String>>(6)?,"input":{"sessionThreadId":r.get::<_,Option<String>>(7)?},
            "content":r.get::<_,Option<String>>(8)?
        })))?;
        let mut values = rows.collect::<Result<Vec<_>, _>>()?;
        values.reverse();
        Ok(values)
    }

    pub fn room_pending_artifacts(&self, workspace: &str) -> StoreResult<Vec<Value>> {
        self.require_workspace(workspace)?;
        let mut stmt=self.connection.prepare("SELECT id,task_id,producer_id,artifact_type,title,status,required,latest_version,created_at FROM artifacts WHERE workspace_id=?1 AND status IN ('pending_review','changes_requested','indeterminate') ORDER BY created_at DESC,id DESC LIMIT 1000")?;
        let rows = stmt.query_map([workspace], artifact_value)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Skip finished work before limiting the result. Large tool inputs and
    /// outputs are never deserialized into the navigation model.
    pub fn room_runs(&self, workspace: &str) -> StoreResult<Vec<RoomRun>> {
        self.require_workspace(workspace)?;
        let mut stmt=self.connection.prepare("SELECT r.id,r.task_id,substr(t.title,1,160),r.agent_id,coalesce(a.name,r.agent_id),r.status,
            CASE WHEN json_valid(r.input_json) THEN json_extract(r.input_json,'$.sessionThreadId') END,r.attempt,
            CASE WHEN json_valid(r.output_json) THEN substr(json_extract(r.output_json,'$.error'),1,200) END, r.created_at
            FROM runs r JOIN tasks t ON t.id=r.task_id AND t.workspace_id=r.workspace_id
            LEFT JOIN agents a ON a.id=r.agent_id AND a.workspace_id=r.workspace_id
            WHERE r.workspace_id=?1 AND r.status IN ('queued','running','waiting','blocked','failed','interrupted')
            -- Attention rows must be visible before ordinary activity.  Keep
            -- the tie-breaker stable so a refresh cannot move the focused row
            -- to a different position while the dock is open.
            ORDER BY r.status IN ('failed','interrupted') DESC,
                     r.status IN ('waiting','blocked') DESC,
                     r.created_at DESC,r.id DESC LIMIT 1001")?;
        let rows = stmt.query_map([workspace], |r| {
            Ok(RoomRun {
                id: r.get(0)?,
                task_id: r.get(1)?,
                title: r.get(2)?,
                agent_id: r.get(3)?,
                name: r.get(4)?,
                status: r.get(5)?,
                thread: r.get(6)?,
                attempt: r.get(7)?,
                reason: r.get(8)?,
                created_at: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_is_project_bound_and_handles_ties_and_insertions() -> StoreResult<()> {
        let mut db = CollaborationStore::in_memory()?;
        let w = db.ensure_workspace("/tmp/navigation-a", None)?;
        let other = db.ensure_workspace("/tmp/navigation-b", None)?;
        for i in 0..5 {
            db.create_task(TaskCreateInput {
                workspace_id: w.clone(),
                parent_id: None,
                title: i.to_string(),
                objective: "test".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "read_only".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })?;
        }
        db.connection
            .execute("UPDATE tasks SET created_at='100Z'", [])?;
        let (first, next) = db.room_task_page(&w, None, 2)?;
        let next = next.unwrap();
        assert!(db.room_task_page(&other, Some(&next), 2).is_err());
        db.connection.execute(
            "UPDATE tasks SET created_at='200Z' WHERE id=?1",
            [&first[0].id],
        )?;
        let (rest, end) = db.room_task_page(&w, Some(&next), 3)?;
        assert!(end.is_none());
        assert_eq!(rest.len(), 3);
        assert!(rest.iter().all(|r| first.iter().all(|f| f.id != r.id)));
        let run = db.start_run(&w, &first[0].id, "system", json!({}), "user")?;
        let waiting = db.start_run(&w, &first[0].id, "system", json!({}), "user")?;
        let failed = db.start_run(&w, &first[0].id, "system", json!({}), "user")?;
        db.connection.execute(
            "UPDATE runs SET status='running',created_at='100Z' WHERE id=?1",
            [&run.id],
        )?;
        db.connection.execute(
            "UPDATE runs SET status='waiting',created_at='200Z' WHERE id=?1",
            [&waiting.id],
        )?;
        db.connection.execute(
            "UPDATE runs SET status='failed',created_at='050Z' WHERE id=?1",
            [&failed.id],
        )?;
        let runs = db.room_runs(&w)?;
        assert_eq!(runs[0].id, failed.id);
        assert_eq!(runs[1].id, waiting.id);
        assert_eq!(runs[2].id, run.id);
        assert!(db.room_runs(&other)?.is_empty());
        let events = db.room_events(&w)?;
        assert_eq!(
            events
                .iter()
                .filter(|event| event["eventType"] == "task.created")
                .count(),
            5
        );
        assert!(events.iter().any(|event| {
            event["eventType"] == "task.created"
                && event["taskId"] == first[0].id
                && event["title"] == first[0].title
        }));
        assert!(events.iter().all(|event| event.get("payload").is_none()));
        assert!(db.room_events(&other)?.is_empty());
        let history = db.room_history(&w, None)?;
        assert_eq!(history.len(), 3);
        assert!(history.iter().all(|run| run["taskId"] == first[0].id));
        assert_eq!(db.room_history(&w, Some(&rest[0].id))?.len(), 0);
        Ok(())
    }
}
