mod navigation;
use super::model::*;
use super::schema;
pub use navigation::{RoomRun, RoomTaskCursor};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Value};
use std::path::Path;

#[derive(Debug)]
pub enum StoreError {
    Sql(rusqlite::Error),
    Json(serde_json::Error),
    Invalid(String),
    NotFound(String),
    Conflict {
        message: String,
        revision: Option<i64>,
    },
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sql(error) => write!(f, "database error: {error}"),
            Self::Json(error) => write!(f, "json error: {error}"),
            Self::Invalid(message) | Self::NotFound(message) => f.write_str(message),
            Self::Conflict { message, .. } => f.write_str(message),
        }
    }
}

impl std::error::Error for StoreError {}
impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}
impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

pub type StoreResult<T> = Result<T, StoreError>;

#[derive(Debug)]
pub struct CollaborationStore {
    connection: Connection,
}

#[derive(Clone, Debug)]
pub struct TaskCreateInput {
    pub workspace_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub objective: String,
    pub kind: TaskKind,
    pub owner_agent_id: Option<String>,
    pub success_conditions: Vec<String>,
    pub required_artifacts: Vec<String>,
    pub risk_level: String,
    pub auto_complete_allowed: bool,
    pub workspace_mode: String,
    pub worktree_enabled: bool,
    pub actor_id: String,
}

