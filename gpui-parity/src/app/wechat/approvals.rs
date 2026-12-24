use super::*;
use workbench_core::collaboration::worker;

fn format_inbox(items: &[Value]) -> String {
    if items.is_empty() {
        return "当前项目没有待处理的协作审批。".into();
    }
    let mut text = "协作审批".to_owned();
    for (i, item) in items.iter().enumerate() {
        let field = |key: &str| {
            item[key]
                .as_str()
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(128)
                .collect::<String>()
        };
        text.push_str(&format!(
            "\n{}. {} · {}",
            i + 1,
            field("title"),
            field("detail")
        ));
    }
    text.push_str("\n\n/ok 编号 批准 · /no 编号 拒绝 · /more 编号 信息");
    text
}
impl NullwaveApp {
    pub(super) fn wechat_approval(
        &mut self,
        i: usize,
        cmd: &str,
        arg: &str,
        letter: &Letter,
        cx: &mut Context<Self>,
    ) -> String {
        let Some(dir) = self.data.clone() else {
            return "无法访问协作数据目录。".into();
        };
        let p = &self.projects[i];
        let root = p.root.clone();
        let project = p.instance;
        let time = letter.time;
        let actor = letter.sender.clone();
        let nonce = letter.id.clone();
        let context = letter.context.clone();
        let generation = self.wechat.generation;
        let operation = match cmd {
            "/ok" => "approve",
            "/no" => "reject",
            "/more" => "information",
            _ => "list",
        };
        let mut request = self.wechat.approval_request;
        let approval = if operation == "list" {
            self.wechat.approvals.clear();
            request = Uuid::new_v4();
            self.wechat.approval_request = request;
            None
        } else {
            let (number, content) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
            let Some(index) = router::numbered(number, &self.wechat.approvals) else {
                return "请先发送 /q 查看审批编号。".into();
            };
            let Some(id) = self.wechat.approvals[index]["id"]
                .as_str()
                .map(str::to_string)
            else {
                return "请先发送 /q 查看审批编号。".into();
            };
            if operation == "information" && content.trim().is_empty() {
                return "请在审批编号后补充信息，例如 /more 1 说明。".into();
            }
            // Retain slot numbers until the next /q, even after a response.
            self.wechat.approvals[index] = Value::Null;
            Some((id, content.trim().to_owned()))
        };
        let task = cx.background_spawn(async move {
            let path = store::collaboration_project(&root)?;
            let mut db = store::collaboration_store(&dir)?;
            let workspace = db.ensure_workspace(&path, None)?;
            if let Some((id, content)) = approval {
                let key = keychain::approval_secret().map_err(|e| anyhow::anyhow!(e))?;
                ensure!(
                    (-30_000..=300_000).contains(&protocol::now_ms().saturating_sub(time)),
                    "这条微信操作已过期"
                );
                worker::submit_wechat_approval(
                    &mut db, &workspace, &id, operation, &content, &actor, &nonce, &key,
                )?;
                db.checkpoint()?;
                return anyhow::Ok(None);
            }
            let mut items = db.list_approvals(&workspace, Some("pending"))?;
            items.truncate(10);
            Ok(Some(items))
        });
        cx.spawn(async move |app, cx| {
            let result = task.await;
            let _ = app.update(cx, |app, cx| {
                let w = &mut app.wechat;
                if generation != w.generation
                    || w.project != Some(project)
                    || w.approval_request != request
                    || !app.projects.iter().any(|p| p.instance == project)
                {
                    return;
                }
                let text = match result {
                    Ok(Some(items)) => {
                        w.approvals = items;
                        format_inbox(&w.approvals)
                    }
                    Ok(None) => "协作核心已确认。".into(),
                    Err(_) => "协作审批操作失败，请重新发送 /q 查看待处理事项。".into(),
                };
                w.enqueue(context, text, false);
                if app.panel == Some(Panel::Room)
                    && app.project().is_some_and(|p| p.instance == project)
                {
                    app.refresh_room(cx);
                }
                cx.notify();
            });
        })
        .detach();
        match operation {
            "approve" => "已提交批准请求，正在等待协作核心确认。",
            "reject" => "已提交拒绝请求。",
            "information" => "已提交补充信息。",
            _ => "正在读取当前项目的协作审批。",
        }
        .into()
    }
}