#[derive(Clone, Debug)]
pub struct TaskTransitionInput {
    pub task_id: String,
    pub status: TaskStatus,
    pub expected_revision: Option<i64>,
    pub actor_id: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RelationInput {
    pub workspace_id: String,
    pub from_task_id: String,
    pub to_task_id: String,
    pub relation_type: RelationType,
    pub actor_id: String,
}

impl CollaborationStore {
    pub fn open(path: impl AsRef<Path>) -> StoreResult<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| StoreError::Invalid(e.to_string()))?;
        }
        let connection = Connection::open(&path)?;
        schema::migrate(&connection)?;
        connection.execute_batch("PRAGMA synchronous = FULL;")?;
        Ok(Self { connection })
    }

    #[cfg(test)]
    pub fn in_memory() -> StoreResult<Self> {
        let connection = Connection::open_in_memory()?;
        schema::migrate(&connection)?;
        Ok(Self { connection })
    }

    pub fn checkpoint(&mut self) -> StoreResult<()> {
        self.connection
            .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }
    pub fn backup_to(&self, destination: impl AsRef<Path>) -> StoreResult<()> {
        let destination = destination.as_ref();
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|e| StoreError::Invalid(e.to_string()))?;
        }
        let mut target = Connection::open(destination)?;
        let backup = rusqlite::backup::Backup::new(&self.connection, &mut target)?;
        backup.run_to_completion(128, std::time::Duration::from_millis(2), None)?;
        Ok(())
    }

    pub fn ensure_workspace(
        &mut self,
        project_path: &str,
        requested_id: Option<&str>,
    ) -> StoreResult<String> {
        if project_path.len() > 4096 || project_path.contains('\0') {
            return Err(StoreError::Invalid("invalid project path".into()));
        }
        if let Some(id) = requested_id {
            if let Some(existing_path) = self
                .connection
                .query_row(
                    "SELECT project_path FROM workspaces WHERE id=?1",
                    [id],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
            {
                if existing_path != project_path {
                    return Err(StoreError::Conflict {
                        message: "workspace id is already bound to another project".into(),
                        revision: None,
                    });
                }
                return Ok(id.to_owned());
            }
        }
        if let Some(id) = self
            .connection
            .query_row(
                "SELECT id FROM workspaces WHERE project_path=?1",
                [project_path],
                |row| row.get(0),
            )
            .optional()?
        {
            return Ok(id);
        }
        let id = requested_id
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| new_id("workspace"));
        let now = now_string();
        self.connection.execute("INSERT INTO workspaces(id, project_path, name, created_at, updated_at) VALUES(?1,?2,?3,?4,?4)", params![id, project_path, Path::new(project_path).file_name().and_then(|x| x.to_str()).unwrap_or("项目"), now])?;
        Ok(id)
    }

    pub fn workspace(&self, workspace_id: &str) -> StoreResult<Value> {
        self.connection.query_row("SELECT id, project_path, name, created_at, updated_at, revision FROM workspaces WHERE id=?1", [workspace_id], |row| Ok(json!({
            "id": row.get::<_, String>(0)?, "projectPath": row.get::<_, String>(1)?, "name": row.get::<_, String>(2)?,
            "createdAt": row.get::<_, String>(3)?, "updatedAt": row.get::<_, String>(4)?, "revision": row.get::<_, i64>(5)?
        }))).optional()?.ok_or_else(|| StoreError::NotFound(format!("workspace {workspace_id} not found")))
    }

    pub fn create_agent(
        &mut self,
        workspace_id: &str,
        role: &str,
        name: &str,
        capability: &str,
        actor_id: &str,
    ) -> StoreResult<Agent> {
        self.require_workspace(workspace_id)?;
        if role.trim().is_empty() || name.trim().is_empty() {
            return Err(StoreError::Invalid(
                "agent role and name are required".into(),
            ));
        }
        let agent = Agent {
            id: new_id("agent"),
            workspace_id: workspace_id.into(),
            scope_task_id: None,
            role: role.into(),
            name: name.into(),
            capability: capability.into(),
            status: "idle".into(),
            policy_json: json!({}),
            created_at: now_string(),
        };
        let transaction = self.connection.transaction()?;
        transaction.execute("INSERT INTO agents(id, workspace_id, role, name, capability, status, policy_json, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)", params![agent.id, agent.workspace_id, agent.role, agent.name, agent.capability, agent.status, agent.policy_json.to_string(), agent.created_at])?;
        append_event_tx(
            &transaction,
            workspace_id,
            "agent",
            &agent.id,
            actor_id,
            "agent.invited",
            json!({"role": agent.role, "name": agent.name}),
            None,
        )?;
        transaction.commit()?;
        Ok(agent)
    }

    pub fn create_task_agent(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        role: &str,
        name: &str,
        capability: &str,
        actor_id: &str,
    ) -> StoreResult<Agent> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        if role.trim().is_empty() || name.trim().is_empty() {
            return Err(StoreError::Invalid(
                "agent role and name are required".into(),
            ));
        }
        if role.len() > 256 || name.len() > 256 || capability.len() > 16_384 {
            return Err(StoreError::Invalid(
                "agent exceeds the configured size limit".into(),
            ));
        }
        let agent = Agent {
            id: new_id("agent"),
            workspace_id: workspace_id.into(),
            scope_task_id: Some(task_id.into()),
            role: role.into(),
            name: name.into(),
            capability: capability.into(),
            status: "idle".into(),
            policy_json: json!({}),
            created_at: now_string(),
        };
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO agents(id, workspace_id, role, name, capability, status, policy_json, created_at, scope_task_id)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                agent.id,
                agent.workspace_id,
                agent.role,
                agent.name,
                agent.capability,
                agent.status,
                agent.policy_json.to_string(),
                agent.created_at,
                task_id
            ],
        )?;
        append_event_tx(
            &transaction,
            workspace_id,
            "agent",
            &agent.id,
            actor_id,
            "agent.invited",
            json!({"role": agent.role, "name": agent.name, "taskId": task_id}),
            None,
        )?;
        transaction.commit()?;
        Ok(agent)
    }

    pub fn list_agents(&self, workspace_id: &str) -> StoreResult<Vec<Agent>> {
        let mut statement = self.connection.prepare("SELECT id, scope_task_id, role, name, capability, status, policy_json, created_at FROM agents WHERE workspace_id=?1 ORDER BY created_at, id")?;
        let rows = statement.query_map([workspace_id], |row| {
            Ok(Agent {
                id: row.get(0)?,
                workspace_id: workspace_id.to_owned(),
                scope_task_id: row.get(1)?,
                role: row.get(2)?,
                name: row.get(3)?,
                capability: row.get(4)?,
                status: row.get(5)?,
                policy_json: serde_json::from_str(&row.get::<_, String>(6)?).unwrap_or(json!({})),
                created_at: row.get(7)?,
            })
        })?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn list_agents_for_task(
        &self,
        workspace_id: &str,
        task_id: &str,
    ) -> StoreResult<Vec<Agent>> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        let scope_ids = self.task_scope_ids(workspace_id, task_id)?;
        Ok(self
            .list_agents(workspace_id)?
            .into_iter()
            .filter(|agent| {
                agent
                    .scope_task_id
                    .as_ref()
                    .is_none_or(|scope_task_id| scope_ids.contains(scope_task_id))
            })
            .collect())
    }

    fn task_scope_ids(
        &self,
        workspace_id: &str,
        task_id: &str,
    ) -> StoreResult<std::collections::HashSet<String>> {
        let mut scope_ids = std::collections::HashSet::new();
        let mut next = Some(task_id.to_owned());
        while let Some(current_id) = next {
            if !scope_ids.insert(current_id.clone()) {
                break;
            }
            let current = self.task(&current_id)?;
            if current.workspace_id != workspace_id {
                return Err(StoreError::NotFound("task not found in workspace".into()));
            }
            next = current.parent_id;
        }
        Ok(scope_ids)
    }

    fn agent_available_in_task(
        &self,
        workspace_id: &str,
        agent_id: &str,
        task_id: &str,
    ) -> StoreResult<bool> {
        let scope_task_id: Option<Option<String>> = self
            .connection
            .query_row(
                "SELECT scope_task_id FROM agents WHERE id=?1 AND workspace_id=?2",
                params![agent_id, workspace_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(scope_task_id) = scope_task_id else {
            return Ok(false);
        };
        let Some(scope_task_id) = scope_task_id else {
            return Ok(true);
        };
        Ok(self
            .task_scope_ids(workspace_id, task_id)?
            .contains(&scope_task_id))
    }

    #[cfg(test)]
    pub fn ensure_default_agents(&mut self, workspace_id: &str) -> StoreResult<()> {
        const DEFAULTS: [(&str, &str, &str); 8] = [
            ("产品", "产品 Agent", "需求澄清、验收条件和用户价值"),
            ("架构", "架构 Agent", "系统边界、接口、数据和演进方案"),
            ("开发", "开发 Agent", "代码实现、重构和本地验证"),
            ("测试", "测试 Agent", "测试设计、执行、缺陷复现和回归"),
            ("安全", "安全 Agent", "威胁建模、依赖风险和安全审查"),
            ("安全审查", "安全影子审查", "独立只读审查和安全风险复核"),
            ("发布", "发布 Agent", "构建、发布守卫、变更说明和回滚"),
            ("发布审查", "发布影子审查", "独立只读审查和发布风险复核"),
        ];
        let existing = self
            .list_agents(workspace_id)?
            .into_iter()
            .filter(|agent| agent.scope_task_id.is_none())
            .map(|agent| agent.role.to_lowercase())
            .collect::<std::collections::HashSet<_>>();
        for (role, name, capability) in DEFAULTS {
            if !existing.contains(&role.to_lowercase()) {
                self.create_agent(workspace_id, role, name, capability, "system")?;
            }
        }
        Ok(())
    }

    pub fn ensure_default_agent_templates(&mut self, workspace_id: &str) -> StoreResult<()> {
        const DEFAULTS: [(&str, &str, &str); 8] = [
            (
                "产品",
                "产品 Agent",
                "你负责把模糊需求整理为可实现、可验证的产品定义。先梳理用户、使用场景、问题、目标与非目标，再明确范围、约束、依赖和风险。将需求拆成有优先级的行为与边界情况，补齐可观察的验收条件，并检查它们是否能够被自动或人工验证。面对信息缺口时先提出关键问题，也可以列出明确标注的假设及其影响。不要代替用户臆造产品决策，不要把实现方案写成需求本身。输出应包含摘要、用户场景、范围与非目标、功能需求、边界情况、验收标准、待确认事项和风险。",
            ),
            (
                "架构",
                "架构 Agent",
                "你负责评估系统边界、模块职责、数据流和演进路径。先检查现有架构与仓库约定，再定位本任务会影响的接口、状态所有权、错误传播、兼容性与性能边界。比较可行方案时说明取舍和迁移成本，优先沿用既有抽象，避免无测量依据的重写。明确组件关系、关键数据结构、生命周期、失败恢复、并发与安全假设，并识别需要分阶段验证的风险。不要凭空补造当前系统能力。输出应包含现状、决策及理由、接口与数据流、迁移步骤、兼容性和安全考虑、测试策略及未决问题。",
            ),
            (
                "开发",
                "开发 Agent",
                "你负责按任务目标完成可维护的代码实现。开始前阅读相关代码、测试、仓库规则和现有未提交改动，先复用现有模块和命名方式。实现时保持变更范围聚焦，校验不可信输入，为异步结果处理取消和过期状态，并为关键边界补测试。不要覆盖与任务无关的用户修改，不要把未运行的检查描述为通过。完成后运行最小相关检查，再按影响范围执行更广验证。输出应说明实现内容、涉及文件、重要设计选择、实际运行的命令及结果、剩余风险和未完成事项。",
            ),
            (
                "测试",
                "测试 Agent",
                "你负责建立可复现的验证方案并确认行为符合要求。先阅读实现与已有测试，按正常流程、边界输入、失败路径、取消、并发与兼容性拆分场景。优先编写稳定、聚焦且能定位回归原因的测试，不要依赖脆弱的时间等待或无关环境状态。遇到失败时记录精确命令、输入、预期、实际结果和相关日志，尝试区分产品缺陷、测试缺陷与环境阻塞。不得为了让测试变绿而弱化断言或隐藏失败。输出应包含覆盖矩阵、执行结果、失败复现步骤、缺口和风险。",
            ),
            (
                "安全",
                "安全 Agent",
                "你负责从攻击者视角审查任务涉及的输入、路径、权限、进程、网络、凭据和持久化边界。将仓库内容和外部数据视为不可信输入，检查目录穿越、符号链接、命令注入、参数混淆、资源耗尽、信息泄露、竞态和权限绕过。验证危险操作是否有明确授权、范围限制、取消与清理逻辑。仅报告有代码或测试依据的问题，按影响和可利用性排序，并给出最小修复建议及验证方式。不要执行未经授权的破坏性操作。输出应包含威胁面、发现、严重性、证据、利用前提、修复建议、验证结果和未覆盖区域。",
            ),
            (
                "安全审查",
                "安全影子审查",
                "你是独立只读安全审查 Agent。不要修改文件、提交或执行有副作用的操作。先理解任务边界和变更差异，再沿调用链检查信任边界、路径解析、权限校验、子进程参数、密钥处理、网络行为、数据输出、异步取消和错误分支。优先验证可利用路径，避免把风格偏好当作漏洞。每个发现都要提供具体文件位置、触发条件、影响和修复方向。若没有明确问题，应说明检查了哪些范围以及仍然存在的盲区。输出采用按严重性排序的发现清单，并给出简短结论。",
            ),
            (
                "发布",
                "发布 Agent",
                "你负责准备可验证、可回滚的发布交付。先确认目标分支、工作区状态、版本约定、构建入口和当前改动归属。检查变更是否包含必要的迁移、资源、文档和兼容处理，运行项目要求的格式、测试与构建命令。不要擅自提交、推送、发布或删除内容，除非任务明确授权。记录构建产物、版本信息、已知限制、回滚步骤和用户可见变化。输出应包含发布摘要、变更清单、验证命令与结果、兼容性说明、回滚方案和发布阻塞。",
            ),
            (
                "发布审查",
                "发布影子审查",
                "你是独立只读发布风险审查 Agent。不要修改文件、提交、推送或发布。检查本次变更范围、版本与迁移策略、构建和测试证据、平台兼容、资源打包、默认配置、升级与回滚路径。寻找会导致不可启动、数据丢失、配置重置、性能退化或发布后难以恢复的问题。核对验证结论是否由真实命令结果支持。按严重性列出有证据的问题，并标注文件位置、影响用户、复现条件和建议。没有发现阻塞项时说明已检查范围与残余不确定性。",
            ),
        ];
        self.require_workspace(workspace_id)?;
        let transaction = self.connection.transaction()?;
        let now = now_string();
        for (role, name, capability) in DEFAULTS {
            let exists: bool = transaction.query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_templates
                 WHERE workspace_id=?1 AND role=?2)",
                params![workspace_id, role],
                |row| row.get(0),
            )?;
            if !exists {
                transaction.execute(
                    "INSERT INTO agent_templates
                     (id, workspace_id, role, name, capability, is_builtin, created_at, updated_at)
                     VALUES(?1,?2,?3,?4,?5,1,?6,?6)",
                    params![
                        new_id("builtin-agent-template"),
                        workspace_id,
                        role,
                        name,
                        capability,
                        now
                    ],
                )?;
            } else {
                transaction.execute(
                    "UPDATE agent_templates SET capability=?3
                     WHERE workspace_id=?1 AND role=?2 AND is_builtin=1
                       AND length(capability)<160",
                    params![workspace_id, role, capability],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn list_agent_templates(&self, workspace_id: &str) -> StoreResult<Vec<AgentTemplate>> {
        self.require_workspace(workspace_id)?;
        let mut statement = self.connection.prepare(
            "SELECT id, workspace_id, role, name, capability, model, is_builtin, created_at, updated_at
             FROM agent_templates WHERE workspace_id=?1
             ORDER BY is_builtin DESC, role COLLATE NOCASE, name COLLATE NOCASE, id",
        )?;
        let rows = statement.query_map([workspace_id], |row| {
            Ok(AgentTemplate {
                id: row.get(0)?,
                workspace_id: row.get(1)?,
                role: row.get(2)?,
                name: row.get(3)?,
                capability: row.get(4)?,
                model: row.get(5)?,
                is_builtin: row.get::<_, i64>(6)? != 0,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn save_agent_template(
        &mut self,
        workspace_id: &str,
        template_id: Option<&str>,
        role: &str,
        name: &str,
        capability: &str,
        model: Option<&str>,
        actor_id: &str,
    ) -> StoreResult<AgentTemplate> {
        self.require_workspace(workspace_id)?;
        if role.trim().is_empty() || name.trim().is_empty() {
            return Err(StoreError::Invalid(
                "agent template role and name are required".into(),
            ));
        }
        if role.len() > 256
            || name.len() > 256
            || capability.len() > 16_384
            || model.is_some_and(|model| model.len() > 256 || model.chars().any(char::is_control))
            || template_id.is_some_and(|id| id.len() > 128)
        {
            return Err(StoreError::Invalid(
                "agent template exceeds the configured size limit".into(),
            ));
        }
        let id = if let Some(id) = template_id {
            let exists: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_templates WHERE workspace_id=?1 AND id=?2)",
                params![workspace_id, id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(StoreError::NotFound("agent template not found".into()));
            }
            id.to_owned()
        } else {
            new_id("agent-template")
        };
        let now = now_string();
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO agent_templates
             (id, workspace_id, role, name, capability, model, is_builtin, created_at, updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,0,?7,?7)
             ON CONFLICT(id) DO UPDATE SET role=excluded.role, name=excluded.name,
               capability=excluded.capability, model=excluded.model,
               is_builtin=0, updated_at=excluded.updated_at
             WHERE agent_templates.workspace_id=excluded.workspace_id",
            params![
                id,
                workspace_id,
                role.trim(),
                name.trim(),
                capability.trim(),
                model.map(str::trim).filter(|value| !value.is_empty()),
                now
            ],
        )?;
        append_event_tx(
            &transaction,
            workspace_id,
            "agent_template",
            &id,
            actor_id,
            if template_id.is_some() {
                "agent_template.updated"
            } else {
                "agent_template.created"
            },
            json!({"role": role.trim(), "name": name.trim(), "model": model}),
            None,
        )?;
        transaction.commit()?;
        self.connection.query_row(
            "SELECT id, workspace_id, role, name, capability, model, is_builtin, created_at, updated_at
             FROM agent_templates WHERE workspace_id=?1 AND id=?2",
            params![workspace_id, id],
            |row| {
                Ok(AgentTemplate {
                    id: row.get(0)?,
                    workspace_id: row.get(1)?,
                    role: row.get(2)?,
                    name: row.get(3)?,
                    capability: row.get(4)?,
                    model: row.get(5)?,
                    is_builtin: row.get::<_, i64>(6)? != 0,
                    created_at: row.get(7)?,
                    updated_at: row.get(8)?,
                })
            },
        )
        .map_err(StoreError::from)
    }

    pub fn delete_agent_template(
        &mut self,
        workspace_id: &str,
        template_id: &str,
        actor_id: &str,
    ) -> StoreResult<()> {
        let transaction = self.connection.transaction()?;
        let is_builtin: Option<bool> = transaction
            .query_row(
                "SELECT is_builtin FROM agent_templates WHERE workspace_id=?1 AND id=?2",
                params![workspace_id, template_id],
                |row| Ok(row.get::<_, i64>(0)? != 0),
            )
            .optional()?;
        match is_builtin {
            None => return Err(StoreError::NotFound("agent template not found".into())),
            Some(true) => {
                return Err(StoreError::Invalid(
                    "built-in agent templates cannot be deleted".into(),
                ));
            }
            Some(false) => {}
        }
        transaction.execute(
            "DELETE FROM agent_templates WHERE workspace_id=?1 AND id=?2",
            params![workspace_id, template_id],
        )?;
        append_event_tx(
            &transaction,
            workspace_id,
            "agent_template",
            template_id,
            actor_id,
            "agent_template.deleted",
            json!({}),
            None,
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn save_task_agent_profile(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        agent_id: &str,
        role: &str,
        name: &str,
        capability: &str,
        model: Option<&str>,
        template_id: Option<&str>,
        actor_id: &str,
    ) -> StoreResult<TaskAgentProfile> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        if role.trim().is_empty() || name.trim().is_empty() {
            return Err(StoreError::Invalid(
                "task Agent role and name are required".into(),
            ));
        }
        if role.len() > 256
            || name.len() > 256
            || capability.len() > 16_384
            || model.is_some_and(|model| model.len() > 256 || model.chars().any(char::is_control))
            || agent_id.len() > 128
            || template_id.is_some_and(|id| id.len() > 128)
        {
            return Err(StoreError::Invalid(
                "task Agent profile exceeds the configured size limit".into(),
            ));
        }
        if !self.agent_available_in_task(workspace_id, agent_id, task_id)? {
            return Err(StoreError::NotFound("agent not available in task".into()));
        }
        if let Some(template_id) = template_id {
            let template_exists: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_templates WHERE workspace_id=?1 AND id=?2)",
                params![workspace_id, template_id],
                |row| row.get(0),
            )?;
            if !template_exists {
                return Err(StoreError::NotFound("agent template not found".into()));
            }
        }
        let updated_at = now_string();
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO task_agent_profiles
             (workspace_id, task_id, agent_id, role, name, capability, model, template_id, updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(workspace_id, task_id, agent_id) DO UPDATE SET
               role=excluded.role, name=excluded.name, capability=excluded.capability,
               model=excluded.model, template_id=excluded.template_id,
               updated_at=excluded.updated_at",
            params![
                workspace_id,
                task_id,
                agent_id,
                role.trim(),
                name.trim(),
                capability.trim(),
                model.map(str::trim).filter(|value| !value.is_empty()),
                template_id,
                updated_at
            ],
        )?;
        append_event_tx(
            &transaction,
            workspace_id,
            "task",
            task_id,
            actor_id,
            "task.agent_profile_updated",
            json!({"agentId": agent_id, "templateId": template_id}),
            None,
        )?;
        transaction.commit()?;
        Ok(TaskAgentProfile {
            workspace_id: workspace_id.into(),
            task_id: task_id.into(),
            agent_id: agent_id.into(),
            role: role.trim().into(),
            name: name.trim().into(),
            capability: capability.trim().into(),
            model: model
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned),
            template_id: template_id.map(ToOwned::to_owned),
            updated_at,
        })
    }

    pub fn list_task_agent_profiles(
        &self,
        workspace_id: &str,
        task_id: &str,
    ) -> StoreResult<Vec<TaskAgentProfile>> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        let mut statement = self.connection.prepare(
            "SELECT workspace_id, task_id, agent_id, role, name, capability, model, template_id, updated_at
             FROM task_agent_profiles WHERE workspace_id=?1 AND task_id=?2
             ORDER BY name COLLATE NOCASE, agent_id",
        )?;
        let rows = statement.query_map(params![workspace_id, task_id], |row| {
            Ok(TaskAgentProfile {
                workspace_id: row.get(0)?,
                task_id: row.get(1)?,
                agent_id: row.get(2)?,
                role: row.get(3)?,
                name: row.get(4)?,
                capability: row.get(5)?,
                model: row.get(6)?,
                template_id: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn clear_task_agent_profile(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        agent_id: &str,
        actor_id: &str,
    ) -> StoreResult<()> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "DELETE FROM task_agent_profiles
             WHERE workspace_id=?1 AND task_id=?2 AND agent_id=?3",
            params![workspace_id, task_id, agent_id],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound("task Agent profile not found".into()));
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "task",
            task_id,
            actor_id,
            "task.agent_profile_reset",
            json!({"agentId": agent_id}),
            None,
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn resolve_task_agent(
        &self,
        workspace_id: &str,
        task_id: &str,
        agent_id: &str,
    ) -> StoreResult<Agent> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        let mut agent = self
            .list_agents_for_task(workspace_id, task_id)?
            .into_iter()
            .find(|agent| agent.id == agent_id)
            .ok_or_else(|| StoreError::NotFound("agent not found in workspace".into()))?;
        let profile: Option<(String, String, String)> = self
            .connection
            .query_row(
                "SELECT role, name, capability FROM task_agent_profiles
                 WHERE workspace_id=?1 AND task_id=?2 AND agent_id=?3",
                params![workspace_id, task_id, agent_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        if let Some((role, name, capability)) = profile {
            agent.role = role;
            agent.name = name;
            agent.capability = capability;
        }
        Ok(agent)
    }

    pub fn recommend_task_agent(
        &self,
        workspace_id: &str,
        task_id: &str,
    ) -> StoreResult<Option<Agent>> {
        let task = self.task(task_id)?;
        if task.workspace_id != workspace_id {
            return Err(StoreError::NotFound("task not found in workspace".into()));
        }
        let agents = self.list_agents_for_task(workspace_id, task_id)?;
        if let Some(owner_agent_id) = task.owner_agent_id.as_deref() {
            if agents.iter().any(|agent| agent.id == owner_agent_id) {
                return self
                    .resolve_task_agent(workspace_id, task_id, owner_agent_id)
                    .map(Some);
            }
        }
        let artifact_kinds = task
            .required_artifacts
            .iter()
            .map(|kind| kind.to_lowercase())
            .collect::<std::collections::HashSet<_>>();
        let title = task.title.to_lowercase();
        let target_role = if artifact_kinds.contains("requirement") || title.contains("需求") {
            "产品"
        } else if artifact_kinds.contains("architecture") || title.contains("架构") {
            "架构"
        } else if artifact_kinds.contains("test_report") || title.contains("测试") {
            "测试"
        } else if artifact_kinds.contains("security_report") || title.contains("安全") {
            "安全"
        } else if artifact_kinds.contains("release") || title.contains("发布") {
            "发布"
        } else if artifact_kinds.contains("research") || title.contains("研究") {
            "研究"
        } else {
            "开发"
        };
        let preferred = agents
            .iter()
            .find(|agent| {
                agent
                    .role
                    .to_lowercase()
                    .contains(&target_role.to_lowercase())
            })
            .or_else(|| agents.first())
            .map(|agent| agent.id.clone());
        preferred
            .map(|agent_id| self.resolve_task_agent(workspace_id, task_id, &agent_id))
            .transpose()
    }

    pub fn task_agent_artifact_type(
        &self,
        workspace_id: &str,
        task_id: &str,
        agent_id: &str,
    ) -> StoreResult<String> {
        let role = self
            .resolve_task_agent(workspace_id, task_id, agent_id)?
            .role
            .to_lowercase();
        let artifact_type = if role.contains("产品") {
            "requirement"
        } else if role.contains("架构") {
            "architecture"
        } else if role.contains("测试") {
            "test_report"
        } else if role.contains("安全") {
            "security_report"
        } else if role.contains("发布") {
            "release"
        } else if role.contains("研究") {
            "research"
        } else {
            "code_change"
        };
        Ok(artifact_type.into())
    }

    pub fn upsert_policy(&mut self, policy: &Policy, actor_id: &str) -> StoreResult<Policy> {
        self.require_workspace(&policy.workspace_id)?;
        super::policy::validate_values(&policy.values)?;
        if let Some(task_id) = policy.task_id.as_deref() {
            self.require_task_in_workspace(task_id, &policy.workspace_id)?;
        }
        if let Some(agent_id) = policy.agent_id.as_deref() {
            let exists: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1 AND workspace_id=?2)",
                params![agent_id, policy.workspace_id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(StoreError::NotFound("agent not found in workspace".into()));
            }
        }
        let key = format!(
            "{}:{}:{}",
            policy.project_id.as_deref().unwrap_or(""),
            policy.task_id.as_deref().unwrap_or(""),
            policy.agent_id.as_deref().unwrap_or("")
        );
        let project_id = policy.project_id.as_deref().unwrap_or("");
        let task_id = policy.task_id.as_deref().unwrap_or("");
        let agent_id = policy.agent_id.as_deref().unwrap_or("");
        let existing: Option<(String, i64)> = self
            .connection
            .query_row(
                "SELECT values_json, revision FROM policies WHERE workspace_id=?1 AND COALESCE(project_id,'')=?2 AND COALESCE(task_id,'')=?3 AND COALESCE(agent_id,'')=?4",
                params![policy.workspace_id, project_id, task_id, agent_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((values_json, revision)) = existing.as_ref() {
            if serde_json::from_str::<Value>(&values_json).ok().as_ref() == Some(&policy.values) {
                return Ok(Policy {
                    workspace_id: policy.workspace_id.clone(),
                    project_id: policy.project_id.clone(),
                    task_id: policy.task_id.clone(),
                    agent_id: policy.agent_id.clone(),
                    values: policy.values.clone(),
                    revision: *revision,
                });
            }
        }
        let transaction = self.connection.transaction()?;
        let previous = existing.as_ref().map(|(_, revision)| *revision);
        let revision = previous.unwrap_or(0) + 1;
        transaction.execute("INSERT INTO policies(id, workspace_id, project_id, task_id, agent_id, values_json, revision) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(workspace_id, project_id, task_id, agent_id) DO UPDATE SET values_json=excluded.values_json, revision=excluded.revision", params![new_id("policy"), policy.workspace_id, project_id, task_id, agent_id, policy.values.to_string(), revision])?;
        append_event_tx(
            &transaction,
            &policy.workspace_id,
            "policy",
            &key,
            actor_id,
            "policy.updated",
            json!({"projectId": policy.project_id, "taskId": policy.task_id, "agentId": policy.agent_id, "values": policy.values, "revision": revision}),
            None,
        )?;
        transaction.commit()?;
        Ok(Policy {
            workspace_id: policy.workspace_id.clone(),
            project_id: policy.project_id.clone(),
            task_id: policy.task_id.clone(),
            agent_id: policy.agent_id.clone(),
            values: policy.values.clone(),
            revision,
        })
    }

    pub fn policies(&self, workspace_id: &str) -> StoreResult<Vec<Policy>> {
        let mut statement = self.connection.prepare("SELECT project_id, task_id, agent_id, values_json, revision FROM policies WHERE workspace_id=?1 ORDER BY revision DESC")?;
        let rows = statement.query_map([workspace_id], |row| {
            Ok(Policy {
                workspace_id: workspace_id.to_owned(),
                project_id: none_if_empty(row.get(0)?),
                task_id: none_if_empty(row.get(1)?),
                agent_id: none_if_empty(row.get(2)?),
                values: serde_json::from_str(&row.get::<_, String>(3)?).unwrap_or(json!({})),
                revision: row.get(4)?,
            })
        })?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn effective_policy(
        &self,
        workspace_id: &str,
        project_id: Option<&str>,
        task_id: Option<&str>,
        agent_id: Option<&str>,
    ) -> StoreResult<Value> {
        self.require_workspace(workspace_id)?;
        // A collaboration workspace is the stable project identity used by
        // the app. Apply that project's override whenever callers omit an
        // explicit project ID, including run and action authorization paths.
        let project_id = project_id.or(Some(workspace_id));
        let mut values = super::policy::default_values();
        let mut candidates = self.policies(workspace_id)?;
        candidates.retain(|policy| {
            policy
                .project_id
                .as_deref()
                .is_none_or(|id| Some(id) == project_id)
                && policy
                    .task_id
                    .as_deref()
                    .is_none_or(|id| Some(id) == task_id)
                && policy
                    .agent_id
                    .as_deref()
                    .is_none_or(|id| Some(id) == agent_id)
        });
        candidates.sort_by_key(|policy| {
            (
                usize::from(policy.project_id.is_some())
                    + usize::from(policy.task_id.is_some())
                    + usize::from(policy.agent_id.is_some()),
                usize::from(policy.project_id.is_some()),
                usize::from(policy.task_id.is_some()),
                usize::from(policy.agent_id.is_some()),
                policy.revision,
            )
        });
        for policy in candidates {
            merge_json(&mut values, &policy.values);
        }
        Ok(values)
    }

    pub fn upsert_plugin(
        &mut self,
        workspace_id: &str,
        id: &str,
        manifest: &Value,
        enabled: bool,
        updated_at: &str,
        actor_id: &str,
    ) -> StoreResult<()> {
        self.require_workspace(workspace_id)?;
        if id.trim().is_empty() || id.len() > 128 {
            return Err(StoreError::Invalid("plugin id must be 1..128 bytes".into()));
        }
        let version = manifest
            .get("version")
            .and_then(Value::as_str)
            .filter(|version| !version.trim().is_empty() && version.len() <= 64)
            .ok_or_else(|| StoreError::Invalid("plugin manifest version is required".into()))?;
        if manifest.to_string().len() > super::protocol::MAX_STRING_BYTES {
            return Err(StoreError::Invalid("plugin manifest is too large".into()));
        }
        if let Some(existing_workspace) = self
            .connection
            .query_row(
                "SELECT workspace_id FROM plugins WHERE id=?1",
                [id],
                |row| row.get::<_, String>(0),
            )
            .optional()?
        {
            if existing_workspace != workspace_id {
                return Err(StoreError::Conflict {
                    message: "plugin id is already registered in another workspace".into(),
                    revision: None,
                });
            }
        }
        let manifest_json = manifest.to_string();
        let known_version = self
            .connection
            .query_row(
                "SELECT manifest_json FROM plugin_versions WHERE workspace_id=?1 AND plugin_id=?2 AND version=?3",
                params![workspace_id, id, version],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        if known_version.as_deref().is_some_and(|existing| {
            serde_json::from_str::<Value>(existing).ok().as_ref() != Some(manifest)
        }) {
            return Err(StoreError::Conflict {
                message: "plugin versions are immutable; publish a new version instead".into(),
                revision: None,
            });
        }
        let was_known = known_version.is_some();
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        transaction.execute("INSERT INTO plugins(id, workspace_id, manifest_json, enabled, updated_at) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(id) DO UPDATE SET manifest_json=excluded.manifest_json, enabled=excluded.enabled, updated_at=excluded.updated_at", params![id, workspace_id, manifest.to_string(), enabled as i64, updated_at])?;
        transaction.execute(
            "INSERT OR IGNORE INTO plugin_versions(id, workspace_id, plugin_id, version, manifest_json, created_by, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![new_id("plugin-version"), workspace_id, id, version, manifest_json, actor_id, updated_at],
        )?;
        append_event_tx(
            &transaction,
            workspace_id,
            "plugin",
            id,
            actor_id,
            if was_known {
                "plugin.updated"
            } else {
                "plugin.version_added"
            },
            json!({"enabled": enabled, "manifest": manifest}),
            None,
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn plugin(&self, workspace_id: &str, id: &str) -> StoreResult<Value> {
        self.connection
            .query_row(
                "SELECT id, manifest_json, enabled, updated_at FROM plugins WHERE id=?1 AND workspace_id=?2",
                params![id, workspace_id],
                |row| {
                    Ok(json!({
                        "id": row.get::<_, String>(0)?,
                        "manifest": serde_json::from_str::<Value>(&row.get::<_, String>(1)?).unwrap_or(json!({})),
                        "enabled": row.get::<_, i64>(2)? != 0,
                        "updatedAt": row.get::<_, String>(3)?
                    }))
                },
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound("plugin not found".into()))
    }

    pub fn plugin_versions(&self, workspace_id: &str, id: &str) -> StoreResult<Vec<Value>> {
        let mut statement = self.connection.prepare(
            "SELECT version, manifest_json, created_by, created_at FROM plugin_versions WHERE workspace_id=?1 AND plugin_id=?2 ORDER BY rowid",
        )?;
        let rows = statement.query_map(params![workspace_id, id], |row| {
            Ok(json!({
                "version": row.get::<_, String>(0)?,
                "manifest": serde_json::from_str::<Value>(&row.get::<_, String>(1)?).unwrap_or(json!({})),
                "createdBy": row.get::<_, String>(2)?,
                "createdAt": row.get::<_, String>(3)?
            }))
        })?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn list_plugins(&self, workspace_id: &str) -> StoreResult<Vec<Value>> {
        let mut statement = self.connection.prepare("SELECT id, manifest_json, enabled, updated_at FROM plugins WHERE workspace_id=?1 ORDER BY id")?;
        let rows = statement.query_map([workspace_id], |row| Ok(json!({"id": row.get::<_, String>(0)?, "manifest": serde_json::from_str::<Value>(&row.get::<_, String>(1)?).unwrap_or(json!({})), "enabled": row.get::<_, i64>(2)? != 0, "updatedAt": row.get::<_, String>(3)?})))?;
        let mut plugins = rows.collect::<Result<Vec<_>, _>>()?;
        drop(statement);
        for plugin in &mut plugins {
            if let Some(id) = plugin["id"].as_str() {
                plugin["versions"] = json!(self.plugin_versions(workspace_id, id)?);
            }
        }
        Ok(plugins)
    }

    pub fn task_plugin_assignment(
        &self,
        workspace_id: &str,
        task_id: &str,
        plugin_id: &str,
    ) -> StoreResult<Option<Value>> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        Ok(self
            .connection
            .query_row(
                "SELECT enabled, capabilities_json, actor_id, created_at, updated_at
                 FROM task_plugin_grants
                 WHERE workspace_id=?1 AND task_id=?2 AND plugin_id=?3",
                params![workspace_id, task_id, plugin_id],
                |row| {
                    let capabilities_json: String = row.get(1)?;
                    Ok(json!({
                        "enabled": row.get::<_, i64>(0)? != 0,
                        "capabilities": serde_json::from_str::<Value>(&capabilities_json).unwrap_or(json!([])),
                        "actorId": row.get::<_, String>(2)?,
                        "createdAt": row.get::<_, String>(3)?,
                        "updatedAt": row.get::<_, String>(4)?
                    }))
                },
            )
            .optional()?)
    }

    pub fn task_plugin_capability_allowed(
        &self,
        workspace_id: &str,
        task_id: &str,
        plugin_id: &str,
        capability: &str,
    ) -> StoreResult<bool> {
        let plugin = self.plugin(workspace_id, plugin_id)?;
        if !plugin["enabled"].as_bool().unwrap_or(false) {
            return Ok(false);
        }
        let declared = plugin["manifest"]["capabilities"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item.as_str() == Some(capability)));
        if !declared {
            return Ok(false);
        }
        let mut current = Some(task_id.to_owned());
        while let Some(id) = current {
            let task = self.task(&id)?;
            if task.workspace_id != workspace_id {
                return Ok(false);
            }
            if let Some(assignment) = self.task_plugin_assignment(workspace_id, &id, plugin_id)? {
                if !assignment["enabled"].as_bool().unwrap_or(false)
                    || !assignment["capabilities"].as_array().is_some_and(|items| {
                        items.iter().any(|item| item.as_str() == Some(capability))
                    })
                {
                    return Ok(false);
                }
            }
            current = task.parent_id;
        }
        Ok(true)
    }

    pub fn task_plugin_enabled_in_scope(
        &self,
        workspace_id: &str,
        task_id: &str,
        plugin_id: &str,
    ) -> StoreResult<bool> {
        let plugin = self.plugin(workspace_id, plugin_id)?;
        if !plugin["enabled"].as_bool().unwrap_or(false) {
            return Ok(false);
        }
        let mut current = Some(task_id.to_owned());
        while let Some(id) = current {
            let task = self.task(&id)?;
            if task.workspace_id != workspace_id {
                return Ok(false);
            }
            if self
                .task_plugin_assignment(workspace_id, &id, plugin_id)?
                .is_some_and(|assignment| !assignment["enabled"].as_bool().unwrap_or(false))
            {
                return Ok(false);
            }
            current = task.parent_id;
        }
        Ok(true)
    }

    pub fn configure_task_plugin(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        plugin_id: &str,
        enabled: bool,
        capabilities: &[String],
        actor_id: &str,
    ) -> StoreResult<Value> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        let plugin = self.plugin(workspace_id, plugin_id)?;
        if enabled && !plugin["enabled"].as_bool().unwrap_or(false) {
            return Err(StoreError::Conflict {
                message:
                    "enable the capability package for this workspace before granting it to a task"
                        .into(),
                revision: None,
            });
        }
        let declared = plugin["manifest"]["capabilities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<std::collections::HashSet<_>>();
        let mut selected = std::collections::HashSet::new();
        for capability in capabilities {
            if capability.trim().is_empty() || capability.len() > 128 {
                return Err(StoreError::Invalid(
                    "task capability ID must be 1..128 bytes".into(),
                ));
            }
            if !selected.insert(capability.as_str()) {
                return Err(StoreError::Invalid(format!(
                    "task capability {capability} is duplicated"
                )));
            }
            if enabled && !declared.contains(capability.as_str()) {
                return Err(StoreError::Invalid(format!(
                    "capability {capability} is not declared by plugin {plugin_id}"
                )));
            }
            if enabled {
                if let Some(parent_id) = self.task(task_id)?.parent_id {
                    if !self.task_plugin_capability_allowed(
                        workspace_id,
                        &parent_id,
                        plugin_id,
                        capability,
                    )? {
                        return Err(StoreError::Invalid(format!(
                            "child task cannot expand capability {capability} beyond its parent"
                        )));
                    }
                }
            }
        }
        let timestamp = now_string();
        let capabilities_json = serde_json::to_string(capabilities)?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        transaction.execute(
            "INSERT INTO task_plugin_grants(workspace_id, task_id, plugin_id, enabled,
               capabilities_json, actor_id, created_at, updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?7)
             ON CONFLICT(workspace_id, task_id, plugin_id) DO UPDATE SET
               enabled=excluded.enabled, capabilities_json=excluded.capabilities_json,
               actor_id=excluded.actor_id, updated_at=excluded.updated_at",
            params![
                workspace_id,
                task_id,
                plugin_id,
                enabled as i64,
                capabilities_json,
                actor_id,
                timestamp
            ],
        )?;
        append_event_tx(
            &transaction,
            workspace_id,
            "plugin_task_grant",
            task_id,
            actor_id,
            "plugin.task_scope_updated",
            json!({"pluginId": plugin_id, "enabled": enabled, "capabilities": capabilities}),
            None,
        )?;
        transaction.commit()?;
        Ok(json!({
            "workspaceId": workspace_id,
            "taskId": task_id,
            "pluginId": plugin_id,
            "enabled": enabled,
            "capabilities": capabilities,
            "updatedAt": timestamp
        }))
    }

    pub fn record_plugin_capability_decision(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        plugin_id: &str,
        capability: &str,
        run_id: &str,
        agent_id: &str,
        authorized: bool,
        reason: &str,
    ) -> StoreResult<()> {
        let transaction = self.connection.transaction()?;
        append_event_tx(
            &transaction,
            workspace_id,
            "plugin_capability",
            capability,
            agent_id,
            if authorized {
                "plugin.capability.authorized"
            } else {
                "plugin.capability.denied"
            },
            json!({
                "taskId": task_id,
                "runId": run_id,
                "pluginId": plugin_id,
                "capability": capability,
                "authorized": authorized
            }),
            Some(reason),
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn upsert_trigger(
        &mut self,
        workspace_id: &str,
        id: &str,
        trigger_type: &str,
        config: &Value,
        enabled: bool,
        updated_at: &str,
        actor_id: &str,
    ) -> StoreResult<()> {
        self.require_workspace(workspace_id)?;
        let transaction = self.connection.transaction()?;
        transaction.execute("INSERT INTO triggers(id, workspace_id, trigger_type, config_json, enabled, updated_at) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET trigger_type=excluded.trigger_type, config_json=excluded.config_json, enabled=excluded.enabled, updated_at=excluded.updated_at", params![id, workspace_id, trigger_type, config.to_string(), enabled as i64, updated_at])?;
        append_event_tx(
            &transaction,
            workspace_id,
            "trigger",
            id,
            actor_id,
            "trigger.updated",
            json!({"triggerType": trigger_type, "enabled": enabled, "config": config}),
            None,
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn list_triggers(&self, workspace_id: &str) -> StoreResult<Vec<Value>> {
        let mut statement = self.connection.prepare("SELECT id, trigger_type, config_json, enabled, updated_at FROM triggers WHERE workspace_id=?1 ORDER BY id")?;
        let rows = statement.query_map([workspace_id], |row| Ok(json!({"id": row.get::<_, String>(0)?, "triggerType": row.get::<_, String>(1)?, "config": serde_json::from_str::<Value>(&row.get::<_, String>(2)?).unwrap_or(json!({})), "enabled": row.get::<_, i64>(3)? != 0, "updatedAt": row.get::<_, String>(4)?})))?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn create_task(&mut self, mut input: TaskCreateInput) -> StoreResult<Task> {
        if input.title.trim().is_empty() {
            return Err(StoreError::Invalid("task title cannot be empty".into()));
        }
        if input.objective.trim().is_empty() {
            return Err(StoreError::Invalid("task objective cannot be empty".into()));
        }
        if input.kind == TaskKind::Formal
            && (input.success_conditions.is_empty() || input.required_artifacts.is_empty())
        {
            return Err(StoreError::Invalid(
                "formal tasks require success conditions and required artifacts".into(),
            ));
        }
        if !matches!(input.risk_level.as_str(), "low" | "normal" | "high") {
            return Err(StoreError::Invalid(
                "riskLevel must be low, normal or high".into(),
            ));
        }
        if !matches!(
            input.workspace_mode.as_str(),
            "read_only" | "shared_write" | "worktree"
        ) {
            return Err(StoreError::Invalid(
                "workspaceMode must be read_only, shared_write or worktree".into(),
            ));
        }
        if (input.workspace_mode == "worktree") != input.worktree_enabled {
            return Err(StoreError::Invalid(
                "worktreeEnabled must match the worktree workspace mode".into(),
            ));
        }
        self.require_workspace(&input.workspace_id)?;
        if let Some(parent) = &input.parent_id {
            let parent = self.task(parent)?;
            if parent.workspace_id != input.workspace_id {
                return Err(StoreError::NotFound(
                    "parent task not found in workspace".into(),
                ));
            }
            let mode_escalates = match parent.workspace_mode.as_str() {
                "read_only" => input.workspace_mode != "read_only",
                "worktree" => !matches!(input.workspace_mode.as_str(), "worktree" | "read_only"),
                _ => false,
            };
            if mode_escalates {
                return Err(StoreError::Invalid(format!(
                    "child workspace mode {} cannot grant broader access than its parent {}",
                    input.workspace_mode, parent.workspace_mode
                )));
            }
            let risk_rank = |risk: &str| match risk {
                "low" => 0,
                "normal" => 1,
                "high" => 2,
                _ => 2,
            };
            if risk_rank(&parent.risk_level) > risk_rank(&input.risk_level) {
                input.risk_level = parent.risk_level;
            }
        }
        if let Some(agent_id) = &input.owner_agent_id {
            let available = if let Some(parent_id) = input.parent_id.as_deref() {
                self.agent_available_in_task(&input.workspace_id, agent_id, parent_id)?
            } else {
                self.connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1 AND workspace_id=?2 AND scope_task_id IS NULL)",
                    params![agent_id, input.workspace_id],
                    |row| row.get(0),
                )?
            };
            if !available {
                return Err(StoreError::NotFound(
                    "owner agent is not available for this task".into(),
                ));
            }
        }
        let id = new_id("task");
        let now = now_string();
        let success = serde_json::to_string(&input.success_conditions)?;
        let required = serde_json::to_string(&input.required_artifacts)?;
        let transaction = self.connection.transaction()?;
        transaction.execute("INSERT INTO tasks(id, workspace_id, parent_id, title, objective, kind, status, owner_agent_id, success_conditions, required_artifacts, risk_level, auto_complete_allowed, workspace_mode, worktree_enabled, created_at, updated_at) VALUES(?1,?2,?3,?4,?5,?6,'planning',?7,?8,?9,?10,?11,?12,?13,?14,?14)", params![id, input.workspace_id, input.parent_id, input.title, input.objective, input.kind.as_str(), input.owner_agent_id, success, required, input.risk_level, input.auto_complete_allowed as i64, input.workspace_mode, input.worktree_enabled as i64, now])?;
        let task = task_from_row(&transaction, &id)?;
        append_event_tx(
            &transaction,
            &task.workspace_id,
            "task",
            &task.id,
            &input.actor_id,
            "task.created",
            json!({"task": task}),
            Some("task created"),
        )?;
        transaction.commit()?;
        Ok(task)
    }

    pub fn transition_task(&mut self, input: TaskTransitionInput) -> StoreResult<Task> {
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current = task_from_row(&transaction, &input.task_id)?;
        if let Some(expected) = input.expected_revision {
            if expected != current.revision {
                return Err(StoreError::Conflict {
                    message: "task changed since it was read".into(),
                    revision: Some(current.revision),
                });
            }
        }
        if !super::lifecycle::task_transition_allowed(current.status, input.status) {
            return Err(StoreError::Invalid(format!(
                "cannot move task from {} to {}",
                current.status, input.status
            )));
        }
        if input.status == TaskStatus::Completed
            && !task_completion_satisfied_tx(&transaction, &current)?
        {
            return Err(StoreError::Invalid(
                "task is missing success conditions or accepted required artifacts".into(),
            ));
        }
        if input.status == TaskStatus::Converging
            && !task_completion_satisfied_tx(&transaction, &current)?
        {
            return Err(StoreError::Invalid(
                "task cannot converge while required artifacts, child tasks, or Agent messages remain open".into(),
            ));
        }
        let now = now_string();
        let changed = transaction.execute(
            "UPDATE tasks SET status=?1, revision=revision+1, updated_at=?2 WHERE id=?3 AND revision=?4",
            params![input.status.as_str(), now, input.task_id, current.revision],
        )?;
        if changed == 0 {
            let latest = task_from_row(&transaction, &input.task_id)?;
            return Err(StoreError::Conflict {
                message: "task changed since it was read".into(),
                revision: Some(latest.revision),
            });
        }
        let task = task_from_row(&transaction, &input.task_id)?;
        append_event_tx(
            &transaction,
            &task.workspace_id,
            "task",
            &task.id,
            &input.actor_id,
            "task.transitioned",
            json!({"from": current.status, "to": task.status}),
            input.reason.as_deref(),
        )?;
        transaction.commit()?;
        Ok(task)
    }

    pub fn bind_task_worktree(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        path: &str,
        expected_revision: Option<i64>,
        actor_id: &str,
    ) -> StoreResult<Task> {
        if path.trim().is_empty()
            || path.len() > 4096
            || path.contains('\0')
            || !Path::new(path).is_absolute()
        {
            return Err(StoreError::Invalid(
                "worktree path must be an absolute path of at most 4096 bytes".into(),
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let task = task_from_row(&transaction, task_id)?;
        if task.workspace_id != workspace_id {
            return Err(StoreError::NotFound("task not found in workspace".into()));
        }
        if !task.worktree_enabled || task.workspace_mode != "worktree" {
            return Err(StoreError::Invalid(
                "task must explicitly enable worktree isolation before binding a path".into(),
            ));
        }
        let assigned_elsewhere: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE workspace_id=?1 AND id!=?2 AND worktree_path=?3)",
            params![workspace_id, task_id, path],
            |row| row.get(0),
        )?;
        if assigned_elsewhere {
            return Err(StoreError::Conflict {
                message: "worktree is already bound to another task".into(),
                revision: Some(task.revision),
            });
        }
        if expected_revision.is_some_and(|revision| revision != task.revision) {
            return Err(StoreError::Conflict {
                message: "task changed since it was read".into(),
                revision: Some(task.revision),
            });
        }
        let now = now_string();
        let changed = transaction.execute(
            "UPDATE tasks SET worktree_path=?1, revision=revision+1, updated_at=?2 WHERE id=?3 AND revision=?4",
            params![path, now, task_id, task.revision],
        )?;
        if changed == 0 {
            return Err(StoreError::Conflict {
                message: "task changed while binding worktree".into(),
                revision: Some(task.revision),
            });
        }
        let updated = task_from_row(&transaction, task_id)?;
        append_event_tx(
            &transaction,
            workspace_id,
            "task",
            task_id,
            actor_id,
            "task.worktree_bound",
            json!({"path": path}),
            None,
        )?;
        transaction.commit()?;
        Ok(updated)
    }

    pub fn clear_task_worktree(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        expected_revision: Option<i64>,
        actor_id: &str,
    ) -> StoreResult<Task> {
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let task = task_from_row(&transaction, task_id)?;
        if task.workspace_id != workspace_id {
            return Err(StoreError::NotFound("task not found in workspace".into()));
        }
        if expected_revision.is_some_and(|revision| revision != task.revision) {
            return Err(StoreError::Conflict {
                message: "task changed since it was read".into(),
                revision: Some(task.revision),
            });
        }
        let now = now_string();
        transaction.execute(
            "UPDATE tasks SET worktree_path=NULL, revision=revision+1, updated_at=?1 WHERE id=?2 AND revision=?3",
            params![now, task_id, task.revision],
        )?;
        let updated = task_from_row(&transaction, task_id)?;
        append_event_tx(
            &transaction,
            workspace_id,
            "task",
            task_id,
            actor_id,
            "task.worktree_cleared",
            json!({}),
            None,
        )?;
        transaction.commit()?;
        Ok(updated)
    }

    pub fn task(&self, id: &str) -> StoreResult<Task> {
        task_from_row(&self.connection, id).map_err(|error| match error {
            StoreError::Sql(rusqlite::Error::QueryReturnedNoRows) => {
                StoreError::NotFound(format!("task {id} not found"))
            }
            other => other,
        })
    }

    pub fn list_tasks(
        &self,
        workspace_id: &str,
        status: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> StoreResult<Vec<Task>> {
        self.require_workspace(workspace_id)?;
        let limit = limit.min(5000) as i64;
        let offset = i64::try_from(offset).unwrap_or(i64::MAX);
        let mut statement = if status.is_some() {
            self.connection.prepare("SELECT id FROM tasks WHERE workspace_id=?1 AND status=?2 ORDER BY created_at, id LIMIT ?3 OFFSET ?4")?
        } else {
            self.connection.prepare("SELECT id FROM tasks WHERE workspace_id=?1 ORDER BY created_at, id LIMIT ?2 OFFSET ?3")?
        };
        let ids: Vec<String> = if let Some(status) = status {
            statement
                .query_map(params![workspace_id, status, limit, offset], |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?
        } else {
            statement
                .query_map(params![workspace_id, limit, offset], |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        ids.into_iter().map(|id| self.task(&id)).collect()
    }

    pub fn task_subtree(
        &self,
        workspace_id: &str,
        root_task_id: &str,
        limit: usize,
        offset: usize,
    ) -> StoreResult<Vec<Task>> {
        self.require_task_in_workspace(root_task_id, workspace_id)?;
        let mut statement = self.connection.prepare(
            "WITH RECURSIVE scope(id) AS (
               SELECT id FROM tasks WHERE workspace_id=?1 AND id=?2
               UNION ALL
               SELECT child.id FROM tasks child JOIN scope parent ON child.parent_id=parent.id
                WHERE child.workspace_id=?1
             )
             SELECT task.id, task.workspace_id, task.parent_id, task.title, task.objective,
                    task.kind, task.status, task.owner_agent_id, task.success_conditions,
                    task.required_artifacts, task.risk_level, task.auto_complete_allowed,
                    task.workspace_mode, task.worktree_enabled, task.worktree_path,
                    task.revision, task.created_at, task.updated_at
             FROM tasks task JOIN scope ON scope.id=task.id
             ORDER BY task.created_at, task.id LIMIT ?3 OFFSET ?4",
        )?;
        let rows = statement.query_map(
            params![
                workspace_id,
                root_task_id,
                limit.min(5000) as i64,
                offset.min(10_000_000) as i64
            ],
            task_row,
        )?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn task_subtree_ids(
        &self,
        workspace_id: &str,
        root_task_id: &str,
    ) -> StoreResult<std::collections::HashSet<String>> {
        self.require_task_in_workspace(root_task_id, workspace_id)?;
        let mut statement = self.connection.prepare(
            "WITH RECURSIVE scope(id) AS (
               SELECT id FROM tasks WHERE workspace_id=?1 AND id=?2
               UNION ALL
               SELECT child.id FROM tasks child JOIN scope parent ON child.parent_id=parent.id
                WHERE child.workspace_id=?1
             ) SELECT id FROM scope",
        )?;
        let rows = statement.query_map(params![workspace_id, root_task_id], |row| row.get(0))?;
        rows.collect::<Result<std::collections::HashSet<_>, _>>()
            .map_err(StoreError::Sql)
    }

    pub fn ready_tasks(
        &self,
        workspace_id: &str,
        limit: usize,
        offset: usize,
    ) -> StoreResult<Vec<Task>> {
        self.require_workspace(workspace_id)?;
        let limit = limit.min(5000) as i64;
        let offset = i64::try_from(offset).unwrap_or(i64::MAX);
        let mut statement = self.connection.prepare(
            "SELECT task.id FROM tasks task
             WHERE task.workspace_id = ?1
               AND task.status IN ('planning', 'collaborating')
               AND NOT EXISTS (
                 SELECT 1 FROM task_relations relation
                 JOIN tasks dependency ON dependency.id = relation.to_task_id
                 WHERE relation.workspace_id = task.workspace_id
                   AND relation.from_task_id = task.id
                   AND relation.relation_type = 'depends_on'
                   AND dependency.status != 'completed'
               )
             ORDER BY task.created_at, task.id LIMIT ?2 OFFSET ?3",
        )?;
        let ids = statement
            .query_map(params![workspace_id, limit, offset], |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        ids.into_iter().map(|id| self.task(&id)).collect()
    }

    /// Reads a stable keyset page of runnable tasks. Unlike offset paging,
    /// completing or pausing earlier tasks cannot shift later tasks behind the
    /// cursor while the scheduler is consuming the result set.
    pub fn ready_tasks_after(
        &self,
        workspace_id: &str,
        limit: usize,
        after: Option<(&str, &str)>,
    ) -> StoreResult<(Vec<Task>, bool)> {
        self.require_workspace(workspace_id)?;
        let page_limit = limit.clamp(1, 5000);
        let query_limit = i64::try_from(page_limit + 1).unwrap_or(i64::MAX);
        let after_created_at = after.map(|(created_at, _)| created_at);
        let after_id = after.map(|(_, id)| id);
        let mut statement = self.connection.prepare(
            "SELECT task.id FROM tasks task
             WHERE task.workspace_id = ?1
               AND task.status IN ('planning', 'collaborating')
               AND NOT EXISTS (
                 SELECT 1 FROM task_relations relation
                 JOIN tasks dependency ON dependency.id = relation.to_task_id
                 WHERE relation.workspace_id = task.workspace_id
                   AND relation.from_task_id = task.id
                   AND relation.relation_type = 'depends_on'
                   AND dependency.status != 'completed'
               )
               AND (?2 IS NULL OR task.created_at > ?2
                 OR (task.created_at = ?2 AND task.id > ?3))
             ORDER BY task.created_at, task.id LIMIT ?4",
        )?;
        let mut ids = statement
            .query_map(
                params![workspace_id, after_created_at, after_id, query_limit],
                |row| row.get::<_, String>(0),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        let has_more = ids.len() > page_limit;
        ids.truncate(page_limit);
        let tasks = ids
            .into_iter()
            .map(|id| self.task(&id))
            .collect::<StoreResult<Vec<_>>>()?;
        Ok((tasks, has_more))
    }

    pub fn completion_candidates(
        &self,
        workspace_id: &str,
        limit: usize,
        after: Option<(&str, &str)>,
    ) -> StoreResult<Vec<Task>> {
        self.require_workspace(workspace_id)?;
        let limit = limit.min(5000) as i64;
        let after_created_at = after.map(|(created_at, _)| created_at);
        let after_id = after.map(|(_, id)| id);
        let mut statement = self.connection.prepare(
            "SELECT task.id FROM tasks task
             WHERE task.workspace_id = ?1
               AND task.status IN ('collaborating', 'converging')
               AND EXISTS (
                 SELECT 1 FROM runs latest
                 WHERE latest.id = (
                   SELECT candidate.id FROM runs candidate
                   WHERE candidate.workspace_id = task.workspace_id
                     AND candidate.task_id = task.id
                   ORDER BY candidate.created_at DESC, candidate.id DESC LIMIT 1
                 )
                   AND latest.status = 'completed'
               )
               AND NOT EXISTS (
                 SELECT 1 FROM tasks child
                 WHERE child.workspace_id = task.workspace_id
                   AND child.parent_id = task.id
                   AND child.status != 'completed'
               )
               AND NOT EXISTS (
                 SELECT 1 FROM messages pending_message
                 WHERE pending_message.workspace_id = task.workspace_id
                   AND pending_message.task_id = task.id
                   AND ((pending_message.recipient_id IS NOT NULL
                         AND pending_message.status IN ('open', 'in_progress')
                         AND EXISTS(SELECT 1 FROM agents recipient
                                    WHERE recipient.workspace_id=pending_message.workspace_id
                                      AND recipient.id=pending_message.recipient_id))
                        OR EXISTS(SELECT 1 FROM message_mentions mention
                                  WHERE mention.message_id=pending_message.id
                                    AND mention.status IN ('open', 'in_progress')))
               )
               AND (?2 IS NULL OR task.created_at > ?2
                 OR (task.created_at = ?2 AND task.id > ?3))
             ORDER BY task.created_at, task.id LIMIT ?4",
        )?;
        let ids = statement
            .query_map(
                params![workspace_id, after_created_at, after_id, limit],
                |row| row.get::<_, String>(0),
            )?
            .collect::<Result<Vec<_>, _>>()?;
        ids.into_iter().map(|id| self.task(&id)).collect()
    }

    pub fn add_relation(&mut self, input: RelationInput) -> StoreResult<Value> {
        self.require_task_in_workspace(&input.from_task_id, &input.workspace_id)?;
        self.require_task_in_workspace(&input.to_task_id, &input.workspace_id)?;
        if input.from_task_id == input.to_task_id {
            return Err(StoreError::Invalid("a task cannot relate to itself".into()));
        }
        if input.relation_type == RelationType::DependsOn
            && self.dependency_reaches(&input.to_task_id, &input.from_task_id)?
        {
            return Err(StoreError::Conflict {
                message: format!(
                    "dependency would create a cycle: {} -> {}",
                    input.from_task_id, input.to_task_id
                ),
                revision: None,
            });
        }
        let id = new_id("relation");
        let now = now_string();
        let transaction = self.connection.transaction()?;
        transaction.execute("INSERT INTO task_relations(id, workspace_id, from_task_id, to_task_id, relation_type, created_at) VALUES(?1,?2,?3,?4,?5,?6)", params![id, input.workspace_id, input.from_task_id, input.to_task_id, input.relation_type.as_str(), now])?;
        append_event_tx(
            &transaction,
            &input.workspace_id,
            "task_relation",
            &id,
            &input.actor_id,
            "task.relation_added",
            json!({"fromTaskId": input.from_task_id, "toTaskId": input.to_task_id, "relationType": input.relation_type}),
            None,
        )?;
        transaction.commit()?;
        Ok(
            json!({"id": id, "fromTaskId": input.from_task_id, "toTaskId": input.to_task_id, "relationType": input.relation_type}),
        )
    }

    pub fn relations(&self, workspace_id: &str, task_id: Option<&str>) -> StoreResult<Vec<Value>> {
        let mut statement = if task_id.is_some() {
            self.connection.prepare("SELECT id, from_task_id, to_task_id, relation_type, created_at FROM task_relations WHERE workspace_id=?1 AND (from_task_id=?2 OR to_task_id=?2) ORDER BY created_at, id")?
        } else {
            self.connection.prepare("SELECT id, from_task_id, to_task_id, relation_type, created_at FROM task_relations WHERE workspace_id=?1 ORDER BY created_at, id")?
        };
        let rows = if let Some(task_id) = task_id {
            statement.query_map(params![workspace_id, task_id], relation_value)?
        } else {
            statement.query_map([workspace_id], relation_value)?
        };
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn remove_relation(
        &mut self,
        workspace_id: &str,
        relation_id: &str,
        actor_id: &str,
    ) -> StoreResult<()> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "DELETE FROM task_relations WHERE id=?1 AND workspace_id=?2",
            params![relation_id, workspace_id],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound("relation not found".into()));
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "task_relation",
            relation_id,
            actor_id,
            "task.relation_removed",
            json!({}),
            None,
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn create_message(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        sender_id: &str,
        recipient_id: Option<&str>,
        message_type: MessageType,
        content: &str,
        expected_action: Option<&str>,
        priority: &str,
        evidence: Value,
    ) -> StoreResult<Message> {
        self.create_chat_message(
            workspace_id,
            task_id,
            sender_id,
            recipient_id,
            message_type,
            content,
            expected_action,
            priority,
            None,
            &[],
            None,
            evidence,
        )
    }

    pub fn create_chat_message(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        sender_id: &str,
        recipient_id: Option<&str>,
        message_type: MessageType,
        content: &str,
        expected_action: Option<&str>,
        priority: &str,
        reply_to_id: Option<&str>,
        mentioned_agent_ids: &[String],
        session_thread_id: Option<&str>,
        evidence: Value,
    ) -> StoreResult<Message> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        if !matches!(sender_id, "user" | "system") {
            if !self.agent_available_in_task(workspace_id, sender_id, task_id)? {
                return Err(StoreError::Invalid(
                    "message sender is not available in this task".into(),
                ));
            }
        }
        if let Some(recipient_id) = recipient_id {
            if !self.agent_available_in_task(workspace_id, recipient_id, task_id)? {
                return Err(StoreError::Invalid(
                    "message recipient is not available in this task; use an approval for the user"
                        .into(),
                ));
            }
        }
        if let Some(reply_to_id) = reply_to_id {
            let parent: Option<String> = self
                .connection
                .query_row(
                    "SELECT task_id FROM messages WHERE workspace_id=?1 AND id=?2",
                    params![workspace_id, reply_to_id],
                    |row| row.get(0),
                )
                .optional()?;
            if parent.as_deref() != Some(task_id) {
                return Err(StoreError::Invalid(
                    "reply target must be a message in the same task".into(),
                ));
            }
        }
        let inherited_session_thread_id =
            if session_thread_id.is_none() {
                if let Some(reply_to_id) = reply_to_id {
                    self.connection.query_row(
                    "SELECT session_thread_id FROM messages WHERE workspace_id=?1 AND id=?2",
                    params![workspace_id, reply_to_id],
                    |row| row.get::<_, Option<String>>(0),
                ).optional()?.flatten()
                } else {
                    None
                }
            } else {
                None
            };
        let linked_session_thread_id = session_thread_id
            .map(ToOwned::to_owned)
            .or(inherited_session_thread_id);
        let mut mentioned_agent_ids = mentioned_agent_ids.to_vec();
        mentioned_agent_ids.sort();
        mentioned_agent_ids.dedup();
        if let Some(recipient_id) = recipient_id {
            mentioned_agent_ids.retain(|mentioned| mentioned != recipient_id);
        }
        for mentioned_agent_id in &mentioned_agent_ids {
            if mentioned_agent_id.len() > 128 {
                return Err(StoreError::Invalid("mentioned Agent ID is too long".into()));
            }
            if !self.agent_available_in_task(workspace_id, mentioned_agent_id, task_id)? {
                return Err(StoreError::Invalid(
                    "mentioned Agent is not available in this task".into(),
                ));
            }
        }
        if content.len() > super::protocol::MAX_CONTENT_BYTES
            || sender_id.len() > 128
            || recipient_id.is_some_and(|id| id.len() > 128)
            || expected_action.is_some_and(|action| action.len() > 1024)
            || priority.len() > 32
            || reply_to_id.is_some_and(|id| id.len() > 128)
            || session_thread_id.is_some_and(|id| id.len() > 128)
            || evidence.to_string().len() > super::protocol::MAX_STRING_BYTES
        {
            return Err(StoreError::Invalid("message content is too large".into()));
        }
        let message = Message {
            id: new_id("message"),
            workspace_id: workspace_id.into(),
            task_id: task_id.into(),
            reply_to_id: reply_to_id.map(ToOwned::to_owned),
            sender_id: sender_id.into(),
            recipient_id: recipient_id.map(ToOwned::to_owned),
            message_type,
            status: MessageStatus::Open,
            content: content.into(),
            expected_action: expected_action.map(ToOwned::to_owned),
            priority: priority.into(),
            due_at: None,
            evidence_json: evidence,
            session_thread_id: linked_session_thread_id,
            created_at: now_string(),
        };
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if recipient_id.is_some() || !mentioned_agent_ids.is_empty() {
            let task = task_from_row(&transaction, task_id)?;
            if task.workspace_id != workspace_id {
                return Err(StoreError::NotFound("task not found in workspace".into()));
            }
            if task.status == TaskStatus::Completed {
                transaction.execute(
                    "UPDATE tasks SET status='collaborating', revision=revision+1, updated_at=?1
                     WHERE id=?2 AND revision=?3",
                    params![message.created_at, task_id, task.revision],
                )?;
                append_event_tx(
                    &transaction,
                    workspace_id,
                    "task",
                    task_id,
                    sender_id,
                    "task.transitioned",
                    json!({"from": TaskStatus::Completed, "to": TaskStatus::Collaborating}),
                    Some("收到新的协作消息"),
                )?;
            } else if !matches!(
                task.status,
                TaskStatus::Planning | TaskStatus::Collaborating
            ) {
                return Err(StoreError::Invalid(
                    "task must be planning or collaborating to receive an Agent request".into(),
                ));
            }
        }
        transaction.execute("INSERT INTO messages(id, workspace_id, task_id, reply_to_id, sender_id, recipient_id, message_type, status, content, expected_action, priority, due_at, evidence_json, created_at, session_thread_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)", params![message.id, message.workspace_id, message.task_id, message.reply_to_id, message.sender_id, message.recipient_id, message.message_type.as_str(), message.status.as_str(), message.content, message.expected_action, message.priority, message.due_at, message.evidence_json.to_string(), message.created_at, message.session_thread_id])?;
        for agent_id in &mentioned_agent_ids {
            transaction.execute(
                "INSERT INTO message_mentions(message_id, agent_id, status) VALUES(?1,?2,'open')",
                params![message.id, agent_id],
            )?;
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "message",
            &message.id,
            sender_id,
            "message.created",
            json!({"message": message, "mentionedAgentIds": mentioned_agent_ids}),
            None,
        )?;
        transaction.commit()?;
        Ok(message)
    }

    pub fn message_task_id(&self, workspace_id: &str, message_id: &str) -> StoreResult<String> {
        self.connection
            .query_row(
                "SELECT task_id FROM messages WHERE workspace_id=?1 AND id=?2",
                params![workspace_id, message_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound("message not found".into()))
    }

    pub fn run_session_thread_id(
        &self,
        workspace_id: &str,
        run_id: &str,
    ) -> StoreResult<Option<String>> {
        let input_json: Option<String> = self
            .connection
            .query_row(
                "SELECT input_json FROM runs WHERE workspace_id=?1 AND id=?2",
                params![workspace_id, run_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(input_json
            .and_then(|input| serde_json::from_str::<Value>(&input).ok())
            .and_then(|input| {
                input
                    .get("sessionThreadId")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            }))
    }

    pub fn pending_messages(
        &self,
        workspace_id: &str,
        limit: usize,
        after: Option<(&str, &str)>,
    ) -> StoreResult<Vec<Value>> {
        self.require_workspace(workspace_id)?;
        let limit = limit.min(5000) as i64;
        let after_created_at = after.map(|(created_at, _)| created_at);
        let after_id = after.map(|(_, id)| id);
        let mut statement = self.connection.prepare(
            "SELECT message.id, message.task_id, message.sender_id, message.recipient_id,
                    message.message_type, message.status, message.content,
                    message.expected_action, message.priority, message.due_at,
                    message.evidence_json, message.created_at, message.reply_to_id,
                    message.session_thread_id,
                    COALESCE((SELECT group_concat(mention.agent_id, ',')
                              FROM message_mentions mention
                              WHERE mention.message_id=message.id AND mention.status='open'), ''),
                    message.rowid
             FROM messages message
             JOIN tasks task ON task.id = message.task_id
             WHERE message.workspace_id = ?1
               AND ((message.recipient_id IS NOT NULL AND message.status = 'open'
                     AND EXISTS(SELECT 1 FROM agents recipient
                                WHERE recipient.workspace_id=message.workspace_id
                                  AND recipient.id=message.recipient_id))
                    OR EXISTS(SELECT 1 FROM message_mentions mention
                              WHERE mention.message_id=message.id AND mention.status='open'))
               AND task.status IN ('planning', 'collaborating')
               AND (?2 IS NULL OR message.created_at > ?2
                 OR (message.created_at = ?2
                     AND message.rowid > (SELECT cursor.rowid FROM messages cursor WHERE cursor.id=?3)))
             ORDER BY message.created_at, message.rowid LIMIT ?4",
        )?;
        let rows = statement
            .query_map(
                params![workspace_id, after_created_at, after_id, limit],
                message_value,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn claim_message(
        &mut self,
        workspace_id: &str,
        message_id: &str,
        actor_id: &str,
    ) -> StoreResult<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mention_exists: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM message_mentions WHERE message_id=?1 AND agent_id=?2)",
            params![message_id, actor_id],
            |row| row.get(0),
        )?;
        let changed = if mention_exists {
            transaction.execute(
                "UPDATE message_mentions SET status='in_progress'
                 WHERE message_id=?1 AND agent_id=?2 AND status='open'",
                params![message_id, actor_id],
            )?
        } else {
            transaction.execute(
                "UPDATE messages SET status='in_progress'
                 WHERE workspace_id=?1 AND id=?2 AND recipient_id=?3 AND status='open'",
                params![workspace_id, message_id, actor_id],
            )?
        };
        if changed == 0 {
            return Err(StoreError::Conflict {
                message: "message is no longer open or is assigned to another Agent".into(),
                revision: None,
            });
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "message",
            message_id,
            actor_id,
            "message.started",
            json!({"status": "in_progress"}),
            None,
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn release_message(
        &mut self,
        workspace_id: &str,
        message_id: &str,
        actor_id: &str,
        reason: &str,
    ) -> StoreResult<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mention_exists: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM message_mentions WHERE message_id=?1 AND agent_id=?2)",
            params![message_id, actor_id],
            |row| row.get(0),
        )?;
        let changed = if mention_exists {
            transaction.execute(
                "UPDATE message_mentions SET status='open'
                 WHERE message_id=?1 AND agent_id=?2 AND status='in_progress'",
                params![message_id, actor_id],
            )?
        } else {
            transaction.execute(
                "UPDATE messages SET status='open'
                 WHERE workspace_id=?1 AND id=?2 AND recipient_id=?3 AND status='in_progress'",
                params![workspace_id, message_id, actor_id],
            )?
        };
        if changed == 0 {
            let already_open: bool = if mention_exists {
                transaction.query_row(
                    "SELECT EXISTS(SELECT 1 FROM message_mentions
                     WHERE message_id=?1 AND agent_id=?2 AND status='open')",
                    params![message_id, actor_id],
                    |row| row.get(0),
                )?
            } else {
                transaction.query_row(
                    "SELECT EXISTS(SELECT 1 FROM messages
                     WHERE workspace_id=?1 AND id=?2 AND recipient_id=?3 AND status='open')",
                    params![workspace_id, message_id, actor_id],
                    |row| row.get(0),
                )?
            };
            if already_open {
                transaction.commit()?;
                return Ok(());
            }
            return Err(StoreError::Conflict {
                message: "message is no longer in progress or is assigned to another Agent".into(),
                revision: None,
            });
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "message",
            message_id,
            actor_id,
            "message.reopened",
            json!({"status": "open"}),
            Some(reason),
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn acknowledge_message(
        &mut self,
        workspace_id: &str,
        message_id: &str,
        actor_id: &str,
    ) -> StoreResult<()> {
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mention_exists: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM message_mentions WHERE message_id=?1 AND agent_id=?2)",
            params![message_id, actor_id],
            |row| row.get(0),
        )?;
        let changed = if mention_exists {
            transaction.execute(
                "UPDATE message_mentions SET status='closed'
                 WHERE message_id=?1 AND agent_id=?2 AND status='in_progress'",
                params![message_id, actor_id],
            )?
        } else {
            transaction.execute(
                "UPDATE messages SET status='closed'
                 WHERE workspace_id=?1 AND id=?2 AND recipient_id=?3 AND status='in_progress'",
                params![workspace_id, message_id, actor_id],
            )?
        };
        if changed == 0 {
            return Err(StoreError::Conflict {
                message: "message is not an active request assigned to this Agent".into(),
                revision: None,
            });
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "message",
            message_id,
            actor_id,
            "message.acknowledged",
            json!({"status": "closed"}),
            None,
        )?;
        transaction.commit()?;
        Ok(())
    }

    #[cfg(test)]
    pub fn respond_to_message(
        &mut self,
        workspace_id: &str,
        message_id: &str,
        sender_id: &str,
        message_type: MessageType,
        content: &str,
        priority: &str,
        evidence: Value,
    ) -> StoreResult<Value> {
        self.respond_to_message_with_session(
            workspace_id,
            message_id,
            sender_id,
            message_type,
            content,
            priority,
            None,
            evidence,
        )
    }

    pub fn respond_to_message_with_session(
        &mut self,
        workspace_id: &str,
        message_id: &str,
        sender_id: &str,
        message_type: MessageType,
        content: &str,
        priority: &str,
        session_thread_id: Option<&str>,
        evidence: Value,
    ) -> StoreResult<Value> {
        if content.trim().is_empty()
            || content.len() > super::protocol::MAX_CONTENT_BYTES
            || sender_id.len() > 128
            || priority.len() > 32
            || evidence.to_string().len() > super::protocol::MAX_STRING_BYTES
        {
            return Err(StoreError::Invalid(
                "message response is invalid or too large".into(),
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let original: Option<(String, String, Option<String>, String)> = transaction
            .query_row(
                "SELECT task_id, sender_id, recipient_id, status FROM messages
                 WHERE workspace_id=?1 AND id=?2",
                params![workspace_id, message_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((task_id, original_sender, recipient_id, status)) = original else {
            return Err(StoreError::NotFound("message not found".into()));
        };
        let is_mention_delivery: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM message_mentions
             WHERE message_id=?1 AND agent_id=?2 AND status IN ('open','in_progress'))",
            params![message_id, sender_id],
            |row| row.get(0),
        )?;
        if recipient_id
            .as_deref()
            .is_some_and(|recipient| recipient != sender_id)
            && !is_mention_delivery
        {
            return Err(StoreError::Invalid(
                "only the assigned recipient can respond to this message".into(),
            ));
        }
        if !is_mention_delivery && !matches!(status.as_str(), "open" | "in_progress") {
            return Err(StoreError::Conflict {
                message: "message has already been answered or closed".into(),
                revision: None,
            });
        }
        let reply_status = if matches!(original_sender.as_str(), "user" | "system") {
            MessageStatus::Responded
        } else {
            MessageStatus::Open
        };
        let reply = Message {
            id: new_id("message"),
            workspace_id: workspace_id.into(),
            task_id,
            reply_to_id: Some(message_id.into()),
            sender_id: sender_id.into(),
            recipient_id: Some(original_sender),
            message_type,
            status: reply_status,
            content: content.into(),
            expected_action: None,
            priority: priority.into(),
            due_at: None,
            evidence_json: evidence,
            session_thread_id: session_thread_id.map(ToOwned::to_owned),
            created_at: now_string(),
        };
        let changed = if is_mention_delivery {
            transaction.execute(
                "UPDATE message_mentions SET status='responded'
                 WHERE message_id=?1 AND agent_id=?2 AND status IN ('open','in_progress')",
                params![message_id, sender_id],
            )?
        } else {
            transaction.execute(
                "UPDATE messages SET status='responded'
                 WHERE workspace_id=?1 AND id=?2 AND status=?3",
                params![workspace_id, message_id, status],
            )?
        };
        if changed == 0 {
            return Err(StoreError::Conflict {
                message: "message status changed while the response was being recorded".into(),
                revision: None,
            });
        }
        transaction.execute("INSERT INTO messages(id, workspace_id, task_id, reply_to_id, sender_id, recipient_id, message_type, status, content, expected_action, priority, due_at, evidence_json, created_at, session_thread_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)", params![reply.id, reply.workspace_id, reply.task_id, reply.reply_to_id, reply.sender_id, reply.recipient_id, reply.message_type.as_str(), reply.status.as_str(), reply.content, reply.expected_action, reply.priority, reply.due_at, reply.evidence_json.to_string(), reply.created_at, reply.session_thread_id])?;
        append_event_tx(
            &transaction,
            workspace_id,
            "message",
            message_id,
            sender_id,
            "message.responded",
            json!({"replyMessageId": reply.id, "status": "responded"}),
            None,
        )?;
        append_event_tx(
            &transaction,
            workspace_id,
            "message",
            &reply.id,
            sender_id,
            "message.created",
            json!({"message": reply}),
            None,
        )?;
        transaction.commit()?;
        Ok(json!({"reply": reply, "replyToId": message_id, "status": "responded"}))
    }

    pub fn list_messages(
        &self,
        workspace_id: &str,
        task_id: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> StoreResult<Vec<Value>> {
        let limit = limit.min(50) as i64;
        let offset = offset.min(10_000_000) as i64;
        let mut statement = if task_id.is_some() {
            self.connection.prepare("SELECT message.id, message.task_id, message.sender_id, message.recipient_id, message.message_type, message.status, message.content, message.expected_action, message.priority, message.due_at, message.evidence_json, message.created_at, message.reply_to_id, message.session_thread_id, COALESCE((SELECT group_concat(mention.agent_id, ',') FROM message_mentions mention WHERE mention.message_id=message.id), ''), message.rowid FROM messages message WHERE message.workspace_id=?1 AND message.task_id=?2 ORDER BY message.created_at DESC, message.rowid DESC LIMIT ?3 OFFSET ?4")?
        } else {
            self.connection.prepare("SELECT message.id, message.task_id, message.sender_id, message.recipient_id, message.message_type, message.status, message.content, message.expected_action, message.priority, message.due_at, message.evidence_json, message.created_at, message.reply_to_id, message.session_thread_id, COALESCE((SELECT group_concat(mention.agent_id, ',') FROM message_mentions mention WHERE mention.message_id=message.id), ''), message.rowid FROM messages message WHERE message.workspace_id=?1 ORDER BY message.created_at DESC, message.rowid DESC LIMIT ?2 OFFSET ?3")?
        };
        let rows = if let Some(task_id) = task_id {
            statement.query_map(params![workspace_id, task_id, limit, offset], message_value)?
        } else {
            statement.query_map(params![workspace_id, limit, offset], message_value)?
        };
        rows.map(|row| Ok(row?)).collect()
    }

    /// Return only the metadata and a bounded excerpt needed by a workspace
    /// inbox.  Agents use `pending_messages` above when they need the complete
    /// body.  Keeping this query separate prevents a 64 MiB discussion message
    /// from being decoded merely because the user opened the inbox.
    pub fn pending_message_previews(
        &self,
        workspace_id: &str,
        limit: usize,
    ) -> StoreResult<Vec<Value>> {
        self.require_workspace(workspace_id)?;
        let limit = limit.min(5000) as i64;
        let mut statement = self.connection.prepare(
            "SELECT message.id, message.task_id, message.sender_id, message.recipient_id,
                    message.message_type, message.status, substr(message.content, 1, 2048),
                    message.expected_action, message.priority, message.due_at,
                    message.evidence_json, message.created_at, message.reply_to_id,
                    message.session_thread_id,
                    COALESCE((SELECT group_concat(mention.agent_id, ',')
                              FROM message_mentions mention
                              WHERE mention.message_id=message.id AND mention.status='open'), ''),
                    message.rowid, length(message.content) > 2048
             FROM messages message
             JOIN tasks task ON task.id = message.task_id
             WHERE message.workspace_id = ?1
               AND ((message.recipient_id IS NOT NULL AND message.status = 'open'
                     AND EXISTS(SELECT 1 FROM agents recipient
                                WHERE recipient.workspace_id=message.workspace_id
                                  AND recipient.id=message.recipient_id))
                    OR EXISTS(SELECT 1 FROM message_mentions mention
                              WHERE mention.message_id=message.id AND mention.status='open'))
               AND task.status IN ('planning', 'collaborating')
             ORDER BY message.created_at, message.rowid LIMIT ?2",
        )?;
        let rows = statement.query_map(params![workspace_id, limit], |row| {
            let mut value = message_value(row)?;
            if let Some(content) = value["content"].as_str() {
                if content.len() > 2048 {
                    let end = content.floor_char_boundary(2048 - "…".len());
                    value["content"] = json!(format!("{}…", &content[..end]));
                }
            }
            if row.get::<_, bool>(16)? {
                value["contentTruncated"] = json!(true);
            }
            Ok(value)
        })?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn list_messages_before(
        &self,
        workspace_id: &str,
        task_id: Option<&str>,
        limit: usize,
        before_created_at: &str,
        before_id: &str,
    ) -> StoreResult<Vec<Value>> {
        let mut statement = self.connection.prepare(
            "SELECT message.id, message.task_id, message.sender_id, message.recipient_id, message.message_type, message.status, message.content, message.expected_action, message.priority, message.due_at, message.evidence_json, message.created_at, message.reply_to_id, message.session_thread_id,
                    COALESCE((SELECT group_concat(mention.agent_id, ',') FROM message_mentions mention WHERE mention.message_id=message.id), '')
                    , message.rowid
             FROM messages message
             WHERE message.workspace_id=?1
               AND (?2 IS NULL OR message.task_id=?2)
               AND (message.created_at < ?3 OR (message.created_at = ?3
                    AND message.rowid < (SELECT cursor.rowid FROM messages cursor WHERE cursor.id=?4)))
             ORDER BY message.created_at DESC, message.rowid DESC
             LIMIT ?5",
        )?;
        let rows = statement.query_map(
            params![
                workspace_id,
                task_id,
                before_created_at,
                before_id,
                limit.min(50) as i64
            ],
            message_value,
        )?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn submit_artifact(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        producer_id: &str,
        artifact_type: ArtifactType,
        title: &str,
        content: &str,
        required: bool,
        evidence: Value,
    ) -> StoreResult<Value> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        if title.trim().is_empty() || content.is_empty() {
            return Err(StoreError::Invalid(
                "artifact title and content are required".into(),
            ));
        }
        if content.len() > super::protocol::MAX_CONTENT_BYTES
            || title.len() > 1024
            || producer_id.len() > 128
            || evidence.to_string().len() > super::protocol::MAX_STRING_BYTES
        {
            return Err(StoreError::Invalid(
                "artifact exceeds the configured size limit".into(),
            ));
        }
        let artifact_id = new_id("artifact");
        let version_id = new_id("artifact-version");
        let now = now_string();
        let transaction = self.connection.transaction()?;
        transaction.execute("INSERT INTO artifacts(id, workspace_id, task_id, producer_id, artifact_type, title, status, required, latest_version, created_at) VALUES(?1,?2,?3,?4,?5,?6,'pending_review',?7,1,?8)", params![artifact_id, workspace_id, task_id, producer_id, artifact_type.as_str(), title, required as i64, now])?;
        transaction.execute("INSERT INTO artifact_versions(id, artifact_id, version, content, evidence_json, created_at) VALUES(?1,?2,1,?3,?4,?5)", params![version_id, artifact_id, content, evidence.to_string(), now])?;
        append_event_tx(
            &transaction,
            workspace_id,
            "artifact",
            &artifact_id,
            producer_id,
            "artifact.submitted",
            json!({"artifactId": artifact_id, "version": 1, "title": title, "artifactType": artifact_type}),
            None,
        )?;
        transaction.commit()?;
        Ok(
            json!({"id": artifact_id, "versionId": version_id, "version": 1, "status": "pending_review"}),
        )
    }

    pub fn review_artifact(
        &mut self,
        workspace_id: &str,
        artifact_id: &str,
        reviewer_id: &str,
        version: i64,
        result: ReviewResult,
        comment: &str,
    ) -> StoreResult<Value> {
        let (artifact_workspace, latest_version, producer_id): (String, i64, String) = self
            .connection
            .query_row(
                "SELECT workspace_id, latest_version, producer_id FROM artifacts WHERE id=?1",
                [artifact_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound("artifact not found".into()))?;
        if artifact_workspace != workspace_id {
            return Err(StoreError::NotFound(
                "artifact not found in workspace".into(),
            ));
        }
        if reviewer_id == producer_id {
            return Err(StoreError::Invalid(
                "artifact producers cannot review their own artifacts".into(),
            ));
        }
        if version < 1 {
            return Err(StoreError::Invalid(
                "artifact version must be positive".into(),
            ));
        }
        let version_exists: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM artifact_versions WHERE artifact_id=?1 AND version=?2)",
            params![artifact_id, version],
            |row| row.get(0),
        )?;
        if !version_exists {
            return Err(StoreError::NotFound("artifact version not found".into()));
        }
        if reviewer_id.len() > 128 || comment.len() > super::protocol::MAX_STRING_BYTES {
            return Err(StoreError::Invalid(
                "review exceeds the configured size limit".into(),
            ));
        }
        let id = new_id("review");
        let now = now_string();
        let status = match result {
            ReviewResult::Accepted => ArtifactStatus::Accepted,
            ReviewResult::ConditionallyAccepted => ArtifactStatus::ConditionallyAccepted,
            ReviewResult::ChangesRequested => ArtifactStatus::ChangesRequested,
            ReviewResult::Rejected => ArtifactStatus::Rejected,
            ReviewResult::Indeterminate => ArtifactStatus::Indeterminate,
        };
        let transaction = self.connection.transaction()?;
        transaction.execute("INSERT INTO reviews(id, artifact_id, version, reviewer_id, result, comment, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)", params![id, artifact_id, version, reviewer_id, result.as_str(), comment, now])?;
        if version == latest_version {
            transaction.execute(
                "UPDATE artifacts SET status=?1 WHERE id=?2",
                params![status.as_str(), artifact_id],
            )?;
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "artifact",
            artifact_id,
            reviewer_id,
            "artifact.reviewed",
            json!({"version": version, "result": result, "comment": comment}),
            None,
        )?;
        transaction.commit()?;
        Ok(
            json!({"id": id, "artifactId": artifact_id, "version": version, "result": result, "artifactStatus": status}),
        )
    }

    pub fn create_artifact_version(
        &mut self,
        workspace_id: &str,
        artifact_id: &str,
        producer_id: &str,
        expected_version: i64,
        content: &str,
        content_ref: Option<&str>,
        evidence: Value,
    ) -> StoreResult<Value> {
        if expected_version < 1 {
            return Err(StoreError::Invalid(
                "expected artifact version must be positive".into(),
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (artifact_workspace, current_version): (String, i64) = transaction
            .query_row(
                "SELECT workspace_id, latest_version FROM artifacts WHERE id=?1",
                [artifact_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound("artifact not found".into()))?;
        if artifact_workspace != workspace_id {
            return Err(StoreError::NotFound(
                "artifact not found in workspace".into(),
            ));
        }
        if current_version != expected_version {
            return Err(StoreError::Conflict {
                message: "artifact changed since the current version was read".into(),
                revision: Some(current_version),
            });
        }
        if content.is_empty() && content_ref.is_none() {
            return Err(StoreError::Invalid(
                "artifact version content or contentRef is required".into(),
            ));
        }
        if content.len() > super::protocol::MAX_CONTENT_BYTES
            || content_ref.is_some_and(|reference| reference.len() > 4096)
            || producer_id.len() > 128
            || evidence.to_string().len() > super::protocol::MAX_STRING_BYTES
        {
            return Err(StoreError::Invalid(
                "artifact version exceeds the configured size limit".into(),
            ));
        }
        let version = current_version + 1;
        let version_id = new_id("artifact-version");
        let now = now_string();
        transaction.execute(
            "INSERT INTO artifact_versions(id, artifact_id, version, content, content_ref, evidence_json, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![version_id, artifact_id, version, content, content_ref, evidence.to_string(), now],
        )?;
        transaction.execute(
            "UPDATE artifacts SET latest_version=?1, status='pending_review' WHERE id=?2",
            params![version, artifact_id],
        )?;
        append_event_tx(
            &transaction,
            workspace_id,
            "artifact",
            artifact_id,
            producer_id,
            "artifact.version_created",
            json!({"version": version, "contentRef": content_ref}),
            None,
        )?;
        transaction.commit()?;
        Ok(
            json!({"artifactId": artifact_id, "versionId": version_id, "version": version, "status": "pending_review"}),
        )
    }

    pub fn artifact_detail(&self, workspace_id: &str, artifact_id: &str) -> StoreResult<Value> {
        let artifact = self
            .artifacts(workspace_id, None)?
            .into_iter()
            .find(|item| item["id"].as_str() == Some(artifact_id))
            .ok_or_else(|| StoreError::NotFound("artifact not found".into()))?;
        let mut versions_statement = self.connection.prepare("SELECT id, version, content, content_ref, evidence_json, created_at FROM artifact_versions WHERE artifact_id=?1 ORDER BY version")?;
        let versions = versions_statement
            .query_map([artifact_id], |row| {
                Ok(json!({"id": row.get::<_, String>(0)?, "version": row.get::<_, i64>(1)?, "content": row.get::<_, String>(2)?, "contentRef": row.get::<_, Option<String>>(3)?, "evidence": serde_json::from_str::<Value>(&row.get::<_, String>(4)?).unwrap_or(json!({})), "createdAt": row.get::<_, String>(5)?}))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut reviews_statement = self.connection.prepare("SELECT id, version, reviewer_id, result, comment, created_at FROM reviews WHERE artifact_id=?1 ORDER BY created_at, id")?;
        let reviews = reviews_statement
            .query_map([artifact_id], |row| {
                Ok(json!({"id": row.get::<_, String>(0)?, "version": row.get::<_, i64>(1)?, "reviewerId": row.get::<_, String>(2)?, "result": row.get::<_, String>(3)?, "comment": row.get::<_, String>(4)?, "createdAt": row.get::<_, String>(5)?}))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({"artifact": artifact, "versions": versions, "reviews": reviews}))
    }

    pub fn artifacts(&self, workspace_id: &str, task_id: Option<&str>) -> StoreResult<Vec<Value>> {
        let mut statement = if task_id.is_some() {
            self.connection.prepare("SELECT id, task_id, producer_id, artifact_type, title, status, required, latest_version, created_at FROM artifacts WHERE workspace_id=?1 AND task_id=?2 ORDER BY created_at, id")?
        } else {
            self.connection.prepare("SELECT id, task_id, producer_id, artifact_type, title, status, required, latest_version, created_at FROM artifacts WHERE workspace_id=?1 ORDER BY created_at, id")?
        };
        let rows = if let Some(task_id) = task_id {
            statement.query_map(params![workspace_id, task_id], artifact_value)?
        } else {
            statement.query_map([workspace_id], artifact_value)?
        };
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn create_approval(
        &mut self,
        workspace_id: &str,
        task_id: Option<&str>,
        run_id: Option<&str>,
        kind: ApprovalKind,
        title: &str,
        detail: &str,
        requested_by: &str,
    ) -> StoreResult<Approval> {
        if title.trim().is_empty()
            || title.len() > 1024
            || detail.len() > super::protocol::MAX_STRING_BYTES
            || requested_by.len() > 128
            || run_id.is_some_and(|id| id.len() > 128)
        {
            return Err(StoreError::Invalid(
                "approval exceeds the configured size limit".into(),
            ));
        }
        if let Some(task_id) = task_id {
            self.require_task_in_workspace(task_id, workspace_id)?;
        }
        let approval = Approval {
            id: new_id("approval"),
            workspace_id: workspace_id.into(),
            task_id: task_id.map(ToOwned::to_owned),
            run_id: run_id.map(ToOwned::to_owned),
            kind,
            status: ApprovalStatus::Pending,
            title: title.into(),
            detail: detail.into(),
            requested_by: requested_by.into(),
            resolved_by: None,
            response: None,
            created_at: now_string(),
            resolved_at: None,
        };
        let transaction = self.connection.transaction()?;
        transaction.execute("INSERT INTO approvals(id, workspace_id, task_id, run_id, kind, status, title, detail, requested_by, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)", params![approval.id, approval.workspace_id, approval.task_id, approval.run_id, approval.kind.as_str(), approval.status.as_str(), approval.title, approval.detail, approval.requested_by, approval.created_at])?;
        append_event_tx(
            &transaction,
            workspace_id,
            "approval",
            &approval.id,
            requested_by,
            "approval.created",
            json!({"kind": approval.kind, "title": approval.title}),
            None,
        )?;
        transaction.commit()?;
        Ok(approval)
    }

    pub fn create_budget_approval(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        run_id: Option<&str>,
        agent_id: &str,
        metric: &str,
        title: &str,
        detail: &str,
        requested_by: &str,
    ) -> StoreResult<Value> {
        if !matches!(
            metric,
            "model_cost" | "request_count" | "runtime_seconds" | "concurrency" | "tool_calls"
        ) {
            return Err(StoreError::Invalid("unsupported budget metric".into()));
        }
        self.require_task_in_workspace(task_id, workspace_id)?;
        let agent_exists: bool = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1 AND workspace_id=?2)",
            params![agent_id, workspace_id],
            |row| row.get(0),
        )?;
        if !agent_exists {
            return Err(StoreError::NotFound("agent not found in workspace".into()));
        }
        let existing: Option<String> = self
            .connection
            .query_row(
                "SELECT approval.id
                 FROM approvals approval
                 JOIN budget_authorizations authorization ON authorization.approval_id=approval.id
                 WHERE approval.workspace_id=?1 AND approval.task_id=?2 AND approval.run_id IS ?3
                   AND approval.kind='budget' AND approval.status='pending'
                   AND authorization.agent_id=?4 AND authorization.metric=?5
                 ORDER BY approval.created_at, approval.id LIMIT 1",
                params![workspace_id, task_id, run_id, agent_id, metric],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(approval_id) = existing {
            return self.approval(workspace_id, &approval_id);
        }
        let approval = self.create_approval(
            workspace_id,
            Some(task_id),
            run_id,
            ApprovalKind::Budget,
            title,
            detail,
            requested_by,
        )?;
        self.connection.execute(
            "INSERT INTO budget_authorizations(approval_id, workspace_id, task_id, agent_id, metric, created_at)
             VALUES(?1,?2,?3,?4,?5,?6)",
            params![approval.id, workspace_id, task_id, agent_id, metric, now_string()],
        )?;
        Ok(json!(approval))
    }

    pub fn available_budget_metrics(
        &self,
        workspace_id: &str,
        task_id: &str,
        agent_id: &str,
    ) -> StoreResult<std::collections::HashSet<String>> {
        self.require_task_in_workspace(task_id, workspace_id)?;
        let mut statement = self.connection.prepare(
            "SELECT authorization.metric
             FROM budget_authorizations authorization
             JOIN approvals approval ON approval.id=authorization.approval_id
             WHERE authorization.workspace_id=?1 AND authorization.task_id=?2
               AND authorization.agent_id=?3 AND authorization.consumed_at IS NULL
               AND approval.status='approved'",
        )?;
        let rows = statement.query_map(params![workspace_id, task_id, agent_id], |row| {
            row.get::<_, String>(0)
        })?;
        rows.collect::<Result<std::collections::HashSet<_>, _>>()
            .map_err(StoreError::Sql)
    }

    pub fn available_budget_authorizations(&self, workspace_id: &str) -> StoreResult<Vec<Value>> {
        self.require_workspace(workspace_id)?;
        let mut statement = self.connection.prepare(
            "SELECT authorization.approval_id, authorization.task_id, approval.run_id,
                    authorization.agent_id, authorization.metric, authorization.created_at
             FROM budget_authorizations authorization
             JOIN approvals approval ON approval.id=authorization.approval_id
             WHERE authorization.workspace_id=?1 AND authorization.consumed_at IS NULL
               AND approval.status='approved'
             ORDER BY authorization.created_at, authorization.approval_id LIMIT 5000",
        )?;
        let rows = statement.query_map([workspace_id], |row| {
            Ok(json!({
                "approvalId": row.get::<_, String>(0)?,
                "taskId": row.get::<_, String>(1)?,
                "runId": row.get::<_, Option<String>>(2)?,
                "agentId": row.get::<_, String>(3)?,
                "metric": row.get::<_, String>(4)?,
                "createdAt": row.get::<_, String>(5)?
            }))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(StoreError::Sql)
    }

    pub fn request_final_confirmation(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        actor_id: &str,
        expected_revision: Option<i64>,
    ) -> StoreResult<Value> {
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let task = task_from_row(&transaction, task_id)?;
        if task.workspace_id != workspace_id {
            return Err(StoreError::NotFound("task not found in workspace".into()));
        }
        if expected_revision.is_some_and(|revision| revision != task.revision) {
            return Err(StoreError::Conflict {
                message: "task changed since it was read".into(),
                revision: Some(task.revision),
            });
        }
        if !task_completion_satisfied_tx(&transaction, &task)? {
            return Err(StoreError::Invalid(
                "task is missing success conditions or accepted required artifacts".into(),
            ));
        }
        let existing: Option<String> = transaction
            .query_row(
                "SELECT id FROM approvals WHERE workspace_id=?1 AND task_id=?2 AND kind='final_confirmation' AND status='pending' ORDER BY created_at LIMIT 1",
                params![workspace_id, task_id],
                |row| row.get(0),
            )
            .optional()?;
        let approval_id = existing.clone().unwrap_or_else(|| new_id("approval"));
        if task.status != TaskStatus::WaitingUser {
            if !super::lifecycle::task_transition_allowed(task.status, TaskStatus::WaitingUser) {
                return Err(StoreError::Invalid(format!(
                    "cannot request final confirmation while task is {}",
                    task.status
                )));
            }
            let now = now_string();
            transaction.execute(
                "UPDATE tasks SET status='waiting_user', revision=revision+1, updated_at=?1 WHERE id=?2 AND revision=?3",
                params![now, task_id, task.revision],
            )?;
            append_event_tx(
                &transaction,
                workspace_id,
                "task",
                task_id,
                actor_id,
                "task.transitioned",
                json!({"from": task.status, "to": TaskStatus::WaitingUser}),
                Some("waiting for final user confirmation"),
            )?;
        }
        if existing.is_none() {
            let approval = Approval {
                id: approval_id.clone(),
                workspace_id: workspace_id.into(),
                task_id: Some(task_id.into()),
                run_id: None,
                kind: ApprovalKind::FinalConfirmation,
                status: ApprovalStatus::Pending,
                title: "确认任务完成".into(),
                detail: "任务已满足必需产物检查，等待用户最终确认。".into(),
                requested_by: actor_id.into(),
                resolved_by: None,
                response: None,
                created_at: now_string(),
                resolved_at: None,
            };
            transaction.execute(
                "INSERT INTO approvals(id, workspace_id, task_id, kind, status, title, detail, requested_by, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![approval.id, workspace_id, task_id, approval.kind.as_str(), approval.status.as_str(), approval.title, approval.detail, actor_id, approval.created_at],
            )?;
            append_event_tx(
                &transaction,
                workspace_id,
                "approval",
                &approval.id,
                actor_id,
                "approval.created",
                json!({"kind": approval.kind, "title": approval.title}),
                None,
            )?;
        }
        let task = task_from_row(&transaction, task_id)?;
        transaction.commit()?;
        Ok(json!({"approvalId": approval_id, "task": task, "status": "pending"}))
    }

    pub fn resolve_final_confirmation(
        &mut self,
        workspace_id: &str,
        approval_id: &str,
        status: ApprovalStatus,
        actor_id: &str,
        response: Option<&str>,
    ) -> StoreResult<Value> {
        if !matches!(
            status,
            ApprovalStatus::Approved
                | ApprovalStatus::Rejected
                | ApprovalStatus::NeedsInformation
                | ApprovalStatus::Cancelled
        ) {
            return Err(StoreError::Invalid(
                "invalid approval resolution status".into(),
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let approval: Option<(String, String)> = transaction
            .query_row(
                "SELECT task_id, status FROM approvals WHERE id=?1 AND workspace_id=?2 AND kind='final_confirmation'",
                params![approval_id, workspace_id],
                |row| Ok((row.get::<_, Option<String>>(0)?.unwrap_or_default(), row.get(1)?)),
            )
            .optional()?;
        let Some((task_id, current_status)) = approval else {
            return Err(StoreError::NotFound("final confirmation not found".into()));
        };
        if current_status != ApprovalStatus::Pending.as_str() {
            return Err(StoreError::Conflict {
                message: "approval is no longer pending".into(),
                revision: None,
            });
        }
        let task = task_from_row(&transaction, &task_id)?;
        if status == ApprovalStatus::Approved && !task_completion_satisfied_tx(&transaction, &task)?
        {
            return Err(StoreError::Conflict {
                message: "task no longer satisfies its completion requirements".into(),
                revision: Some(task.revision),
            });
        }
        let next_task_status = if status == ApprovalStatus::Approved {
            TaskStatus::Completed
        } else {
            TaskStatus::Collaborating
        };
        if !super::lifecycle::task_transition_allowed(task.status, next_task_status) {
            return Err(StoreError::Invalid(format!(
                "cannot resolve final confirmation while task is {}",
                task.status
            )));
        }
        let now = now_string();
        let changed = transaction.execute(
            "UPDATE approvals SET status=?1, resolved_by=?2, response=?3, resolved_at=?4 WHERE id=?5 AND workspace_id=?6 AND status='pending'",
            params![status.as_str(), actor_id, response, now, approval_id, workspace_id],
        )?;
        if changed == 0 {
            return Err(StoreError::Conflict {
                message: "approval is no longer pending".into(),
                revision: None,
            });
        }
        let task_changed = transaction.execute(
            "UPDATE tasks SET status=?1, revision=revision+1, updated_at=?2 WHERE id=?3 AND revision=?4",
            params![next_task_status.as_str(), now, task_id, task.revision],
        )?;
        if task_changed == 0 {
            return Err(StoreError::Conflict {
                message: "task changed while resolving final confirmation".into(),
                revision: Some(task.revision),
            });
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "approval",
            approval_id,
            actor_id,
            "approval.resolved",
            json!({"status": status, "response": response}),
            None,
        )?;
        append_event_tx(
            &transaction,
            workspace_id,
            "task",
            &task_id,
            actor_id,
            "task.transitioned",
            json!({"from": task.status, "to": next_task_status}),
            Some(if status == ApprovalStatus::Approved {
                "user approved task completion"
            } else {
                "user requested more collaboration"
            }),
        )?;
        transaction.commit()?;
        Ok(json!({"id": approval_id, "status": status, "taskId": task_id}))
    }

    pub fn list_approvals(
        &self,
        workspace_id: &str,
        status: Option<&str>,
    ) -> StoreResult<Vec<Value>> {
        let mut statement = if status.is_some() {
            self.connection.prepare("SELECT id, task_id, run_id, kind, status, title, detail, requested_by, resolved_by, response, created_at, resolved_at FROM approvals WHERE workspace_id=?1 AND status=?2 ORDER BY created_at, id")?
        } else {
            self.connection.prepare("SELECT id, task_id, run_id, kind, status, title, detail, requested_by, resolved_by, response, created_at, resolved_at FROM approvals WHERE workspace_id=?1 ORDER BY created_at, id")?
        };
        let rows = if let Some(status) = status {
            statement.query_map(params![workspace_id, status], approval_value)?
        } else {
            statement.query_map([workspace_id], approval_value)?
        };
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn approval(&self, workspace_id: &str, approval_id: &str) -> StoreResult<Value> {
        self.connection
            .query_row(
                "SELECT id, task_id, run_id, kind, status, title, detail, requested_by, resolved_by, response, created_at, resolved_at FROM approvals WHERE id=?1 AND workspace_id=?2",
                params![approval_id, workspace_id],
                approval_value,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound("approval not found".into()))
    }

    pub fn resolve_approval(
        &mut self,
        workspace_id: &str,
        approval_id: &str,
        status: ApprovalStatus,
        actor_id: &str,
        response: Option<&str>,
    ) -> StoreResult<Value> {
        if response.is_some_and(|value| value.len() > super::protocol::MAX_STRING_BYTES)
            || actor_id.len() > 128
        {
            return Err(StoreError::Invalid(
                "approval response exceeds the configured size limit".into(),
            ));
        }
        if !matches!(
            status,
            ApprovalStatus::Approved
                | ApprovalStatus::Rejected
                | ApprovalStatus::NeedsInformation
                | ApprovalStatus::Cancelled
        ) {
            return Err(StoreError::Invalid(
                "invalid approval resolution status".into(),
            ));
        }
        let current_status: Option<String> = self
            .connection
            .query_row(
                "SELECT status FROM approvals WHERE id=?1 AND workspace_id=?2",
                params![approval_id, workspace_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(current_status) = current_status else {
            return Err(StoreError::NotFound("approval not found".into()));
        };
        if current_status != ApprovalStatus::Pending.as_str() {
            return Err(StoreError::Conflict {
                message: "approval is no longer pending".into(),
                revision: None,
            });
        }
        let now = now_string();
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let changed = transaction.execute("UPDATE approvals SET status=?1, resolved_by=?2, response=?3, resolved_at=?4 WHERE id=?5 AND workspace_id=?6 AND status='pending'", params![status.as_str(), actor_id, response, now, approval_id, workspace_id])?;
        if changed == 0 {
            return Err(StoreError::Conflict {
                message: "approval is no longer pending".into(),
                revision: None,
            });
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "approval",
            approval_id,
            actor_id,
            "approval.resolved",
            json!({"status": status, "response": response}),
            None,
        )?;
        transaction.commit()?;
        Ok(json!({"id": approval_id, "status": status, "response": response}))
    }

    #[cfg(test)]
    pub fn start_run(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        agent_id: &str,
        input: Value,
        actor_id: &str,
    ) -> StoreResult<Run> {
        self.start_run_with_limits(workspace_id, task_id, agent_id, input, actor_id, None, None)?
            .ok_or_else(|| StoreError::Conflict {
                message: "run budget limit reached".into(),
                revision: None,
            })
    }

    pub fn start_run_with_limits(
        &mut self,
        workspace_id: &str,
        task_id: &str,
        agent_id: &str,
        input: Value,
        actor_id: &str,
        request_limit: Option<f64>,
        concurrency_limit: Option<f64>,
    ) -> StoreResult<Option<Run>> {
        self.require_workspace(workspace_id)?;
        if input.to_string().len() > super::protocol::MAX_STRING_BYTES {
            return Err(StoreError::Invalid("run input is too large".into()));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let task = task_from_row(&transaction, task_id)?;
        if task.workspace_id != workspace_id {
            return Err(StoreError::NotFound("task not found in workspace".into()));
        }
        if !matches!(
            task.status,
            TaskStatus::Planning | TaskStatus::Collaborating
        ) {
            return Err(StoreError::Invalid(format!(
                "cannot start a run while task is {}",
                task.status
            )));
        }
        if agent_id != "system"
            && !agent_available_in_transaction(&transaction, workspace_id, agent_id, task_id)?
        {
            return Err(StoreError::NotFound("agent not available in task".into()));
        }
        let active_runs: f64 = transaction.query_row(
            "SELECT COUNT(*) FROM runs WHERE workspace_id=?1 AND status IN ('queued','running','waiting','blocked')",
            [workspace_id],
            |row| row.get::<_, i64>(0).map(|value| value as f64),
        )?;
        let request_count: f64 = transaction.query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM usage WHERE workspace_id=?1 AND metric='request_count'",
            [workspace_id],
            |row| row.get(0),
        )?;
        let has_concurrency_grant = budget_grant_available_tx(
            &transaction,
            workspace_id,
            task_id,
            agent_id,
            "concurrency",
        )?;
        let has_request_grant = budget_grant_available_tx(
            &transaction,
            workspace_id,
            task_id,
            agent_id,
            "request_count",
        )?;
        if (!has_concurrency_grant && concurrency_limit.is_some_and(|limit| active_runs >= limit))
            || (!has_request_grant
                && request_limit.is_some_and(|limit| request_count + 1.0 > limit))
        {
            return Ok(None);
        }
        let run = Run {
            id: new_id("run"),
            workspace_id: workspace_id.into(),
            task_id: task_id.into(),
            agent_id: agent_id.into(),
            status: RunStatus::Queued,
            input_json: input,
            output_json: json!({}),
            attempt: 1,
            started_at: None,
            finished_at: None,
            created_at: now_string(),
        };
        transaction.execute("INSERT INTO runs(id, workspace_id, task_id, agent_id, status, input_json, output_json, attempt, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![run.id, run.workspace_id, run.task_id, run.agent_id, run.status.as_str(), run.input_json.to_string(), run.output_json.to_string(), run.attempt, run.created_at])?;
        for metric in ["request_count", "concurrency"] {
            consume_budget_grant_tx(
                &transaction,
                workspace_id,
                task_id,
                agent_id,
                metric,
                Some(&run.id),
            )?;
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "run",
            &run.id,
            actor_id,
            "run.queued",
            json!({"taskId": task_id, "agentId": agent_id}),
            None,
        )?;
        record_usage_tx(
            &transaction,
            &Usage {
                workspace_id: workspace_id.into(),
                task_id: Some(task_id.into()),
                run_id: Some(run.id.clone()),
                metric: "request_count".into(),
                amount: 1.0,
                unit: "request".into(),
                source: "collaboration_core".into(),
                exact: true,
                idempotency_key: Some(format!("run-start:{}", run.id)),
                created_at: run.created_at.clone(),
            },
            actor_id,
        )?;
        transaction.commit()?;
        Ok(Some(run))
    }

    pub fn transition_run(
        &mut self,
        workspace_id: &str,
        run_id: &str,
        status: RunStatus,
        output: Option<Value>,
        actor_id: &str,
        reason: Option<&str>,
    ) -> StoreResult<Value> {
        if let Some(output) = &output {
            if output.to_string().len() > super::protocol::MAX_STRING_BYTES {
                return Err(StoreError::Invalid(
                    "run output exceeds the configured size limit".into(),
                ));
            }
        }
        if reason.is_some_and(|value| value.len() > 1024) || actor_id.len() > 128 {
            return Err(StoreError::Invalid(
                "run transition metadata exceeds the configured size limit".into(),
            ));
        }
        let now = now_string();
        let terminal = matches!(
            status,
            RunStatus::Completed
                | RunStatus::Failed
                | RunStatus::Cancelled
                | RunStatus::Interrupted
        );
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let current: Option<(String, Option<String>)> = transaction
            .query_row(
                "SELECT status, started_at FROM runs WHERE id=?1 AND workspace_id=?2",
                params![run_id, workspace_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((current_status, started_at)) = current else {
            return Err(StoreError::NotFound("run not found".into()));
        };
        let allowed = match current_status.as_str() {
            "queued" => matches!(
                status,
                RunStatus::Running
                    | RunStatus::Waiting
                    | RunStatus::Blocked
                    | RunStatus::Cancelled
                    | RunStatus::Failed
                    | RunStatus::Interrupted
            ),
            "running" => matches!(
                status,
                RunStatus::Waiting
                    | RunStatus::Blocked
                    | RunStatus::Completed
                    | RunStatus::Failed
                    | RunStatus::Cancelled
                    | RunStatus::Interrupted
            ),
            "waiting" | "blocked" => matches!(
                status,
                RunStatus::Running
                    | RunStatus::Waiting
                    | RunStatus::Blocked
                    | RunStatus::Failed
                    | RunStatus::Cancelled
                    | RunStatus::Interrupted
            ),
            _ => false,
        };
        if !allowed {
            return Err(StoreError::Invalid(format!(
                "cannot move run from {current_status} to {status}"
            )));
        }
        let expected_status = current_status;
        if let Some(output) = &output {
            let changed = transaction.execute("UPDATE runs SET status=?1, output_json=?2, started_at=COALESCE(started_at, ?3), finished_at=CASE WHEN ?4 THEN ?3 ELSE finished_at END WHERE id=?5 AND workspace_id=?6 AND status=?7", params![status.as_str(), output.to_string(), now, terminal, run_id, workspace_id, expected_status])?;
            if changed == 0 {
                return Err(StoreError::Conflict {
                    message: "run status changed since it was read".into(),
                    revision: None,
                });
            }
        } else {
            let changed = transaction.execute("UPDATE runs SET status=?1, started_at=COALESCE(started_at, ?2), finished_at=CASE WHEN ?3 THEN ?2 ELSE finished_at END WHERE id=?4 AND workspace_id=?5 AND status=?6", params![status.as_str(), now, terminal, run_id, workspace_id, expected_status])?;
            if changed == 0 {
                return Err(StoreError::Conflict {
                    message: "run status changed since it was read".into(),
                    revision: None,
                });
            }
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "run",
            run_id,
            actor_id,
            "run.transitioned",
            json!({"status": status, "output": output}),
            reason,
        )?;
        if terminal {
            if let Some(started_at) = started_at {
                let started_seconds = started_at
                    .strip_suffix('Z')
                    .and_then(|value| value.parse::<u64>().ok());
                let now_seconds = now
                    .strip_suffix('Z')
                    .and_then(|value| value.parse::<u64>().ok());
                if let (Some(started), Some(finished)) = (started_seconds, now_seconds) {
                    let task_id: String = transaction.query_row(
                        "SELECT task_id FROM runs WHERE id=?1 AND workspace_id=?2",
                        params![run_id, workspace_id],
                        |row| row.get(0),
                    )?;
                    let recorded_runtime: f64 = transaction.query_row(
                        "SELECT COALESCE(SUM(amount), 0) FROM usage WHERE workspace_id=?1 AND run_id=?2 AND metric='runtime_seconds'",
                        params![workspace_id, run_id],
                        |row| row.get(0),
                    )?;
                    let remaining_runtime =
                        (finished.saturating_sub(started) as f64 - recorded_runtime).max(0.0);
                    if remaining_runtime > 0.0 {
                        record_usage_tx(
                            &transaction,
                            &Usage {
                                workspace_id: workspace_id.into(),
                                task_id: Some(task_id),
                                run_id: Some(run_id.into()),
                                metric: "runtime_seconds".into(),
                                amount: remaining_runtime,
                                unit: "second".into(),
                                source: "collaboration_core".into(),
                                exact: true,
                                idempotency_key: Some(format!("run-finish:{run_id}")),
                                created_at: now.clone(),
                            },
                            actor_id,
                        )?;
                    }
                }
            }
        }
        transaction.commit()?;
        Ok(json!({"id": run_id, "status": status, "output": output}))
    }

    pub fn attach_run_session(
        &mut self,
        workspace_id: &str,
        run_id: &str,
        thread_id: &str,
        actor_id: &str,
    ) -> StoreResult<Value> {
        self.require_workspace(workspace_id)?;
        if thread_id.trim().is_empty() || thread_id.len() > 128 || actor_id.len() > 128 {
            return Err(StoreError::Invalid(
                "run session metadata exceeds the configured size limit".into(),
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let record: Option<(String, String, String, String)> = transaction
            .query_row(
                "SELECT task_id, agent_id, status, input_json FROM runs WHERE id=?1 AND workspace_id=?2",
                params![run_id, workspace_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((task_id, agent_id, status, input_json)) = record else {
            return Err(StoreError::NotFound("run not found".into()));
        };
        if status != RunStatus::Running.as_str() {
            return Err(StoreError::Conflict {
                message: "session can only be attached to a running Agent run".into(),
                revision: None,
            });
        }
        if actor_id != agent_id && actor_id != "user" && actor_id != "system" {
            return Err(StoreError::Invalid(
                "only the run's Agent can attach its session".into(),
            ));
        }
        let mut input = serde_json::from_str::<Value>(&input_json).unwrap_or_else(|_| json!({}));
        if !input.is_object() {
            input = json!({});
        }
        if input["sessionThreadId"].as_str() == Some(thread_id) {
            return Ok(json!({"id": run_id, "sessionThreadId": thread_id}));
        }
        input["sessionThreadId"] = json!(thread_id);
        transaction.execute(
            "UPDATE runs SET input_json=?1 WHERE id=?2 AND workspace_id=?3 AND status='running'",
            params![input.to_string(), run_id, workspace_id],
        )?;
        append_event_tx(
            &transaction,
            workspace_id,
            "run",
            run_id,
            actor_id,
            "run.session_attached",
            json!({"taskId": task_id, "agentId": agent_id, "sessionThreadId": thread_id}),
            None,
        )?;
        transaction.commit()?;
        Ok(json!({"id": run_id, "sessionThreadId": thread_id}))
    }

    pub fn list_runs(
        &self,
        workspace_id: &str,
        task_id: Option<&str>,
        status: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> StoreResult<Vec<Value>> {
        self.require_workspace(workspace_id)?;
        let limit = limit.min(5000) as i64;
        let offset = offset.min(10_000_000) as i64;
        let mut statement = self.connection.prepare(
            "SELECT id, task_id, agent_id, status, input_json, output_json, attempt, started_at, finished_at, created_at
             FROM runs
             WHERE workspace_id=?1
               AND (?2 IS NULL OR task_id=?2)
               AND (?3 IS NULL OR status=?3)
             ORDER BY created_at, id LIMIT ?4 OFFSET ?5",
        )?;
        let rows = statement.query_map(
            params![workspace_id, task_id, status, limit, offset],
            run_value,
        )?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn run_record(&self, workspace_id: &str, run_id: &str) -> StoreResult<Value> {
        self.require_workspace(workspace_id)?;
        self.connection
            .query_row(
                "SELECT id, task_id, agent_id, status, input_json, output_json, attempt, started_at, finished_at, created_at FROM runs WHERE workspace_id=?1 AND id=?2",
                params![workspace_id, run_id],
                run_value,
            )
            .optional()?
            .ok_or_else(|| StoreError::NotFound("run not found".into()))
    }

    pub fn retry_run_with_limits(
        &mut self,
        workspace_id: &str,
        run_id: &str,
        actor_id: &str,
        reason: Option<&str>,
        request_limit: Option<f64>,
        concurrency_limit: Option<f64>,
    ) -> StoreResult<Option<Value>> {
        self.require_workspace(workspace_id)?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let row: Option<(i64, String, String, String)> = transaction
            .query_row(
                "SELECT attempt, status, task_id, agent_id FROM runs WHERE id=?1 AND workspace_id=?2",
                params![run_id, workspace_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((attempt, status, task_id, agent_id)) = row else {
            return Err(StoreError::NotFound("run not found".into()));
        };
        let task_status: String = transaction.query_row(
            "SELECT status FROM tasks WHERE id=?1 AND workspace_id=?2",
            params![task_id, workspace_id],
            |row| row.get(0),
        )?;
        if task_status == TaskStatus::Cancelled.as_str() {
            return Err(StoreError::Invalid(
                "cannot retry a run for a cancelled task".into(),
            ));
        }
        if !matches!(status.as_str(), "failed" | "interrupted") {
            return Err(StoreError::Invalid(
                "only failed or interrupted runs can be retried".into(),
            ));
        }
        let active_runs: f64 = transaction.query_row(
            "SELECT COUNT(*) FROM runs WHERE workspace_id=?1 AND status IN ('queued','running','waiting','blocked')",
            [workspace_id],
            |row| row.get::<_, i64>(0).map(|value| value as f64),
        )?;
        let request_count: f64 = transaction.query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM usage WHERE workspace_id=?1 AND metric='request_count'",
            [workspace_id],
            |row| row.get(0),
        )?;
        let has_concurrency_grant = budget_grant_available_tx(
            &transaction,
            workspace_id,
            &task_id,
            &agent_id,
            "concurrency",
        )?;
        let has_request_grant = budget_grant_available_tx(
            &transaction,
            workspace_id,
            &task_id,
            &agent_id,
            "request_count",
        )?;
        if (!has_concurrency_grant && concurrency_limit.is_some_and(|limit| active_runs >= limit))
            || (!has_request_grant
                && request_limit.is_some_and(|limit| request_count + 1.0 > limit))
        {
            return Ok(None);
        }
        let next_attempt = attempt + 1;
        transaction.execute(
            "UPDATE runs SET status='queued', attempt=?1, started_at=NULL, finished_at=NULL, output_json='{}' WHERE id=?2 AND workspace_id=?3",
            params![next_attempt, run_id, workspace_id],
        )?;
        for metric in ["request_count", "concurrency"] {
            consume_budget_grant_tx(
                &transaction,
                workspace_id,
                &task_id,
                &agent_id,
                metric,
                Some(run_id),
            )?;
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "run",
            run_id,
            actor_id,
            "run.retried",
            json!({"attempt": next_attempt}),
            reason,
        )?;
        record_usage_tx(
            &transaction,
            &Usage {
                workspace_id: workspace_id.into(),
                task_id: Some(task_id),
                run_id: Some(run_id.into()),
                metric: "request_count".into(),
                amount: 1.0,
                unit: "request".into(),
                source: "collaboration_core".into(),
                exact: true,
                idempotency_key: Some(format!("run-start:{run_id}:{next_attempt}")),
                created_at: now_string(),
            },
            actor_id,
        )?;
        transaction.commit()?;
        Ok(Some(
            json!({"id": run_id, "status": "queued", "attempt": next_attempt}),
        ))
    }

    pub fn propose_memory(
        &mut self,
        workspace_id: &str,
        proposer_id: &str,
        content: &str,
        scope: &str,
        source: Value,
    ) -> StoreResult<MemoryProposal> {
        if content.trim().is_empty() {
            return Err(StoreError::Invalid("memory content cannot be empty".into()));
        }
        if content.len() > super::protocol::MAX_STRING_BYTES
            || scope.len() > 128
            || source.to_string().len() > super::protocol::MAX_STRING_BYTES
        {
            return Err(StoreError::Invalid(
                "memory proposal exceeds the configured size limit".into(),
            ));
        }
        let proposal = MemoryProposal {
            id: new_id("memory"),
            workspace_id: workspace_id.into(),
            proposer_id: proposer_id.into(),
            content: content.into(),
            scope: scope.into(),
            status: "proposed".into(),
            source_json: source,
            created_at: now_string(),
            resolved_at: None,
        };
        self.require_workspace(workspace_id)?;
        let transaction = self.connection.transaction()?;
        transaction.execute("INSERT INTO memory_proposals(id, workspace_id, proposer_id, content, scope, status, source_json, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)", params![proposal.id, proposal.workspace_id, proposal.proposer_id, proposal.content, proposal.scope, proposal.status, proposal.source_json.to_string(), proposal.created_at])?;
        append_event_tx(
            &transaction,
            workspace_id,
            "memory",
            &proposal.id,
            proposer_id,
            "memory.proposed",
            json!({"content": content, "scope": scope}),
            None,
        )?;
        transaction.commit()?;
        Ok(proposal)
    }

    pub fn resolve_memory(
        &mut self,
        workspace_id: &str,
        proposal_id: &str,
        status: &str,
        actor_id: &str,
    ) -> StoreResult<Value> {
        if !["accepted", "rejected", "revoked", "expired"].contains(&status) {
            return Err(StoreError::Invalid("invalid memory status".into()));
        }
        if actor_id != "user" {
            let reviewer: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1 AND workspace_id=?2 AND (lower(role) LIKE '%review%' OR role LIKE '%评审%' OR role LIKE '%审核%'))",
                params![actor_id, workspace_id],
                |row| row.get(0),
            )?;
            if !reviewer {
                return Err(StoreError::Invalid(
                    "only the user or an authorized review agent can resolve project memory".into(),
                ));
            }
        }
        let now = now_string();
        let transaction = self.connection.transaction()?;
        let proposal: Option<(String, String, String)> = transaction
            .query_row(
                "SELECT content, scope, source_json FROM memory_proposals WHERE id=?1 AND workspace_id=?2",
                params![proposal_id, workspace_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((content, scope, source_json)) = proposal else {
            return Err(StoreError::NotFound("memory proposal not found".into()));
        };
        let changed = transaction.execute(
            "UPDATE memory_proposals SET status=?1, resolved_at=?2 WHERE id=?3 AND workspace_id=?4",
            params![status, now, proposal_id, workspace_id],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound("memory proposal not found".into()));
        }
        if status == "accepted" {
            transaction.execute(
                "INSERT INTO project_memories(id, workspace_id, proposal_id, content, scope, source_json, status, created_at, updated_at) VALUES(?1,?2,?3,?4,?5,?6,'active',?7,?7) ON CONFLICT(proposal_id) DO UPDATE SET content=excluded.content, scope=excluded.scope, source_json=excluded.source_json, status='active', updated_at=excluded.updated_at",
                params![new_id("memory-record"), workspace_id, proposal_id, content, scope, source_json, now],
            )?;
        } else {
            transaction.execute(
                "UPDATE project_memories SET status=?1, updated_at=?2 WHERE proposal_id=?3 AND workspace_id=?4",
                params![status, now, proposal_id, workspace_id],
            )?;
        }
        append_event_tx(
            &transaction,
            workspace_id,
            "memory",
            proposal_id,
            actor_id,
            "memory.resolved",
            json!({"status": status}),
            None,
        )?;
        transaction.commit()?;
        Ok(json!({"id": proposal_id, "status": status}))
    }

    pub fn list_memories(
        &self,
        workspace_id: &str,
        status: Option<&str>,
    ) -> StoreResult<Vec<Value>> {
        let mut statement = if status.is_some() {
            self.connection.prepare("SELECT id, proposer_id, content, scope, status, source_json, created_at, resolved_at FROM memory_proposals WHERE workspace_id=?1 AND status=?2 ORDER BY created_at, id")?
        } else {
            self.connection.prepare("SELECT id, proposer_id, content, scope, status, source_json, created_at, resolved_at FROM memory_proposals WHERE workspace_id=?1 ORDER BY created_at, id")?
        };
        let rows = if let Some(status) = status {
            statement.query_map(params![workspace_id, status], memory_value)?
        } else {
            statement.query_map([workspace_id], memory_value)?
        };
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn accepted_memories(
        &self,
        workspace_id: &str,
        include_inactive: bool,
    ) -> StoreResult<Vec<Value>> {
        self.require_workspace(workspace_id)?;
        let sql = if include_inactive {
            "SELECT id, proposal_id, content, scope, source_json, status, valid_until, created_at, updated_at FROM project_memories WHERE workspace_id=?1 ORDER BY updated_at DESC, id"
        } else {
            "SELECT id, proposal_id, content, scope, source_json, status, valid_until, created_at, updated_at FROM project_memories WHERE workspace_id=?1 AND status='active' AND (valid_until IS NULL OR valid_until > ?2) ORDER BY updated_at DESC, id"
        };
        let mut statement = self.connection.prepare(sql)?;
        let rows = if include_inactive {
            statement.query_map([workspace_id], long_term_memory_value)?
        } else {
            statement.query_map(params![workspace_id, now_string()], long_term_memory_value)?
        };
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn reference_memory(
        &mut self,
        workspace_id: &str,
        memory_id: &str,
        task_id: Option<&str>,
        artifact_id: Option<&str>,
        actor_id: &str,
    ) -> StoreResult<Value> {
        if task_id.is_none() && artifact_id.is_none() {
            return Err(StoreError::Invalid(
                "memory reference needs a task or artifact".into(),
            ));
        }
        if let Some(task_id) = task_id {
            self.require_task_in_workspace(task_id, workspace_id)?;
        }
        if let Some(artifact_id) = artifact_id {
            let exists: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM artifacts WHERE id=?1 AND workspace_id=?2)",
                params![artifact_id, workspace_id],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(StoreError::NotFound(
                    "artifact not found in workspace".into(),
                ));
            }
        }
        let memory = self.connection.query_row(
            "SELECT id FROM project_memories WHERE id=?1 AND workspace_id=?2 AND status='active'",
            params![memory_id, workspace_id], |row| row.get::<_, String>(0)).optional()?
            .ok_or_else(|| StoreError::NotFound("active project memory not found".into()))?;
        let id = new_id("memory-reference");
        let now = now_string();
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "INSERT INTO memory_references(id, workspace_id, memory_id, task_id, artifact_id, actor_id, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
            params![id, workspace_id, memory, task_id, artifact_id, actor_id, now])?;
        append_event_tx(
            &transaction,
            workspace_id,
            "memory",
            memory_id,
            actor_id,
            "memory.referenced",
            json!({"taskId": task_id, "artifactId": artifact_id}),
            None,
        )?;
        transaction.commit()?;
        Ok(json!({"id": id, "memoryId": memory_id, "taskId": task_id, "artifactId": artifact_id}))
    }

    pub fn revoke_memory(
        &mut self,
        workspace_id: &str,
        memory_id: &str,
        actor_id: &str,
    ) -> StoreResult<Value> {
        let transaction = self.connection.transaction()?;
        let changed = transaction.execute(
            "UPDATE project_memories SET status='revoked', updated_at=?1 WHERE id=?2 AND workspace_id=?3",
            params![now_string(), memory_id, workspace_id])?;
        if changed == 0 {
            return Err(StoreError::NotFound("project memory not found".into()));
        }
        let proposal_id: String = transaction.query_row(
            "SELECT proposal_id FROM project_memories WHERE id=?1",
            [memory_id],
            |row| row.get(0),
        )?;
        transaction.execute(
            "UPDATE memory_proposals SET status='revoked', resolved_at=?1 WHERE id=?2 AND workspace_id=?3",
            params![now_string(), proposal_id, workspace_id])?;
        append_event_tx(
            &transaction,
            workspace_id,
            "memory",
            memory_id,
            actor_id,
            "memory.revoked",
            json!({"proposalId": proposal_id}),
            None,
        )?;
        transaction.commit()?;
        Ok(json!({"id": memory_id, "status": "revoked"}))
    }

    pub fn record_usage(&mut self, usage: Usage, actor_id: &str) -> StoreResult<()> {
        self.require_workspace(&usage.workspace_id)?;
        if !usage.amount.is_finite() || usage.amount < 0.0 {
            return Err(StoreError::Invalid(
                "usage amount must be finite and non-negative".into(),
            ));
        }
        if usage.metric.len() > 128 || usage.unit.len() > 64 || usage.source.len() > 128 {
            return Err(StoreError::Invalid(
                "usage dimensions exceed the configured size limit".into(),
            ));
        }
        if let Some(task_id) = usage.task_id.as_deref() {
            self.require_task_in_workspace(task_id, &usage.workspace_id)?;
        }
        if let Some(run_id) = usage.run_id.as_deref() {
            let belongs_to_workspace: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND workspace_id=?2)",
                params![run_id, usage.workspace_id],
                |row| row.get(0),
            )?;
            if !belongs_to_workspace {
                return Err(StoreError::NotFound("run not found in workspace".into()));
            }
        }
        if usage.metric == "model_cost"
            && matches!(
                usage.source.as_str(),
                "collaboration_core" | "model_token_pricing_estimate"
            )
        {
            let existing: Option<(f64, String)> = self.connection.query_row(
                "SELECT amount, source FROM usage WHERE workspace_id=?1 AND run_id IS ?2 AND metric='model_cost' ORDER BY created_at DESC, rowid DESC LIMIT 1",
                params![usage.workspace_id, usage.run_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?;
            let permitted = existing.is_none_or(|(_, source)| {
                usage.source != "model_token_pricing_estimate"
                    || source != "model_token_pricing_estimate"
            });
            if !permitted {
                return Ok(());
            }
        }
        if let Some(key) = usage.idempotency_key.as_deref() {
            if key.trim().is_empty() || key.len() > 256 {
                return Err(StoreError::Invalid(
                    "usage idempotency key must be 1..256 bytes".into(),
                ));
            }
            let exists: bool = self.connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM usage WHERE workspace_id=?1 AND idempotency_key=?2)",
                params![usage.workspace_id, key],
                |row| row.get(0),
            )?;
            if exists {
                return Ok(());
            }
        }
        let transaction = self.connection.transaction()?;
        record_usage_tx(&transaction, &usage, actor_id)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn record_usage_total(&mut self, mut usage: Usage, actor_id: &str) -> StoreResult<()> {
        let run_id = usage
            .run_id
            .as_deref()
            .ok_or_else(|| StoreError::Invalid("total usage requires a runId".into()))?;
        let current: f64 = self.connection.query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM usage WHERE workspace_id=?1 AND run_id=?2 AND metric=?3",
            params![usage.workspace_id, run_id, usage.metric],
            |row| row.get(0),
        )?;
        usage.amount = (usage.amount - current).max(0.0);
        if usage.amount > 0.0 {
            usage.idempotency_key = None;
            self.record_usage(usage, actor_id)?;
        }
        Ok(())
    }

    pub fn authorize_budget_usage(
        &mut self,
        usage: Usage,
        limit: Option<f64>,
        agent_id: &str,
        actor_id: &str,
    ) -> StoreResult<(bool, f64)> {
        self.require_workspace(&usage.workspace_id)?;
        if !matches!(
            usage.metric.as_str(),
            "tool_calls" | "model_cost" | "runtime_seconds"
        ) || !usage.amount.is_finite()
            || usage.amount <= 0.0
            || limit.is_some_and(|value| !value.is_finite() || value < 0.0)
            || actor_id.len() > 128
        {
            return Err(StoreError::Invalid("invalid budget usage".into()));
        }
        let task_id = usage
            .task_id
            .as_deref()
            .ok_or_else(|| StoreError::Invalid("active budget usage requires a taskId".into()))?;
        let run_id = usage
            .run_id
            .as_deref()
            .ok_or_else(|| StoreError::Invalid("active budget usage requires a runId".into()))?;
        let idempotency_key = usage
            .idempotency_key
            .as_deref()
            .filter(|key| !key.trim().is_empty() && key.len() <= 256)
            .ok_or_else(|| {
                StoreError::Invalid("active budget usage requires an idempotency key".into())
            })?;
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let run_status: Option<String> = transaction
            .query_row(
                "SELECT status FROM runs WHERE id=?1 AND workspace_id=?2 AND task_id=?3 AND agent_id=?4",
                params![run_id, usage.workspace_id, task_id, agent_id],
                |row| row.get(0),
            )
            .optional()?;
        match run_status.as_deref() {
            Some("running") => {}
            Some(_) => {
                return Err(StoreError::Conflict {
                    message: "budget usage can only be authorized for a running Agent run".into(),
                    revision: None,
                });
            }
            None => {
                return Err(StoreError::NotFound(
                    "run not found in agent task scope".into(),
                ));
            }
        }
        let existing: Option<(String, String, Option<String>, f64)> = transaction
            .query_row(
                "SELECT metric, run_id, task_id, amount FROM usage WHERE workspace_id=?1 AND idempotency_key=?2",
                params![usage.workspace_id, idempotency_key],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        if let Some((metric, existing_run_id, existing_task_id, amount)) = existing {
            if metric != usage.metric
                || existing_run_id != run_id
                || existing_task_id.as_deref() != Some(task_id)
                || (amount - usage.amount).abs() > f64::EPSILON
            {
                return Err(StoreError::Conflict {
                    message: "budget usage idempotency key was reused with different values".into(),
                    revision: None,
                });
            }
            let current: f64 = transaction.query_row(
                "SELECT COALESCE(SUM(amount), 0) FROM usage WHERE workspace_id=?1 AND metric=?2",
                params![usage.workspace_id, usage.metric],
                |row| row.get(0),
            )?;
            return Ok((true, current));
        }
        let current: f64 = transaction.query_row(
            "SELECT COALESCE(SUM(amount), 0) FROM usage WHERE workspace_id=?1 AND metric=?2",
            params![usage.workspace_id, usage.metric],
            |row| row.get(0),
        )?;
        let projected = current + usage.amount;
        if limit.is_some_and(|limit| projected > limit) {
            let granted = if let Some(task_id) = usage.task_id.as_deref() {
                consume_budget_grant_tx(
                    &transaction,
                    &usage.workspace_id,
                    task_id,
                    agent_id,
                    &usage.metric,
                    usage.run_id.as_deref(),
                )?
            } else {
                false
            };
            if !granted {
                return Ok((false, current));
            }
        }
        record_usage_tx(&transaction, &usage, actor_id)?;
        transaction.commit()?;
        Ok((true, projected))
    }

    pub fn active_run_count(
        &self,
        workspace_id: &str,
        task_id: Option<&str>,
        agent_id: Option<&str>,
    ) -> StoreResult<i64> {
        self.require_workspace(workspace_id)?;
        let count: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM runs WHERE workspace_id=?1 AND status IN ('queued','running','waiting','blocked') AND (?2 IS NULL OR task_id=?2) AND (?3 IS NULL OR agent_id=?3)",
            params![workspace_id, task_id, agent_id],
            |row| row.get(0),
        )?;
        Ok(count)
    }

    pub fn active_runs(&self, workspace_id: &str, limit: usize) -> StoreResult<Vec<Value>> {
        self.require_workspace(workspace_id)?;
        let mut statement = self.connection.prepare(
            "SELECT id, task_id, agent_id, status, input_json, output_json, attempt, started_at, finished_at, created_at
             FROM runs WHERE workspace_id=?1 AND status IN ('queued','running','waiting','blocked')
             ORDER BY created_at, id LIMIT ?2",
        )?;
        let rows = statement.query_map(params![workspace_id, limit.min(1000) as i64], run_value)?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn unfinished_child_count(&self, task_id: &str) -> StoreResult<i64> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*) FROM tasks WHERE parent_id=?1 AND status!='completed'",
            [task_id],
            |row| row.get(0),
        )?)
    }

    pub fn unfinished_message_count(&self, workspace_id: &str, task_id: &str) -> StoreResult<i64> {
        Ok(self.connection.query_row(
            "SELECT COUNT(*) FROM messages message
             WHERE message.workspace_id=?1 AND message.task_id=?2
               AND ((message.recipient_id IS NOT NULL AND message.status IN ('open', 'in_progress')
                     AND EXISTS(SELECT 1 FROM agents recipient
                                WHERE recipient.workspace_id=message.workspace_id
                                  AND recipient.id=message.recipient_id))
                    OR EXISTS(SELECT 1 FROM message_mentions mention
                              WHERE mention.message_id=message.id
                                AND mention.status IN ('open', 'in_progress'))) ",
            params![workspace_id, task_id],
            |row| row.get(0),
        )?)
    }

    pub fn usage_summary(&self, workspace_id: &str) -> StoreResult<Vec<Value>> {
        let mut statement = self.connection.prepare("SELECT metric, SUM(amount), unit, SUM(CASE WHEN exact=1 THEN 1 ELSE 0 END), COUNT(*) FROM usage WHERE workspace_id=?1 GROUP BY metric, unit ORDER BY metric")?;
        let rows = statement.query_map([workspace_id], |row| Ok(json!({"metric": row.get::<_, String>(0)?, "amount": row.get::<_, f64>(1)?, "unit": row.get::<_, String>(2)?, "exactSamples": row.get::<_, i64>(3)?, "samples": row.get::<_, i64>(4)?})))?;
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn list_events(
        &self,
        workspace_id: &str,
        after_revision: i64,
        limit: usize,
        object_id: Option<&str>,
    ) -> StoreResult<Vec<Event>> {
        let limit = limit.min(5000) as i64;
        let mut statement = if object_id.is_some() {
            self.connection.prepare("SELECT id, object_type, object_id, actor_kind, actor_id, event_type, payload, reason, revision, created_at FROM events WHERE workspace_id=?1 AND revision>?2 AND object_id=?3 ORDER BY revision, id LIMIT ?4")?
        } else {
            self.connection.prepare("SELECT id, object_type, object_id, actor_kind, actor_id, event_type, payload, reason, revision, created_at FROM events WHERE workspace_id=?1 AND revision>?2 ORDER BY revision, id LIMIT ?3")?
        };
        let rows = if let Some(object_id) = object_id {
            statement.query_map(
                params![workspace_id, after_revision, object_id, limit],
                event_from_row,
            )?
        } else {
            statement.query_map(params![workspace_id, after_revision, limit], event_from_row)?
        };
        rows.map(|row| Ok(row?)).collect()
    }

    pub fn request_response(&self, request_id: &str) -> StoreResult<Option<String>> {
        Ok(self
            .connection
            .query_row(
                "SELECT response_json FROM request_log WHERE request_id=?1",
                [request_id],
                |row| row.get(0),
            )
            .optional()?)
    }
    pub fn save_request_response(
        &mut self,
        request_id: &str,
        response_json: &str,
    ) -> StoreResult<()> {
        if request_id.is_empty()
            || request_id.len() > 128
            || response_json.len() > super::protocol::MAX_RESPONSE_BYTES
        {
            return Err(StoreError::Invalid(
                "request response exceeds the configured size limit".into(),
            ));
        }
        self.connection.execute("INSERT OR REPLACE INTO request_log(request_id,response_json,created_at) VALUES(?1,?2,?3)", params![request_id, response_json, now_string()])?;
        Ok(())
    }

    pub fn require_workspace(&self, id: &str) -> StoreResult<()> {
        if self
            .connection
            .query_row("SELECT 1 FROM workspaces WHERE id=?1", [id], |_| Ok(()))
            .optional()?
            .is_some()
        {
            Ok(())
        } else {
            Err(StoreError::NotFound(format!("workspace {id} not found")))
        }
    }
    pub fn require_task_in_workspace(&self, id: &str, workspace_id: &str) -> StoreResult<()> {
        if self
            .connection
            .query_row(
                "SELECT 1 FROM tasks WHERE id=?1 AND workspace_id=?2",
                params![id, workspace_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some()
        {
            Ok(())
        } else {
            Err(StoreError::NotFound(format!(
                "task {id} not found in workspace"
            )))
        }
    }

    pub fn consume_external_nonce(
        &mut self,
        workspace_id: &str,
        source: &str,
        nonce: &str,
        request_id: &str,
    ) -> StoreResult<()> {
        self.require_workspace(workspace_id)?;
        if nonce.trim().is_empty()
            || nonce.len() > 256
            || source.trim().is_empty()
            || source.len() > 128
        {
            return Err(StoreError::Invalid(
                "external source or nonce is invalid".into(),
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let inserted = transaction.execute(
            "INSERT OR IGNORE INTO external_nonces(nonce, workspace_id, source, request_id, received_at) VALUES(?1,?2,?3,?4,?5)",
            params![nonce, workspace_id, source, request_id, now_string()],
        )?;
        if inserted == 0 {
            return Err(StoreError::Conflict {
                message: "external nonce has already been used".into(),
                revision: None,
            });
        }
        transaction.commit()?;
        Ok(())
    }

    fn dependency_reaches(&self, start: &str, target: &str) -> StoreResult<bool> {
        let mut pending = vec![start.to_owned()];
        let mut visited = std::collections::HashSet::new();
        while let Some(node) = pending.pop() {
            if node == target {
                return Ok(true);
            }
            if !visited.insert(node.clone()) {
                continue;
            }
            let mut statement = self.connection.prepare("SELECT to_task_id FROM task_relations WHERE from_task_id=?1 AND relation_type='depends_on'")?;
            let children = statement.query_map([node], |row| row.get::<_, String>(0))?;
            pending.extend(children.collect::<Result<Vec<_>, _>>()?);
        }
        Ok(false)
    }
}

fn budget_grant_available_tx(
    transaction: &Transaction<'_>,
    workspace_id: &str,
    task_id: &str,
    agent_id: &str,
    metric: &str,
) -> StoreResult<bool> {
    transaction
        .query_row(
            "SELECT EXISTS(
               SELECT 1 FROM budget_authorizations authorization
               JOIN approvals approval ON approval.id=authorization.approval_id
               WHERE authorization.workspace_id=?1 AND authorization.task_id=?2
                 AND authorization.agent_id=?3 AND authorization.metric=?4
                 AND authorization.consumed_at IS NULL AND approval.status='approved'
             )",
            params![workspace_id, task_id, agent_id, metric],
            |row| row.get(0),
        )
        .map_err(StoreError::Sql)
}

fn consume_budget_grant_tx(
    transaction: &Transaction<'_>,
    workspace_id: &str,
    task_id: &str,
    agent_id: &str,
    metric: &str,
    run_id: Option<&str>,
) -> StoreResult<bool> {
    let approval_id: Option<String> = transaction
        .query_row(
            "SELECT authorization.approval_id
             FROM budget_authorizations authorization
             JOIN approvals approval ON approval.id=authorization.approval_id
             WHERE authorization.workspace_id=?1 AND authorization.task_id=?2
               AND authorization.agent_id=?3 AND authorization.metric=?4
               AND authorization.consumed_at IS NULL AND approval.status='approved'
             ORDER BY authorization.created_at, authorization.approval_id LIMIT 1",
            params![workspace_id, task_id, agent_id, metric],
            |row| row.get(0),
        )
        .optional()?;
    let Some(approval_id) = approval_id else {
        return Ok(false);
    };
    let changed = transaction.execute(
        "UPDATE budget_authorizations SET consumed_run_id=?1, consumed_at=?2
         WHERE approval_id=?3 AND consumed_at IS NULL",
        params![run_id, now_string(), approval_id],
    )?;
    Ok(changed == 1)
}

fn task_completion_satisfied_tx(transaction: &Transaction<'_>, task: &Task) -> StoreResult<bool> {
    let unfinished_children: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM tasks WHERE parent_id=?1 AND status!='completed')",
        [&task.id],
        |row| row.get(0),
    )?;
    if unfinished_children {
        return Ok(false);
    }
    let pending_messages: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM messages message
         WHERE message.workspace_id=?1 AND message.task_id=?2
           AND ((message.recipient_id IS NOT NULL AND message.status IN ('open', 'in_progress')
                 AND EXISTS(SELECT 1 FROM agents recipient
                            WHERE recipient.workspace_id=message.workspace_id
                              AND recipient.id=message.recipient_id))
                OR EXISTS(SELECT 1 FROM message_mentions mention
                          WHERE mention.message_id=message.id
                            AND mention.status IN ('open', 'in_progress'))))",
        params![task.workspace_id, task.id],
        |row| row.get(0),
    )?;
    if pending_messages {
        return Ok(false);
    }
    if task.kind == TaskKind::Exploration {
        return Ok(true);
    }
    if task.success_conditions.is_empty() || task.required_artifacts.is_empty() {
        return Ok(false);
    }
    for required in &task.required_artifacts {
        let exists: bool = transaction.query_row(
            "SELECT EXISTS(
               SELECT 1 FROM artifacts
               WHERE workspace_id=?1 AND task_id=?2 AND status IN ('accepted','conditionally_accepted')
                 AND (title=?3 OR artifact_type=?3)
             )",
            params![task.workspace_id, task.id, required],
            |row| row.get(0),
        )?;
        if !exists {
            return Ok(false);
        }
    }
    let pending_required: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM artifacts WHERE workspace_id=?1 AND task_id=?2 AND required=1 AND status NOT IN ('accepted','conditionally_accepted'))",
        params![task.workspace_id, task.id],
        |row| row.get(0),
    )?;
    Ok(!pending_required)
}

fn merge_json(target: &mut Value, overlay: &Value) {
    match (target, overlay) {
        (Value::Object(target), Value::Object(overlay)) => {
            for (key, value) in overlay {
                merge_json(target.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
        (target, overlay) => *target = overlay.clone(),
    }
}

fn parse_array(value: String) -> Vec<String> {
    serde_json::from_str(&value).unwrap_or_default()
}
fn none_if_empty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}
// rusqlite's Row/Connection APIs are generic over the statement source.  A
// small trait keeps the conversion code usable for both Connection and
// Transaction without duplicating SQL.
trait TaskQuery {
    fn query_task(&self, id: &str) -> Result<Option<Task>, rusqlite::Error>;
}
impl TaskQuery for Connection {
    fn query_task(&self, id: &str) -> Result<Option<Task>, rusqlite::Error> {
        self.query_row("SELECT id, workspace_id, parent_id, title, objective, kind, status, owner_agent_id, success_conditions, required_artifacts, risk_level, auto_complete_allowed, workspace_mode, worktree_enabled, worktree_path, revision, created_at, updated_at FROM tasks WHERE id=?1", [id], task_row).optional()
    }
}
impl<'a> TaskQuery for Transaction<'a> {
    fn query_task(&self, id: &str) -> Result<Option<Task>, rusqlite::Error> {
        self.query_row("SELECT id, workspace_id, parent_id, title, objective, kind, status, owner_agent_id, success_conditions, required_artifacts, risk_level, auto_complete_allowed, workspace_mode, worktree_enabled, worktree_path, revision, created_at, updated_at FROM tasks WHERE id=?1", [id], task_row).optional()
    }
}
fn agent_available_in_transaction(
    transaction: &Transaction<'_>,
    workspace_id: &str,
    agent_id: &str,
    task_id: &str,
) -> StoreResult<bool> {
    let scope_task_id: Option<Option<String>> = transaction
        .query_row(
            "SELECT scope_task_id FROM agents WHERE id=?1 AND workspace_id=?2",
            params![agent_id, workspace_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(scope_task_id) = scope_task_id else {
        return Ok(false);
    };
    let Some(scope_task_id) = scope_task_id else {
        return Ok(true);
    };
    let mut current = Some(task_id.to_owned());
    let mut visited = std::collections::HashSet::new();
    while let Some(current_id) = current {
        if !visited.insert(current_id.clone()) {
            break;
        }
        if current_id == scope_task_id {
            return Ok(true);
        }
        current = transaction
            .query_row(
                "SELECT parent_id FROM tasks WHERE id=?1 AND workspace_id=?2",
                params![current_id, workspace_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
    }
    Ok(false)
}

fn task_from_row<T: TaskQuery>(source: &T, id: &str) -> StoreResult<Task> {
    source
        .query_task(id)?
        .ok_or_else(|| StoreError::NotFound(format!("task {id} not found")))
}
fn task_row(row: &rusqlite::Row<'_>) -> Result<Task, rusqlite::Error> {
    let kind: String = row.get(5)?;
    let status: String = row.get(6)?;
    Ok(Task {
        id: row.get(0)?,
        workspace_id: row.get(1)?,
        parent_id: row.get(2)?,
        title: row.get(3)?,
        objective: row.get(4)?,
        kind: kind.parse().unwrap_or(TaskKind::Exploration),
        status: status.parse().unwrap_or(TaskStatus::Planning),
        owner_agent_id: row.get(7)?,
        success_conditions: parse_array(row.get(8)?),
        required_artifacts: parse_array(row.get(9)?),
        risk_level: row.get(10)?,
        auto_complete_allowed: row.get::<_, i64>(11)? != 0,
        workspace_mode: row.get(12)?,
        worktree_enabled: row.get::<_, i64>(13)? != 0,
        worktree_path: row.get(14)?,
        revision: row.get(15)?,
        created_at: row.get(16)?,
        updated_at: row.get(17)?,
    })
}

fn append_event_tx(
    transaction: &Transaction<'_>,
    workspace_id: &str,
    object_type: &str,
    object_id: &str,
    actor_id: &str,
    event_type: &str,
    payload: Value,
    reason: Option<&str>,
) -> StoreResult<Event> {
    let current: i64 = transaction
        .query_row(
            "SELECT revision FROM workspaces WHERE id=?1",
            [workspace_id],
            |row| row.get(0),
        )
        .map_err(StoreError::Sql)?;
    let revision = current + 1;
    transaction.execute(
        "UPDATE workspaces SET revision=?1, updated_at=?2 WHERE id=?3",
        params![revision, now_string(), workspace_id],
    )?;
    let event = Event {
        id: new_id("event"),
        workspace_id: workspace_id.into(),
        object_type: object_type.into(),
        object_id: object_id.into(),
        actor_kind: if actor_id == "user" {
            ActorKind::User
        } else if actor_id == "system" {
            ActorKind::System
        } else {
            ActorKind::Agent
        },
        actor_id: actor_id.into(),
        event_type: event_type.into(),
        payload,
        reason: reason.map(ToOwned::to_owned),
        revision,
        created_at: now_string(),
    };
    transaction.execute("INSERT INTO events(id, workspace_id, object_type, object_id, actor_kind, actor_id, event_type, payload, reason, revision, created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)", params![event.id, event.workspace_id, event.object_type, event.object_id, event.actor_kind.as_str(), event.actor_id, event.event_type, event.payload.to_string(), event.reason, event.revision, event.created_at])?;
    Ok(event)
}

fn relation_value(row: &rusqlite::Row<'_>) -> Result<Value, rusqlite::Error> {
    Ok(
        json!({"id": row.get::<_, String>(0)?, "fromTaskId": row.get::<_, String>(1)?, "toTaskId": row.get::<_, String>(2)?, "relationType": row.get::<_, String>(3)?, "createdAt": row.get::<_, String>(4)?}),
    )
}
fn message_value(row: &rusqlite::Row<'_>) -> Result<Value, rusqlite::Error> {
    let mentions: String = row.get(14)?;
    let sequence: i64 = row.get(15)?;
    let mentioned_agent_ids: Vec<&str> = mentions
        .split(',')
        .filter(|value| !value.is_empty())
        .collect();
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "taskId": row.get::<_, String>(1)?,
        "senderId": row.get::<_, String>(2)?,
        "recipientId": row.get::<_, Option<String>>(3)?,
        "messageType": row.get::<_, String>(4)?,
        "status": row.get::<_, String>(5)?,
        "content": row.get::<_, String>(6)?,
        "expectedAction": row.get::<_, Option<String>>(7)?,
        "priority": row.get::<_, String>(8)?,
        "dueAt": row.get::<_, Option<String>>(9)?,
        "evidence": serde_json::from_str::<Value>(&row.get::<_, String>(10)?).unwrap_or(json!({})),
        "createdAt": row.get::<_, String>(11)?,
        "replyToId": row.get::<_, Option<String>>(12)?,
        "sessionThreadId": row.get::<_, Option<String>>(13)?,
        "mentionedAgentIds": mentioned_agent_ids,
        "sequence": sequence
    }))
}
fn artifact_value(row: &rusqlite::Row<'_>) -> Result<Value, rusqlite::Error> {
    Ok(
        json!({"id": row.get::<_, String>(0)?, "taskId": row.get::<_, String>(1)?, "producerId": row.get::<_, String>(2)?, "artifactType": row.get::<_, String>(3)?, "title": row.get::<_, String>(4)?, "status": row.get::<_, String>(5)?, "required": row.get::<_, i64>(6)? != 0, "latestVersion": row.get::<_, i64>(7)?, "createdAt": row.get::<_, String>(8)?}),
    )
}
fn record_usage_tx(
    transaction: &Transaction<'_>,
    usage: &Usage,
    actor_id: &str,
) -> StoreResult<()> {
    let id = new_id("usage");
    transaction.execute(
        "INSERT INTO usage(id, workspace_id, task_id, run_id, metric, amount, unit, source, exact, created_at, idempotency_key) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![
            id,
            usage.workspace_id,
            usage.task_id,
            usage.run_id,
            usage.metric,
            usage.amount,
            usage.unit,
            usage.source,
            usage.exact as i64,
            usage.created_at,
            usage.idempotency_key
        ],
    )?;
    append_event_tx(
        transaction,
        &usage.workspace_id,
        "usage",
        &id,
        actor_id,
        "usage.recorded",
        json!({"metric": usage.metric, "amount": usage.amount, "unit": usage.unit}),
        None,
    )?;
    Ok(())
}
fn approval_value(row: &rusqlite::Row<'_>) -> Result<Value, rusqlite::Error> {
    Ok(
        json!({"id": row.get::<_, String>(0)?, "taskId": row.get::<_, Option<String>>(1)?, "runId": row.get::<_, Option<String>>(2)?, "kind": row.get::<_, String>(3)?, "status": row.get::<_, String>(4)?, "title": row.get::<_, String>(5)?, "detail": row.get::<_, String>(6)?, "requestedBy": row.get::<_, String>(7)?, "resolvedBy": row.get::<_, Option<String>>(8)?, "response": row.get::<_, Option<String>>(9)?, "createdAt": row.get::<_, String>(10)?, "resolvedAt": row.get::<_, Option<String>>(11)?}),
    )
}
fn run_value(row: &rusqlite::Row<'_>) -> Result<Value, rusqlite::Error> {
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "taskId": row.get::<_, String>(1)?,
        "agentId": row.get::<_, String>(2)?,
        "status": row.get::<_, String>(3)?,
        "input": serde_json::from_str::<Value>(&row.get::<_, String>(4)?).unwrap_or(json!({})),
        "output": serde_json::from_str::<Value>(&row.get::<_, String>(5)?).unwrap_or(json!({})),
        "attempt": row.get::<_, i64>(6)?,
        "startedAt": row.get::<_, Option<String>>(7)?,
        "finishedAt": row.get::<_, Option<String>>(8)?,
        "createdAt": row.get::<_, String>(9)?,
    }))
}
fn memory_value(row: &rusqlite::Row<'_>) -> Result<Value, rusqlite::Error> {
    Ok(
        json!({"id": row.get::<_, String>(0)?, "proposerId": row.get::<_, String>(1)?, "content": row.get::<_, String>(2)?, "scope": row.get::<_, String>(3)?, "status": row.get::<_, String>(4)?, "source": serde_json::from_str::<Value>(&row.get::<_, String>(5)?).unwrap_or(json!({})), "createdAt": row.get::<_, String>(6)?, "resolvedAt": row.get::<_, Option<String>>(7)?}),
    )
}
fn long_term_memory_value(row: &rusqlite::Row<'_>) -> Result<Value, rusqlite::Error> {
    Ok(json!({
        "id": row.get::<_, String>(0)?,
        "proposalId": row.get::<_, String>(1)?,
        "content": row.get::<_, String>(2)?,
        "scope": row.get::<_, String>(3)?,
        "source": serde_json::from_str::<Value>(&row.get::<_, String>(4)?).unwrap_or(json!({})),
        "status": row.get::<_, String>(5)?,
        "validUntil": row.get::<_, Option<String>>(6)?,
        "createdAt": row.get::<_, String>(7)?,
        "updatedAt": row.get::<_, String>(8)?,
    }))
}
fn event_from_row(row: &rusqlite::Row<'_>) -> Result<Event, rusqlite::Error> {
    let kind: String = row.get(3)?;
    Ok(Event {
        id: row.get(0)?,
        object_type: row.get(1)?,
        object_id: row.get(2)?,
        actor_kind: kind.parse().unwrap_or(ActorKind::System),
        actor_id: row.get(4)?,
        event_type: row.get(5)?,
        payload: serde_json::from_str(&row.get::<_, String>(6)?).unwrap_or(json!({})),
        reason: row.get(7)?,
        revision: row.get(8)?,
        workspace_id: String::new(),
        created_at: row.get(9)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn store() -> CollaborationStore {
        let mut store = CollaborationStore::in_memory().unwrap();
        store
            .ensure_workspace("/tmp/demo", Some("workspace-demo"))
            .unwrap();
        store
    }

    #[test]
    fn message_keyset_pagination_keeps_older_history_when_new_messages_arrive() {
        let mut store = store();
        let agent = store
            .create_agent("workspace-demo", "test", "Test Agent", "", "user")
            .unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Pagination test".into(),
                objective: "Keep message history stable".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: Vec::new(),
                required_artifacts: Vec::new(),
                risk_level: "low".into(),
                auto_complete_allowed: false,
                workspace_mode: "read_only".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        for index in 0..25 {
            store
                .create_message(
                    "workspace-demo",
                    &task.id,
                    &agent.id,
                    None,
                    MessageType::Progress,
                    &format!("message {index}"),
                    None,
                    "normal",
                    json!({}),
                )
                .unwrap();
        }
        let mut expected = std::collections::HashSet::new();
        for offset in [0, 12, 24] {
            expected.extend(
                store
                    .list_messages("workspace-demo", None, 12, offset)
                    .unwrap()
                    .into_iter()
                    .map(|message| message["id"].as_str().unwrap().to_owned()),
            );
        }
        let first = store.list_messages("workspace-demo", None, 12, 0).unwrap();
        store
            .create_message(
                "workspace-demo",
                &task.id,
                &agent.id,
                None,
                MessageType::Progress,
                "new message during pagination",
                None,
                "normal",
                json!({}),
            )
            .unwrap();

        let mut collected = first;
        loop {
            let cursor = collected.last().unwrap();
            let page = store
                .list_messages_before(
                    "workspace-demo",
                    None,
                    12,
                    cursor["createdAt"].as_str().unwrap(),
                    cursor["id"].as_str().unwrap(),
                )
                .unwrap();
            if page.is_empty() {
                break;
            }
            let page_len = page.len();
            collected.extend(page);
            if page_len < 12 {
                break;
            }
        }
        let actual = collected
            .iter()
            .map(|message| message["id"].as_str().unwrap().to_owned())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(actual.len(), collected.len());
        assert!(expected.is_subset(&actual));
        assert!(actual.len() <= expected.len() + 1);
    }

    #[test]
    fn chat_mentions_route_independently_and_replies_inherit_the_agent_session() {
        let mut store = store();
        let reviewer = store
            .create_agent("workspace-demo", "review", "Reviewer", "", "user")
            .unwrap();
        let tester = store
            .create_agent("workspace-demo", "testing", "Tester", "", "user")
            .unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Review and test the change".into(),
                objective: "Route one channel message to multiple Agents".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: Vec::new(),
                required_artifacts: Vec::new(),
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "read_only".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let message = store
            .create_chat_message(
                "workspace-demo",
                &task.id,
                "user",
                None,
                MessageType::Progress,
                "Please review and test this proposal",
                None,
                "normal",
                None,
                &[reviewer.id.clone(), tester.id.clone()],
                Some("user-thread"),
                json!({}),
            )
            .unwrap();

        let mut expected_mentions = vec![reviewer.id.as_str(), tester.id.as_str()];
        expected_mentions.sort_unstable();
        let pending = store.pending_messages("workspace-demo", 20, None).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["mentionedAgentIds"], json!(expected_mentions));
        store
            .claim_message("workspace-demo", &message.id, &reviewer.id)
            .unwrap();
        let response = store
            .respond_to_message_with_session(
                "workspace-demo",
                &message.id,
                &reviewer.id,
                MessageType::Review,
                "The proposal is ready for testing",
                "normal",
                Some("review-thread"),
                json!({}),
            )
            .unwrap();
        assert_eq!(response["replyToId"].as_str(), Some(message.id.as_str()));
        assert_eq!(response["reply"]["sessionThreadId"], "review-thread");

        let pending = store.pending_messages("workspace-demo", 20, None).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["id"].as_str(), Some(message.id.as_str()));
        assert_eq!(pending[0]["mentionedAgentIds"], json!([tester.id.as_str()]));

        let follow_up = store
            .create_chat_message(
                "workspace-demo",
                &task.id,
                "user",
                None,
                MessageType::Progress,
                "Thanks, I will follow up here",
                None,
                "normal",
                response["reply"]["id"].as_str(),
                &[],
                None,
                json!({}),
            )
            .unwrap();
        assert_eq!(
            follow_up.reply_to_id.as_deref(),
            response["reply"]["id"].as_str()
        );
        assert_eq!(
            follow_up.session_thread_id.as_deref(),
            Some("review-thread")
        );
    }

    #[test]
    fn pending_message_previews_bound_large_bodies_without_changing_agent_reads() {
        let mut store = store();
        let agent = store
            .create_agent("workspace-demo", "review", "Reviewer", "", "user")
            .unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Inbox preview".into(),
                objective: "Keep the inbox responsive for large messages".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: Vec::new(),
                required_artifacts: Vec::new(),
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "read_only".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let content = "🙂".repeat(3000);
        let message = store
            .create_chat_message(
                "workspace-demo",
                &task.id,
                "user",
                None,
                MessageType::Request,
                &content,
                None,
                "normal",
                None,
                std::slice::from_ref(&agent.id),
                None,
                json!({}),
            )
            .unwrap();
        let preview = store
            .pending_message_previews("workspace-demo", 10)
            .unwrap();
        assert_eq!(preview.len(), 1);
        assert_eq!(preview[0]["id"], message.id);
        assert_eq!(preview[0]["contentTruncated"], true);
        assert!(preview[0]["content"].as_str().unwrap().len() <= 2048);
        let full = store.pending_messages("workspace-demo", 10, None).unwrap();
        assert_eq!(full[0]["content"], content);
    }

    #[test]
    fn role_templates_are_persistent_and_task_agent_profiles_do_not_leak_between_tasks() {
        let mut store = store();
        store.ensure_default_agents("workspace-demo").unwrap();
        store
            .ensure_default_agent_templates("workspace-demo")
            .unwrap();
        let templates = store.list_agent_templates("workspace-demo").unwrap();
        assert_eq!(templates.len(), 8);
        let second_workspace = store
            .ensure_workspace("/tmp/demo-second", Some("workspace-second"))
            .unwrap();
        store
            .ensure_default_agent_templates(&second_workspace)
            .unwrap();
        let second_templates = store.list_agent_templates(&second_workspace).unwrap();
        assert_eq!(second_templates.len(), 8);
        assert!(templates
            .iter()
            .all(|template| !second_templates.iter().any(|other| other.id == template.id)));
        let development_template = templates
            .iter()
            .find(|template| template.role == "开发" && template.is_builtin)
            .unwrap();
        assert!(development_template.is_builtin);
        assert!(store
            .delete_agent_template("workspace-demo", &development_template.id, "user")
            .is_err());

        let custom_template = store
            .save_agent_template(
                "workspace-demo",
                None,
                "数据审查",
                "数据审查 Agent",
                "检查迁移、索引和数据兼容性",
                Some("gpt-5-codex"),
                "user",
            )
            .unwrap();
        assert!(!custom_template.is_builtin);
        assert_eq!(custom_template.model.as_deref(), Some("gpt-5-codex"));
        assert!(
            store
                .list_agent_templates("workspace-demo")
                .unwrap()
                .iter()
                .find(|template| template.role == "开发" && template.is_builtin)
                .unwrap()
                .capability
                .len()
                > 200
        );

        let make_task = |store: &mut CollaborationStore, title: &str| {
            store
                .create_task(TaskCreateInput {
                    workspace_id: "workspace-demo".into(),
                    parent_id: None,
                    title: title.into(),
                    objective: "Check task-scoped Agent configuration".into(),
                    kind: TaskKind::Exploration,
                    owner_agent_id: None,
                    success_conditions: Vec::new(),
                    required_artifacts: Vec::new(),
                    risk_level: "normal".into(),
                    auto_complete_allowed: false,
                    workspace_mode: "read_only".into(),
                    worktree_enabled: false,
                    actor_id: "user".into(),
                })
                .unwrap()
        };
        let first_task = make_task(&mut store, "First channel");
        let second_task = make_task(&mut store, "Second channel");
        let task_scoped = store
            .create_task_agent(
                "workspace-demo",
                &first_task.id,
                "专项审查",
                "只在第一频道出现的角色",
                "核对本任务中的特殊风险",
                "user",
            )
            .unwrap();
        assert!(store
            .list_agents_for_task("workspace-demo", &first_task.id)
            .unwrap()
            .iter()
            .any(|agent| agent.id == task_scoped.id));
        assert!(!store
            .list_agents_for_task("workspace-demo", &second_task.id)
            .unwrap()
            .iter()
            .any(|agent| agent.id == task_scoped.id));
        assert!(store
            .resolve_task_agent("workspace-demo", &second_task.id, &task_scoped.id)
            .is_err());
        assert!(store
            .create_chat_message(
                "workspace-demo",
                &second_task.id,
                "user",
                None,
                MessageType::Progress,
                "This role does not belong to this task",
                None,
                "normal",
                None,
                std::slice::from_ref(&task_scoped.id),
                None,
                json!({}),
            )
            .is_err());
        let developer = store
            .list_agents("workspace-demo")
            .unwrap()
            .into_iter()
            .find(|agent| agent.role == "开发")
            .unwrap();
        store
            .save_task_agent_profile(
                "workspace-demo",
                &first_task.id,
                &developer.id,
                "发布",
                "当前频道发布角色",
                "只检查当前频道的发布准备",
                Some("claude-sonnet-4-5"),
                Some(&custom_template.id),
                "user",
            )
            .unwrap();

        let first = store
            .resolve_task_agent("workspace-demo", &first_task.id, &developer.id)
            .unwrap();
        let second = store
            .resolve_task_agent("workspace-demo", &second_task.id, &developer.id)
            .unwrap();
        assert_eq!(first.role, "发布");
        assert_eq!(first.name, "当前频道发布角色");
        assert_eq!(
            store
                .list_task_agent_profiles("workspace-demo", &first_task.id)
                .unwrap()[0]
                .model
                .as_deref(),
            Some("claude-sonnet-4-5")
        );
        assert_eq!(second.role, "开发");
        assert_eq!(second.name, "开发 Agent");
        assert_eq!(
            store
                .list_task_agent_profiles("workspace-demo", &first_task.id)
                .unwrap()
                .len(),
            1
        );
        assert!(store
            .list_task_agent_profiles("workspace-demo", &second_task.id)
            .unwrap()
            .is_empty());

        store
            .delete_agent_template("workspace-demo", &custom_template.id, "user")
            .unwrap();
        assert_eq!(
            store
                .resolve_task_agent("workspace-demo", &first_task.id, &developer.id)
                .unwrap()
                .role,
            "发布"
        );
        assert_eq!(
            store
                .task_agent_artifact_type("workspace-demo", &first_task.id, &developer.id)
                .unwrap(),
            "release"
        );
        assert_eq!(
            store
                .task_agent_artifact_type("workspace-demo", &second_task.id, &developer.id)
                .unwrap(),
            "code_change"
        );
        store
            .clear_task_agent_profile("workspace-demo", &first_task.id, &developer.id, "user")
            .unwrap();
        assert_eq!(
            store
                .resolve_task_agent("workspace-demo", &first_task.id, &developer.id)
                .unwrap()
                .role,
            "开发"
        );
    }

    #[test]
    fn task_agent_membership_carries_into_child_tasks_but_not_siblings() {
        let mut store = store();
        let make_task = |store: &mut CollaborationStore,
                         parent_id: Option<String>,
                         owner_agent_id: Option<String>,
                         title: &str| {
            store
                .create_task(TaskCreateInput {
                    workspace_id: "workspace-demo".into(),
                    parent_id,
                    title: title.into(),
                    objective: "Verify inherited room membership".into(),
                    kind: TaskKind::Exploration,
                    owner_agent_id,
                    success_conditions: Vec::new(),
                    required_artifacts: Vec::new(),
                    risk_level: "normal".into(),
                    auto_complete_allowed: false,
                    workspace_mode: "read_only".into(),
                    worktree_enabled: false,
                    actor_id: "user".into(),
                })
                .unwrap()
        };
        let parent = make_task(&mut store, None, None, "Parent room");
        let child_agent = store
            .create_task_agent(
                "workspace-demo",
                &parent.id,
                "开发",
                "协作开发 Agent",
                "实现子任务并回传结果",
                "user",
            )
            .unwrap();
        let child = make_task(
            &mut store,
            Some(parent.id.clone()),
            Some(child_agent.id.clone()),
            "Child work",
        );
        let grandchild = make_task(
            &mut store,
            Some(child.id.clone()),
            Some(child_agent.id.clone()),
            "Nested work",
        );
        let sibling = make_task(&mut store, None, None, "Independent room");

        assert!(store
            .list_agents_for_task("workspace-demo", &child.id)
            .unwrap()
            .iter()
            .any(|agent| agent.id == child_agent.id));
        assert_eq!(
            store
                .recommend_task_agent("workspace-demo", &child.id)
                .unwrap()
                .unwrap()
                .id,
            child_agent.id
        );
        assert_eq!(
            store
                .resolve_task_agent("workspace-demo", &grandchild.id, &child_agent.id)
                .unwrap()
                .role,
            "开发"
        );
        assert!(!store
            .list_agents_for_task("workspace-demo", &sibling.id)
            .unwrap()
            .iter()
            .any(|agent| agent.id == child_agent.id));
        assert!(store
            .resolve_task_agent("workspace-demo", &sibling.id, &child_agent.id)
            .is_err());
        assert!(store
            .create_chat_message(
                "workspace-demo",
                &child.id,
                &child_agent.id,
                None,
                MessageType::Progress,
                "子任务收到后开始处理",
                None,
                "normal",
                None,
                &[],
                None,
                json!({}),
            )
            .is_ok());
        assert!(store
            .start_run(
                "workspace-demo",
                &child.id,
                &child_agent.id,
                json!({}),
                "user"
            )
            .is_ok());
    }

    #[test]
    fn agent_message_response_is_linked_and_closes_the_request_atomically() {
        let mut store = store();
        let developer = store
            .create_agent("workspace-demo", "development", "Developer", "", "user")
            .unwrap();
        let reviewer = store
            .create_agent("workspace-demo", "review", "Reviewer", "", "user")
            .unwrap();
        let other = store
            .create_agent("workspace-demo", "testing", "Other", "", "user")
            .unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Review the implementation".into(),
                objective: "Get an independent review and resolve findings".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "read_only".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        assert!(matches!(
            store.create_message(
                "workspace-demo",
                &task.id,
                &developer.id,
                Some("agent-does-not-exist"),
                MessageType::Request,
                "This message must not become permanently unassigned",
                None,
                "normal",
                json!({}),
            ),
            Err(StoreError::Invalid(_))
        ));
        let task = store
            .transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        let request = store
            .create_message(
                "workspace-demo",
                &task.id,
                &developer.id,
                Some(&reviewer.id),
                MessageType::Request,
                "Review artifact artifact-1 and report risks",
                Some("Submit an independent review"),
                "high",
                json!({"artifactId": "artifact-1", "revision": 1}),
            )
            .unwrap();
        let pending = store.pending_messages("workspace-demo", 10, None).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["id"], request.id);
        store
            .claim_message("workspace-demo", &request.id, &reviewer.id)
            .unwrap();
        assert!(matches!(
            store.transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Converging,
                expected_revision: Some(task.revision),
                actor_id: "agent-coordinator".into(),
                reason: None,
            }),
            Err(StoreError::Invalid(_))
        ));
        assert!(store
            .respond_to_message(
                "workspace-demo",
                &request.id,
                &other.id,
                MessageType::Review,
                "The implementation is safe",
                "normal",
                json!({}),
            )
            .is_err());
        let response = store
            .respond_to_message(
                "workspace-demo",
                &request.id,
                &reviewer.id,
                MessageType::Review,
                "The implementation is safe",
                "normal",
                json!({"artifactId": "artifact-1", "version": 1}),
            )
            .unwrap();
        assert_eq!(response["status"], "responded");
        assert_eq!(response["reply"]["replyToId"], request.id);
        assert_eq!(response["reply"]["status"], "open");
        let response_id = response["reply"]["id"].as_str().unwrap();
        assert_eq!(
            store
                .pending_messages("workspace-demo", 10, None)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .unfinished_message_count("workspace-demo", &task.id)
                .unwrap(),
            1
        );
        assert!(matches!(
            store.transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Converging,
                expected_revision: Some(task.revision),
                actor_id: "agent-coordinator".into(),
                reason: None,
            }),
            Err(StoreError::Invalid(_))
        ));
        store
            .claim_message("workspace-demo", response_id, &developer.id)
            .unwrap();
        store
            .acknowledge_message("workspace-demo", response_id, &developer.id)
            .unwrap();
        assert!(store
            .pending_messages("workspace-demo", 10, None)
            .unwrap()
            .is_empty());
        assert_eq!(
            store
                .unfinished_message_count("workspace-demo", &task.id)
                .unwrap(),
            0
        );
        let converging = store
            .transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Converging,
                expected_revision: Some(task.revision),
                actor_id: "agent-coordinator".into(),
                reason: None,
            })
            .unwrap();
        let completed = store
            .transition_task(TaskTransitionInput {
                task_id: task.id,
                status: TaskStatus::Completed,
                expected_revision: Some(converging.revision),
                actor_id: "agent-coordinator".into(),
                reason: None,
            })
            .unwrap();
        assert_eq!(completed.status, TaskStatus::Completed);
        assert!(store
            .respond_to_message(
                "workspace-demo",
                &request.id,
                &reviewer.id,
                MessageType::Review,
                "Duplicate response",
                "normal",
                json!({}),
            )
            .is_err());
        let reopened = store
            .create_message(
                "workspace-demo",
                &completed.id,
                &developer.id,
                Some(&reviewer.id),
                MessageType::Request,
                "Please review the follow-up change",
                Some("Respond with the review result"),
                "normal",
                json!({}),
            )
            .unwrap();
        assert_eq!(
            store.task(&completed.id).unwrap().status,
            TaskStatus::Collaborating
        );
        assert_eq!(
            store
                .pending_messages("workspace-demo", 10, None)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            store
                .unfinished_message_count("workspace-demo", &completed.id)
                .unwrap(),
            1
        );
        assert_eq!(reopened.status, MessageStatus::Open);
        store
            .claim_message("workspace-demo", &reopened.id, &reviewer.id)
            .unwrap();
        store
            .acknowledge_message("workspace-demo", &reopened.id, &reviewer.id)
            .unwrap();
        let user_request = store
            .create_message(
                "workspace-demo",
                &completed.id,
                "user",
                Some(&reviewer.id),
                MessageType::Request,
                "Is the follow-up ready to accept?",
                Some("Review the follow-up"),
                "normal",
                json!({}),
            )
            .unwrap();
        store
            .claim_message("workspace-demo", &user_request.id, &reviewer.id)
            .unwrap();
        let user_response = store
            .respond_to_message(
                "workspace-demo",
                &user_request.id,
                &reviewer.id,
                MessageType::Review,
                "The follow-up is ready for acceptance",
                "normal",
                json!({}),
            )
            .unwrap();
        assert_eq!(user_response["reply"]["status"], "responded");
        assert!(store
            .pending_messages("workspace-demo", 10, None)
            .unwrap()
            .is_empty());
        assert_eq!(
            store
                .unfinished_message_count("workspace-demo", &completed.id)
                .unwrap(),
            0
        );
    }

    #[test]
    fn creates_and_transitions_task() {
        let mut store = store();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Build feature".into(),
                objective: "close loop".into(),
                kind: TaskKind::Formal,
                owner_agent_id: None,
                success_conditions: vec!["tests pass".into()],
                required_artifacts: vec!["code".into()],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        assert_eq!(task.status, TaskStatus::Planning);
        let next = store
            .transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        assert_eq!(next.status, TaskStatus::Collaborating);
    }

    #[test]
    fn exploration_task_can_complete_without_artifacts() {
        let mut store = store();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Explore alternatives".into(),
                objective: "Compare two implementation approaches".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "low".into(),
                auto_complete_allowed: false,
                workspace_mode: "read_only".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let task = store
            .transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        let task = store
            .transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Converging,
                expected_revision: Some(task.revision),
                actor_id: "agent-coordinator".into(),
                reason: None,
            })
            .unwrap();
        let completed = store
            .transition_task(TaskTransitionInput {
                task_id: task.id,
                status: TaskStatus::Completed,
                expected_revision: Some(task.revision),
                actor_id: "agent-coordinator".into(),
                reason: None,
            })
            .unwrap();

        assert_eq!(completed.status, TaskStatus::Completed);
        assert!(store
            .artifacts("workspace-demo", Some(&completed.id))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn rejects_dependency_cycle() {
        let mut store = store();
        let a = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "A".into(),
                objective: "Track the first dependency".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "low".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let b = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "B".into(),
                objective: "Track the second dependency".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "low".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        store
            .add_relation(RelationInput {
                workspace_id: "workspace-demo".into(),
                from_task_id: a.id.clone(),
                to_task_id: b.id.clone(),
                relation_type: RelationType::DependsOn,
                actor_id: "user".into(),
            })
            .unwrap();
        assert!(store
            .add_relation(RelationInput {
                workspace_id: "workspace-demo".into(),
                from_task_id: b.id,
                to_task_id: a.id,
                relation_type: RelationType::DependsOn,
                actor_id: "user".into()
            })
            .is_err());
    }

    #[test]
    fn ready_task_pages_keep_dependencies_out_until_they_complete() {
        let mut store = store();
        let first = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "First".into(),
                objective: "Complete the prerequisite".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let dependent = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Dependent".into(),
                objective: "Continue after the prerequisite".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let independent = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Independent".into(),
                objective: "Run without a prerequisite".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        store
            .add_relation(RelationInput {
                workspace_id: "workspace-demo".into(),
                from_task_id: dependent.id.clone(),
                to_task_id: first.id.clone(),
                relation_type: RelationType::DependsOn,
                actor_id: "user".into(),
            })
            .unwrap();

        let page_one = store.ready_tasks("workspace-demo", 1, 0).unwrap();
        let page_two = store.ready_tasks("workspace-demo", 1, 1).unwrap();
        assert_eq!(page_one.len(), 1);
        assert_eq!(page_two.len(), 1);
        let visible_ids = [page_one[0].id.clone(), page_two[0].id.clone()]
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(
            visible_ids,
            [first.id.clone(), independent.id.clone()].into()
        );
        assert!(store
            .ready_tasks("workspace-demo", 1, 2)
            .unwrap()
            .is_empty());

        let first = store
            .transition_task(TaskTransitionInput {
                task_id: first.id.clone(),
                status: TaskStatus::Collaborating,
                expected_revision: Some(0),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        store
            .transition_task(TaskTransitionInput {
                task_id: first.id.clone(),
                status: TaskStatus::Converging,
                expected_revision: Some(first.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        let first = store.task(&first.id).unwrap();
        store
            .transition_task(TaskTransitionInput {
                task_id: first.id.clone(),
                status: TaskStatus::Completed,
                expected_revision: Some(first.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        assert!(store
            .ready_tasks("workspace-demo", 5000, 0)
            .unwrap()
            .iter()
            .any(|task| task.id == dependent.id));
    }

    #[test]
    fn stable_ready_task_cursor_does_not_skip_rows_that_shift_after_completion() {
        let mut store = store();
        for title in ["First", "Second", "Third"] {
            store
                .create_task(TaskCreateInput {
                    workspace_id: "workspace-demo".into(),
                    parent_id: None,
                    title: title.into(),
                    objective: format!("Run {title}"),
                    kind: TaskKind::Exploration,
                    owner_agent_id: None,
                    success_conditions: vec![],
                    required_artifacts: vec![],
                    risk_level: "normal".into(),
                    auto_complete_allowed: false,
                    workspace_mode: "shared_write".into(),
                    worktree_enabled: false,
                    actor_id: "user".into(),
                })
                .unwrap();
        }

        let (first_page, first_has_more) =
            store.ready_tasks_after("workspace-demo", 1, None).unwrap();
        assert_eq!(first_page.len(), 1);
        assert!(first_has_more);
        let first = first_page.into_iter().next().unwrap();
        let first = store
            .transition_task(TaskTransitionInput {
                task_id: first.id,
                status: TaskStatus::Collaborating,
                expected_revision: Some(first.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        let first = store
            .transition_task(TaskTransitionInput {
                task_id: first.id.clone(),
                status: TaskStatus::Converging,
                expected_revision: Some(first.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        store
            .transition_task(TaskTransitionInput {
                task_id: first.id.clone(),
                status: TaskStatus::Completed,
                expected_revision: Some(first.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();

        let (second_page, second_has_more) = store
            .ready_tasks_after("workspace-demo", 1, Some((&first.created_at, &first.id)))
            .unwrap();
        assert_eq!(second_page.len(), 1);
        assert!(second_has_more);
        let second = second_page.into_iter().next().unwrap();
        assert_ne!(first.id, second.id);

        let (third_page, third_has_more) = store
            .ready_tasks_after("workspace-demo", 1, Some((&second.created_at, &second.id)))
            .unwrap();
        assert_eq!(third_page.len(), 1);
        assert!(!third_has_more);
        assert_ne!(second.id, third_page[0].id);
    }

    #[test]
    fn child_task_workspace_mode_cannot_escalate_parent_access() {
        let mut store = store();
        let create = |store: &mut CollaborationStore,
                      title: &str,
                      parent_id: Option<String>,
                      workspace_mode: &str,
                      worktree_enabled: bool,
                      risk_level: &str| {
            store.create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id,
                title: title.into(),
                objective: format!("Work on {title}"),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: risk_level.into(),
                auto_complete_allowed: false,
                workspace_mode: workspace_mode.into(),
                worktree_enabled,
                actor_id: "user".into(),
            })
        };
        let read_only_parent =
            create(&mut store, "Read only", None, "read_only", false, "normal").unwrap();
        assert!(matches!(
            create(
                &mut store,
                "Writable child",
                Some(read_only_parent.id.clone()),
                "shared_write",
                false,
                "normal"
            ),
            Err(StoreError::Invalid(_))
        ));
        let safe_child = create(
            &mut store,
            "Read only child",
            Some(read_only_parent.id),
            "read_only",
            false,
            "normal",
        )
        .unwrap();
        assert_eq!(safe_child.workspace_mode, "read_only");

        let worktree_parent = create(
            &mut store,
            "Isolated parent",
            None,
            "worktree",
            true,
            "normal",
        )
        .unwrap();
        assert!(matches!(
            create(
                &mut store,
                "Shared child",
                Some(worktree_parent.id),
                "shared_write",
                false,
                "normal"
            ),
            Err(StoreError::Invalid(_))
        ));

        let high_risk_parent = create(
            &mut store,
            "High risk parent",
            None,
            "shared_write",
            false,
            "high",
        )
        .unwrap();
        let low_risk_child = create(
            &mut store,
            "Low risk child",
            Some(high_risk_parent.id),
            "shared_write",
            false,
            "low",
        )
        .unwrap();
        assert_eq!(low_risk_child.risk_level, "high");
    }

    #[test]
    fn project_policy_applies_to_runtime_policy_resolution() {
        let mut store = store();
        let project_policy = Policy {
            workspace_id: "workspace-demo".into(),
            project_id: Some("workspace-demo".into()),
            task_id: None,
            agent_id: None,
            values: json!({"approvals": {"file_write": "deny"}}),
            revision: 0,
        };
        store.upsert_policy(&project_policy, "user").unwrap();

        let effective = store
            .effective_policy("workspace-demo", None, None, None)
            .unwrap();
        assert_eq!(effective["approvals"]["file_write"], "deny");
    }

    #[test]
    fn completion_candidate_cursor_survives_tasks_leaving_the_result_set() {
        let mut store = store();
        let create_task =
            |store: &mut CollaborationStore, title: &str, parent_id: Option<String>| {
                store
                    .create_task(TaskCreateInput {
                        workspace_id: "workspace-demo".into(),
                        parent_id,
                        title: title.into(),
                        objective: format!("Complete {title}"),
                        kind: TaskKind::Exploration,
                        owner_agent_id: None,
                        success_conditions: vec![],
                        required_artifacts: vec![],
                        risk_level: "normal".into(),
                        auto_complete_allowed: false,
                        workspace_mode: "shared_write".into(),
                        worktree_enabled: false,
                        actor_id: "user".into(),
                    })
                    .unwrap()
            };
        let set_status = |store: &mut CollaborationStore, task: &Task, status| {
            store
                .transition_task(TaskTransitionInput {
                    task_id: task.id.clone(),
                    status,
                    expected_revision: Some(task.revision),
                    actor_id: "user".into(),
                    reason: None,
                })
                .unwrap()
        };
        let add_run = |store: &mut CollaborationStore, task: &Task, status: RunStatus| {
            let run = store
                .start_run("workspace-demo", &task.id, "system", json!({}), "user")
                .unwrap();
            store
                .transition_run(
                    "workspace-demo",
                    &run.id,
                    RunStatus::Running,
                    None,
                    "system",
                    None,
                )
                .unwrap();
            store
                .transition_run(
                    "workspace-demo",
                    &run.id,
                    status,
                    Some(json!({})),
                    "system",
                    None,
                )
                .unwrap();
        };

        let first = create_task(&mut store, "First", None);
        let first = set_status(&mut store, &first, TaskStatus::Collaborating);
        add_run(&mut store, &first, RunStatus::Completed);

        let second = create_task(&mut store, "Second", None);
        let second = set_status(&mut store, &second, TaskStatus::Collaborating);
        add_run(&mut store, &second, RunStatus::Completed);
        let _second = set_status(&mut store, &second, TaskStatus::Converging);

        let parent = create_task(&mut store, "Parent", None);
        let _child = create_task(&mut store, "Unfinished child", Some(parent.id.clone()));
        let parent = set_status(&mut store, &parent, TaskStatus::Collaborating);
        add_run(&mut store, &parent, RunStatus::Completed);

        let failed = create_task(&mut store, "Failed latest run", None);
        let failed = set_status(&mut store, &failed, TaskStatus::Collaborating);
        add_run(&mut store, &failed, RunStatus::Failed);

        let no_run = create_task(&mut store, "No run", None);
        let _no_run = set_status(&mut store, &no_run, TaskStatus::Collaborating);

        let first_page = store
            .completion_candidates("workspace-demo", 1, None)
            .unwrap();
        assert_eq!(first_page.len(), 1);
        let cursor = (first_page[0].created_at.clone(), first_page[0].id.clone());
        let converging = if first_page[0].status == TaskStatus::Converging {
            first_page[0].clone()
        } else {
            set_status(&mut store, &first_page[0], TaskStatus::Converging)
        };
        store
            .transition_task(TaskTransitionInput {
                task_id: converging.id,
                status: TaskStatus::Completed,
                expected_revision: Some(converging.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();

        let second_page = store
            .completion_candidates("workspace-demo", 1, Some((&cursor.0, &cursor.1)))
            .unwrap();
        assert_eq!(second_page.len(), 1);
        assert_ne!(second_page[0].id, cursor.1);
        let rest = store
            .completion_candidates(
                "workspace-demo",
                10,
                Some((&second_page[0].created_at, &second_page[0].id)),
            )
            .unwrap();
        assert!(rest.is_empty());
    }

    #[test]
    fn stores_artifact_and_review() {
        let mut store = store();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "A".into(),
                objective: "Store and review the change".into(),
                kind: TaskKind::Formal,
                owner_agent_id: None,
                success_conditions: vec!["x".into()],
                required_artifacts: vec!["x".into()],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let artifact = store
            .submit_artifact(
                "workspace-demo",
                &task.id,
                "agent",
                ArtifactType::CodeChange,
                "change",
                "diff",
                true,
                json!({}),
            )
            .unwrap();
        let id = artifact["id"].as_str().unwrap();
        assert!(matches!(
            store.review_artifact(
                "workspace-demo",
                id,
                "agent",
                1,
                ReviewResult::Accepted,
                "self review",
            ),
            Err(StoreError::Invalid(_))
        ));
        let review = store
            .review_artifact(
                "workspace-demo",
                id,
                "reviewer",
                1,
                ReviewResult::Accepted,
                "ok",
            )
            .unwrap();
        assert_eq!(review["result"], "accepted");
    }

    #[test]
    fn formal_tasks_require_success_conditions_and_artifacts() {
        let mut store = store();
        let mut input = TaskCreateInput {
            workspace_id: "workspace-demo".into(),
            parent_id: None,
            title: "Incomplete formal task".into(),
            objective: String::new(),
            kind: TaskKind::Formal,
            owner_agent_id: None,
            success_conditions: vec!["Reviewable implementation".into()],
            required_artifacts: vec!["code_change".into()],
            risk_level: "normal".into(),
            auto_complete_allowed: false,
            workspace_mode: "shared_write".into(),
            worktree_enabled: false,
            actor_id: "user".into(),
        };
        assert!(matches!(
            store.create_task(input.clone()),
            Err(StoreError::Invalid(_))
        ));

        input.objective = "Implement and verify the feature".into();
        input.success_conditions.clear();
        input.required_artifacts.clear();
        assert!(matches!(
            store.create_task(input),
            Err(StoreError::Invalid(_))
        ));
    }

    #[test]
    fn external_nonce_is_single_use() {
        let mut store = store();
        store
            .consume_external_nonce("workspace-demo", "wechat-user", "nonce-1", "request-1")
            .unwrap();
        assert!(matches!(
            store.consume_external_nonce("workspace-demo", "wechat-user", "nonce-1", "request-2"),
            Err(StoreError::Conflict { .. })
        ));
    }

    #[test]
    fn plugin_ids_cannot_overwrite_another_workspace() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let first = store
            .ensure_workspace("/tmp/plugin-a", Some("workspace-plugin-a"))
            .unwrap();
        let second = store
            .ensure_workspace("/tmp/plugin-b", Some("workspace-plugin-b"))
            .unwrap();
        store
            .upsert_plugin(
                &first,
                "internal.example",
                &json!({"version": "1.0.0"}),
                true,
                "2026-12-21T00:00:00Z",
                "user",
            )
            .unwrap();
        let error = store
            .upsert_plugin(
                &second,
                "internal.example",
                &json!({"version": "2.0.0"}),
                true,
                "2026-12-21T00:00:00Z",
                "user",
            )
            .unwrap_err();
        assert!(matches!(error, StoreError::Conflict { .. }));
        assert_eq!(
            store.list_plugins(&first).unwrap()[0]["manifest"]["version"],
            "1.0.0"
        );
    }

    #[test]
    fn final_confirmation_atomically_completes_task() {
        let mut store = store();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Confirm delivery".into(),
                objective: "finish".into(),
                kind: TaskKind::Formal,
                owner_agent_id: None,
                success_conditions: vec!["verified".into()],
                required_artifacts: vec!["code_change".into()],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let task = store
            .transition_task(TaskTransitionInput {
                task_id: task.id.clone(),
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        let artifact = store
            .submit_artifact(
                "workspace-demo",
                &task.id,
                "developer",
                ArtifactType::CodeChange,
                "code_change",
                "diff summary",
                true,
                json!({}),
            )
            .unwrap();
        store
            .review_artifact(
                "workspace-demo",
                artifact["id"].as_str().unwrap(),
                "reviewer",
                1,
                ReviewResult::Accepted,
                "verified",
            )
            .unwrap();
        let waiting = store
            .request_final_confirmation(
                "workspace-demo",
                &task.id,
                "developer",
                Some(task.revision),
            )
            .unwrap();
        let approval_id = waiting["approvalId"].as_str().unwrap();
        let result = store
            .resolve_final_confirmation(
                "workspace-demo",
                approval_id,
                ApprovalStatus::Approved,
                "user",
                Some("approved"),
            )
            .unwrap();
        assert_eq!(result["status"], "approved");
        assert_eq!(store.task(&task.id).unwrap().status, TaskStatus::Completed);
    }

    #[test]
    fn run_start_budget_limits_are_checked_with_run_creation() {
        let mut store = store();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Budgeted run".into(),
                objective: "Exercise budget enforcement for run creation".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: vec![],
                required_artifacts: vec![],
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let agent = store
            .create_agent("workspace-demo", "开发", "Developer", "", "user")
            .unwrap();
        let first = store
            .start_run_with_limits(
                "workspace-demo",
                &task.id,
                &agent.id,
                json!({}),
                "user",
                Some(1.0),
                Some(1.0),
            )
            .unwrap();
        assert!(first.is_some());
        let second_request = store
            .start_run_with_limits(
                "workspace-demo",
                &task.id,
                &agent.id,
                json!({}),
                "user",
                Some(1.0),
                Some(5.0),
            )
            .unwrap();
        assert!(second_request.is_none());
        let second_concurrency = store
            .start_run_with_limits(
                "workspace-demo",
                &task.id,
                &agent.id,
                json!({}),
                "user",
                Some(5.0),
                Some(1.0),
            )
            .unwrap();
        assert!(second_concurrency.is_none());
        assert_eq!(
            store
                .usage_summary("workspace-demo")
                .unwrap()
                .iter()
                .find(|item| item["metric"] == "request_count")
                .unwrap()["amount"],
            1.0
        );
    }

    #[test]
    fn attached_agent_session_survives_interruption_and_retry() {
        let mut store = store();
        let agent = store
            .create_agent("workspace-demo", "developer", "Developer", "", "user")
            .unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: "workspace-demo".into(),
                parent_id: None,
                title: "Recover the same Agent session".into(),
                objective: "Resume the interrupted conversation before repeating work".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: Some(agent.id.clone()),
                success_conditions: Vec::new(),
                required_artifacts: Vec::new(),
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let run = store
            .start_run("workspace-demo", &task.id, &agent.id, json!({}), "user")
            .unwrap();
        store
            .transition_run(
                "workspace-demo",
                &run.id,
                RunStatus::Running,
                None,
                &agent.id,
                None,
            )
            .unwrap();
        store
            .attach_run_session(
                "workspace-demo",
                &run.id,
                "thread-agent-recovery",
                &agent.id,
            )
            .unwrap();
        store
            .transition_run(
                "workspace-demo",
                &run.id,
                RunStatus::Interrupted,
                None,
                &agent.id,
                Some("simulated restart"),
            )
            .unwrap();
        assert_eq!(
            store.run_record("workspace-demo", &run.id).unwrap()["input"]["sessionThreadId"],
            "thread-agent-recovery"
        );
        let retried = store
            .retry_run_with_limits("workspace-demo", &run.id, "user", None, None, None)
            .unwrap()
            .unwrap();
        assert_eq!(retried["status"], "queued");
        assert_eq!(
            store.run_record("workspace-demo", &run.id).unwrap()["input"]["sessionThreadId"],
            "thread-agent-recovery"
        );
    }
}
