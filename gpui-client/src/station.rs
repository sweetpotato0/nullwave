use crate::{appearance::{Colors,Prefs,SCENES},files::{FileWorkspace,FileReferenceEvent},input::{InputMode,TextInput,InputEvent},storage::Layout,transcript::Message};
use crate::session::*;
use crate::terminal_view::TerminalView;
use crate::storage::{SavedTab,ProjectTabs};
use gpui::{prelude::*, *};
use std::{path::{Path,PathBuf},time::{Duration,Instant,SystemTime}};

#[derive(Copy,Clone,PartialEq,Eq)]
pub enum Surface { Chat, Files, Overview, Usage, Meter, Settings, Launcher, Commands, Prompts }
#[derive(Copy,Clone,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
pub enum Kind { Codex, Cli, Claude, Shell, Kimi, Grok, Antigravity }
pub const WHEEL:[Kind;6]=[Kind::Shell,Kind::Claude,Kind::Cli,Kind::Kimi,Kind::Grok,Kind::Antigravity];
impl Kind {
    pub fn env_key(self)->&'static str {match self{Self::Codex|Self::Cli=>"WORKBENCH_CODEX_BIN",Self::Claude=>"WORKBENCH_CLAUDE_BIN",Self::Shell=>"WORKBENCH_SHELL_BIN",Self::Kimi=>"WORKBENCH_KIMI_BIN",Self::Grok=>"WORKBENCH_GROK_BIN",Self::Antigravity=>"WORKBENCH_ANTIGRAVITY_BIN"}}
    pub fn name(self) -> &'static str { match self { Self::Codex=>"Codex",Self::Cli=>"Codex CLI",Self::Claude=>"Claude Code",Self::Shell=>"Shell", Self::Kimi=>"Kimi",Self::Grok=>"Grok",Self::Antigravity=>"Antigravity" } }
}
pub struct Project {
    pub path: PathBuf, pub files: Entity<FileWorkspace>, pub tabs: Vec<Tab>, pub selected: Option<usize>, pub split: Option<usize>,
    pub first_message: Entity<TextInput>, pub branch: Option<String>,pub folded: bool, pub file_names: Vec<String>, pub history: Vec<ThreadSummary>, browser: Option<CodexSession>, pub history_error: Option<String>,
}
pub struct Tab {
    pub kind: Kind, pub title: String, pub status: String, pub model: String,
    pub thread: Option<String>, pub rows: Vec<Message>, pub editor: Entity<TextInput>, pub updated: SystemTime,
    pub last_usage:Option<UsageSnapshot>, pub effort:Option<String>, pub created:SystemTime, pub usage: u64, pub input_tokens: u64, pub output_tokens: u64, pub scroll: ScrollHandle,
    pub runtime: Runtime, pub busy: bool, pub approval: Option<ApprovalRequest>,
    pending: Option<String>,
    active_turn: Option<String>,
    pub tty_view: Option<Entity<TerminalView>>,
    opened: bool,
}
pub enum Runtime { Codex(CodexSession), Pty(TerminalSession), Failed }
pub struct Station {
    pub projects: Vec<Project>, pub selected: Option<usize>, pub prefs: Prefs,
    pub surface: Surface, pub underneath: Surface, pub sidebar: bool, pub resizing: bool,
    restoring: bool, pub split_height: f32, pub split_drag: bool,
    pub focus: FocusHandle, pub utility: FocusHandle, pub settings_tab: usize, pub usage_view: Option<Entity<crate::usage::UsageView>>,pub palette:Entity<TextInput>, pub status: String,
    pub search:Entity<TextInput>,pub font_query:Entity<TextInput>,pub picking_font:bool,pub font_names:Vec<String>,pub preview_theme:Option<String>,pub agent_paths:Vec<(Kind,Option<PathBuf>)>,pub wheel_index:usize,pub index_zoom:usize,pub telemetry:crate::chrome::Telemetry, last_sample:Instant, pub origin:Point<Pixels>,
    pub since: Instant, pub burst: Option<(Instant, Point<Pixels>)>, 
    pub follow: bool, pub animation_start: Instant, pub closing: bool, pub dismissed_suggestion: Option<String>,
}
impl Station {
    pub fn new(explicit:Option<PathBuf>, w:&mut Window, cx:&mut Context<Self>)->Self {
        let saved=Layout::load();
        let palette=cx.new(|cx|TextInput::new(InputMode::Composer,"搜索命令或快捷键",cx));
        cx.subscribe_in(&palette,w,|s,_,ev,w,cx|match ev {InputEvent::Changed=>cx.notify(),InputEvent::SelectionChanged=>{},InputEvent::Submit(query)=>{
            if let Some((_,act,_))=s.commands(query).first(){s.command(*act,w,cx);}
        }}).detach();
        let search=cx.new(|cx|TextInput::new(InputMode::Composer,"筛选项目或会话",cx));
        let font_query=cx.new(|cx|TextInput::new(InputMode::Composer,"搜索已安装字体",cx));
        for e in [&search,&font_query] {cx.subscribe(e,|_,_,ev,cx|if matches!(ev,InputEvent::Changed){cx.notify()}).detach();}
        let mut font_names=cx.text_system().all_font_names();font_names.retain(|n|!n.starts_with('.'));font_names.sort();font_names.dedup();
        let mut state=Self {
            search,font_query,picking_font:false,font_names,preview_theme:None,agent_paths:vec![],wheel_index:0,index_zoom:100,telemetry:Default::default(),last_sample:Instant::now()-Duration::from_secs(2),origin:point(px(0.),px(0.)),
            projects:vec![],selected:None,prefs:saved.prefs,surface:Surface::Chat,underneath:Surface::Chat,
            restoring:true,split_height:225.,split_drag:false,sidebar:true,resizing:false,focus:cx.focus_handle(),utility:cx.focus_handle(),settings_tab:0,usage_view:None,palette,status:String::new(),
            since:Instant::now(),burst:None,follow:true,animation_start:Instant::now(),closing:false,dismissed_suggestion:None,
        };
        state.prefs.sidebar_width=state.prefs.sidebar_width.clamp(176.,540.);
        if state.prefs.restore_workspace {
        for path in saved.projects { if path.is_dir(){ state.add_project(path,w,cx); } }

        for record in saved.tabs {
            let Some(p)=state.projects.iter().position(|p|p.path==record.path) else {continue};
            state.selected=Some(p);
            for saved in record.entries {
                state.create(saved.kind,saved.thread,w,cx);
                if let Some(t)=state.tab_mut(){t.title=saved.title;}
            }
            state.projects[p].selected=record.active.filter(|i|*i<state.projects[p].tabs.len());
        }
        }
        let startup=explicit.or_else(||state.prefs.restore_workspace.then_some(saved.selected).flatten());
        state.detect_agents();
        state.restoring=false;
        if let Some(path)=startup.filter(|p|p.is_dir()){state.add_project(path,w,cx);}
        if let Some(p)=state.selected { state.start_browser(p); }
        state.focus_chat(w,cx);
        cx.spawn_in(w,async move |handle,cx| {
            loop {
                let wait=handle.update_in(cx,|s,w,cx| {
                    s.poll(cx);
                    if w.is_window_active() && s.last_sample.elapsed()>=Duration::from_secs(2){s.telemetry.sample();s.last_sample=Instant::now();cx.notify();}
                    let frame = s.burst.is_some_and(|(t,_)|t.elapsed()<Duration::from_millis(390)) ||
                        s.closing || (s.surface!=Surface::Chat && s.animation_start.elapsed()<Duration::from_millis(220));
                    if s.closing && s.animation_start.elapsed() >= Duration::from_millis(175) {
                        s.finish_close(w,cx);
                    }
                    if s.burst.is_some_and(|(t,_)| t.elapsed()>=Duration::from_millis(390)) {s.burst=None;cx.notify();}
                    let scene=!s.prefs.still && (s.prefs.scene!=SCENES[0] || s.surface==Surface::Overview || (s.surface==Surface::Chat && s.tab().is_none())) && w.is_window_active();
                    if frame || scene {cx.notify();}
                    if frame {16} else if s.projects.iter().any(|p|p.tabs.iter().any(|t| t.busy || matches!(t.runtime, Runtime::Pty(_)))) {35}
                    else if scene {85} else {110}
                });
                let Ok(ms)=wait else {break};
                cx.background_executor().timer(Duration::from_millis(ms)).await;
            }
        }).detach();
        state
    }
    pub fn colors(&self)->Colors {self.prefs.colors()}
    pub fn save(&mut self) {
        if self.restoring{return}
        let tabs=self.projects.iter().map(|p|ProjectTabs{
            path:p.path.clone(),active:p.selected, entries:p.tabs.iter().map(|t|SavedTab{
                kind:t.kind,title:t.title.clone(),thread:t.thread.clone(),
            }).collect(),
        }).collect();
        let layout=Layout{tabs,prefs:self.prefs.clone(),projects:self.projects.iter().map(|p|p.path.clone()).collect(),selected:self.selected.map(|i|self.projects[i].path.clone())};
        if let Err(e)=layout.save(){self.status=format!("保存工作区失败 · {e}");}
    }
    pub fn save_preferences(&mut self,cx:&mut Context<Self>){for project in &self.projects{project.files.update(cx,|f,cx|f.set_preferences(&self.prefs,cx));}self.save();cx.notify();}
    pub fn add_project(&mut self,path:PathBuf,w:&mut Window,cx:&mut Context<Self>){
        let Ok(path)=path.canonicalize() else {self.status="项目目录不存在".into();cx.notify();return};
        if !path.is_dir(){return}
        if let Some(index)=self.projects.iter().position(|p|p.path==path){self.selected=Some(index);return}
        let files=cx.new(|cx| FileWorkspace::new(path.clone(),cx));
        files.update(cx,|view,cx|view.set_preferences(&self.prefs,cx));
        cx.subscribe_in(&files,w,|s,_,e:&FileReferenceEvent,w,cx|s.reference(&e.text,w,cx)).detach();
        let first_message=cx.new(|cx|TextInput::new(InputMode::Composer,"输入第一条消息…",cx));
        cx.subscribe_in(&first_message,w,|s,_,ev,w,cx|match ev {InputEvent::Submit(text)=>s.first_send(text,w,cx),InputEvent::Changed=>cx.notify(),_=>{}}).detach();
        self.projects.push(Project{first_message,branch:None,folded:false,file_names:vec![],path:path.clone(),files,tabs:vec![],selected:None,split:None,history:vec![],browser:None,history_error:None});
        let owner=self.projects.len()-1;
        cx.spawn(async move |entity,cx| {
            let names=cx.background_executor().spawn(async move {
                let branch=std::process::Command::new("/usr/bin/git").arg("-C").arg(&path).args(["rev-parse","--abbrev-ref","HEAD"]).output().ok().filter(|o|o.status.success()).and_then(|o|String::from_utf8(o.stdout).ok()).map(|s|s.trim().to_string());
                let mut list=Vec::new();
                let mut dirs=vec![path.clone()];
                while let Some(dir)=dirs.pop() {
                    for e in std::fs::read_dir(dir).into_iter().flatten().flatten(){
                        let name=e.file_name();let name=name.to_string_lossy();
                        if name.starts_with('.') || ["target","node_modules","dist","build"].contains(&name.as_ref()){continue}
                        let full=e.path(); let Ok(ty)=e.file_type() else {continue};
                        if ty.is_dir(){dirs.push(full);}else if ty.is_file(){if let Ok(rel)=full.strip_prefix(&path){list.push(rel.to_string_lossy().into_owned());}}
                        if list.len()>=3000 {break;}
                    }
                    if list.len()>=3000 {break;}
                }
                list.sort();(list,branch)
            }).await;
            let _=entity.update(cx,|s,cx|{s.projects[owner].file_names=names.0;s.projects[owner].branch=names.1;cx.notify();});
        }).detach();
        self.selected=Some(self.projects.len()-1);
    }
    pub fn choose(&mut self,w:&mut Window,cx:&mut Context<Self>){
        let paths=cx.prompt_for_paths(PathPromptOptions{files:false,directories:true,multiple:false,prompt:Some("打开项目".into())});
        cx.spawn_in(w,async move |entity,cx| {
            if let Ok(Ok(Some(list)))=paths.await && let Some(path)=list.into_iter().next() {
                let _=entity.update_in(cx,|s,w,cx|{
                    s.add_project(path,w,cx);
                    if let Some(p)=s.selected{s.start_browser(p);}
                    s.surface=Surface::Chat;s.closing=false;s.save();s.focus_chat(w,cx);cx.notify();
                });
            }
        }).detach();
    }
    pub fn new_project(&mut self,w:&mut Window,cx:&mut Context<Self>){
        let base=self.selected.and_then(|p|self.projects[p].path.parent().map(PathBuf::from)).or_else(||std::env::var_os("HOME").map(PathBuf::from)).unwrap_or_else(||PathBuf::from("/"));
        let path=cx.prompt_for_new_path(&base,Some("新项目"));
        cx.spawn_in(w,async move|view,cx|{if let Ok(Ok(Some(path)))=path.await {
            let _=view.update_in(cx,|s,w,cx|match std::fs::create_dir(&path){
                Ok(())=>{s.add_project(path,w,cx);s.create(Kind::Codex,None,w,cx);s.save();},
                Err(e)=>{s.status=e.to_string();cx.notify();}
            });
        }}).detach();
    }
    pub fn commands(&self,q:&str)->Vec<(&'static str,&'static str,&'static str)>{
        [("新建 Codex 会话","new","⌘N"),("打开项目","open","⇧⌘O"),("新建项目","project","⇧⌘N"),("会话总览","overview","⇧⌘M"),("用量","usage","⇧⌘U"),("文件","files","⌘O"),("Claude Code","claude","⇧⌘C"),("Shell","shell","⌘T"),("Codex CLI","cli","⇧⌘T"),("分屏终端","split","⇧⌘J"),("提示词足迹","prompts","⌘D"),("设置","settings","⌘,")].into_iter().filter(|(name,id,key)|format!("{name} {id} {key}").to_lowercase().contains(&q.to_lowercase())).collect()
    }
    pub fn command(&mut self,cmd:&str,w:&mut Window,cx:&mut Context<Self>){
        match cmd{"open"=>self.choose(w,cx),"project"=>self.new_project(w,cx),"overview"=>self.open(Surface::Overview,w,cx),
        "usage"=>self.open(Surface::Usage,w,cx),"files"=>self.open(Surface::Files,w,cx),"settings"=>self.open(Surface::Settings,w,cx),"prompts"=>self.open(Surface::Prompts,w,cx),
        "split"=>self.split(w,cx),"cli"=>self.create(Kind::Cli,None,w,cx),"claude"=>self.create(Kind::Claude,None,w,cx),"shell"=>self.create(Kind::Shell,None,w,cx),_=>self.create(Kind::Codex,None,w,cx)}
    }
    pub fn select_project(&mut self,p:usize,w:&mut Window,cx:&mut Context<Self>){
        self.selected=Some(p);self.start_browser(p);self.save();self.open(Surface::Chat,w,cx);
    }
    pub fn start_browser(&mut self,p:usize){
        if self.projects[p].browser.is_some(){return}
        match open_codex(&self.projects[p].path) {
            Ok(server)=>{self.projects[p].browser=Some(server);self.projects[p].history_error=None;}
            Err(e)=>self.projects[p].history_error=Some(e.to_string()),
        }
    }
    pub fn tab(&self)->Option<&Tab> {let p=self.projects.get(self.selected?)?;p.tabs.get(p.selected?)}
    pub fn tab_mut(&mut self)->Option<&mut Tab> {let p=self.projects.get_mut(self.selected?)?;p.tabs.get_mut(p.selected?)}
    pub fn first_send(&mut self,text:&str,w:&mut Window,cx:&mut Context<Self>){
        let Some(p)=self.selected else{return};
        if text.trim().is_empty(){return}
        self.create(Kind::Codex,None,w,cx);
        if let Some(tab)=self.tab(){tab.editor.update(cx,|e,cx|e.set_text(text,cx));}
        self.submit(text.to_owned(),w,cx);
        self.projects[p].first_message.update(cx,|e,cx|e.set_text("",cx));
    }
    pub fn detect_agents(&mut self){self.agent_paths=WHEEL.into_iter().map(|k|(k,executable(k).ok())).collect();}
    pub fn focus_chat(&self,w:&mut Window,cx:&mut Context<Self>){
        if let Some(t)=self.tab().filter(|t|t.kind==Kind::Codex) {t.editor.focus_handle(cx).focus(w,cx);}
        else if let Some(view)=self.tab().and_then(|t|t.tty_view.as_ref()){view.focus_handle(cx).focus(w,cx);}else if let Some(p)=self.selected{self.projects[p].first_message.focus_handle(cx).focus(w,cx);}else {self.focus.focus(w,cx);}
    }
    pub fn open(&mut self,surface:Surface,w:&mut Window,cx:&mut Context<Self>){
        if surface==Surface::Launcher{self.wheel_index=0;}
        if surface==Surface::Settings {self.settings_tab=0;self.picking_font=false;self.preview_theme=None;}
        if surface==Surface::Usage {
            let projects=self.projects.iter().map(|p|p.path.clone()).collect();let c=self.colors();
            if let Some(view)=&self.usage_view{view.update(cx,|v,cx|v.refresh(projects,c,cx));}
            else{self.usage_view=Some(cx.new(|cx|crate::usage::UsageView::new(projects,c,cx)));}
        }
        if surface==Surface::Overview {
            for p in 0..self.projects.len() { self.start_browser(p); }
        }
        self.closing=false;self.animation_start=Instant::now();
        if !matches!(surface,Surface::Files|Surface::Chat) {
            if matches!(self.surface,Surface::Files|Surface::Chat) {self.underneath=self.surface;}
            if surface==Surface::Commands{self.palette.update(cx,|e,cx|e.set_text("",cx));self.palette.focus_handle(cx).focus(w,cx);}else{self.utility.focus(w,cx);}
        } else {self.underneath=surface;}
        self.surface=surface;
        if surface==Surface::Chat {self.focus_chat(w,cx);}
        cx.notify();
    }
    pub fn toggle(&mut self,s:Surface,w:&mut Window,cx:&mut Context<Self>){
        if self.surface==s && !self.closing {self.dismiss(w,cx);} else {self.open(s,w,cx);}
    }
    pub fn dismiss(&mut self,w:&mut Window,cx:&mut Context<Self>){
        if self.surface==Surface::Chat {return}
        if self.surface==Surface::Files {self.open(Surface::Chat,w,cx);return}
        if self.prefs.still { self.finish_close(w,cx); } else {self.closing=true;self.animation_start=Instant::now();cx.notify();}
    }
    fn finish_close(&mut self,w:&mut Window,cx:&mut Context<Self>){self.closing=false;self.open(self.underneath,w,cx);}
    pub fn select_tab(&mut self,p:usize,t:usize,w:&mut Window,cx:&mut Context<Self>){
        let fade=self.surface==Surface::Overview;
        self.selected=Some(p);self.projects[p].selected=Some(t);self.dismissed_suggestion=None;self.save();
        if fade {
            self.underneath=Surface::Chat;
            // Return keyboard ownership on click even while the overlay is fading.
            self.focus_chat(w,cx);self.dismiss(w,cx);
        } else { self.open(Surface::Chat,w,cx); }
    }
    pub fn step(&mut self,dir:isize,w:&mut Window,cx:&mut Context<Self>){
        if let Some(p)=self.selected && !self.projects[p].tabs.is_empty(){
            let i=(self.projects[p].selected.unwrap_or(0) as isize+dir).rem_euclid(self.projects[p].tabs.len() as isize) as usize;
            self.select_tab(p,i,w,cx);
        }
    }
    pub fn create(&mut self,kind:Kind,history:Option<String>,w:&mut Window,cx:&mut Context<Self>){
        let Some(p)=self.selected else { self.choose(w,cx);return };
        if let Some(id)=&history && let Some(t)=self.projects[p].tabs.iter().position(|t|t.thread.as_ref()==Some(id)){
            self.select_tab(p,t,w,cx);return;
        }
        let index=self.projects[p].tabs.len();
        let editor=cx.new(|cx| TextInput::new(InputMode::Composer,"输入消息，@ 引用文件，/ 选择命令",cx));
        cx.subscribe_in(&editor,w,move |s,emitter,ev,w,cx|match ev {
            InputEvent::Submit(text) if s.tab().is_some_and(|t| t.editor==*emitter)=>s.submit(text.clone(),w,cx),
            InputEvent::Changed=>{cx.notify();}, _=>{}
        }).detach();
        let dir=self.projects[p].path.clone();
        let result=if kind==Kind::Codex { open_codex(&dir).map(Runtime::Codex) } else {open_terminal(kind,&dir).map(Runtime::Pty)};
        let (runtime,status)=match result {Ok(r)=>(r, if kind==Kind::Codex{"连接中".into()}else{"运行中".into()}),Err(e)=>(Runtime::Failed,e.to_string())};
        let title=if let Some(t)=history.as_ref().and_then(|id|self.projects[p].history.iter().find(|t|t.id==*id)){t.title.clone()}else{format!("{} · {}",kind.name(),index+1)};
        let tty_view=if let Runtime::Pty(tty)=&runtime{Some(cx.new(|cx|TerminalView::new(tty.clone(),cx)))}else{None};
        self.projects[p].tabs.push(Tab{kind,title,status,thread:history,rows:vec![],model:String::new(),editor,last_usage:None,effort:None,created:SystemTime::now(),usage:0,input_tokens:0,output_tokens:0,updated:SystemTime::now(),busy:false,runtime,scroll:ScrollHandle::new(),approval:None,pending:None,active_turn:None,opened:false,tty_view});
        self.select_tab(p,index,w,cx);
    }
    pub fn close_tab(&mut self,w:&mut Window,cx:&mut Context<Self>){
        let Some(p)=self.selected else{return};
        let Some(id)=self.projects[p].selected else{return};
        let project=&mut self.projects[p];
        let tab=project.tabs.remove(id);
        match tab.runtime {Runtime::Codex(s)=>s.close(),Runtime::Pty(t)=>t.close(),Runtime::Failed=>{}}
        project.split=project.split.and_then(|i|if i==id {None} else {Some(if i>id{i-1}else{i})});
        project.selected=if project.tabs.is_empty(){None}else{Some(id.min(project.tabs.len()-1))};
        if let Some(browser)=&project.browser {let _=browser.list_threads(100,None);}
        self.save();self.open(Surface::Chat,w,cx);
    }
    pub fn split(&mut self,w:&mut Window,cx:&mut Context<Self>){
        let Some(p)=self.selected else {self.choose(w,cx);return};
        if self.projects[p].split.take().is_none(){
            let prev=self.projects[p].selected;
            let shell=self.projects[p].tabs.iter().enumerate().find(|(i,t)|Some(*i)!=prev && t.kind==Kind::Shell).map(|(i,_)|i);
            let idx=if shell.is_some(){shell}else{ self.create(Kind::Shell,None,w,cx);self.projects[p].selected };
            self.projects[p].split=idx;
            self.projects[p].selected=prev;
        }
        self.save();self.open(Surface::Chat,w,cx);
    }
    pub fn reference(&mut self,text:&str,w:&mut Window,cx:&mut Context<Self>){
        if self.tab().is_none_or(|t|t.kind!=Kind::Codex){self.create(Kind::Codex,None,w,cx);}
        if let Some(tab)=self.tab(){tab.editor.update(cx,|e,cx| {let prefix=e.text();e.set_text(format!("{}{}{} ",prefix,if prefix.is_empty()||prefix.ends_with(char::is_whitespace){""}else{" "},text),cx);});}
        self.open(Surface::Chat,w,cx);
    }
    pub fn pulse(&mut self,event:&ClickEvent,cx:&mut Context<Self>){self.origin=event.position();if !self.prefs.still { self.burst=Some((Instant::now(),event.position()));cx.notify(); }}
}

pub fn executable(kind:Kind)->anyhow::Result<PathBuf>{
    use std::os::unix::fs::PermissionsExt;
    let env_key=kind.env_key();
    let names:&[&str]=match kind{Kind::Codex|Kind::Cli=>&["codex"],Kind::Claude=>&["claude"],Kind::Shell=>&["zsh"],Kind::Kimi=>&["kimi","kimi-cli"],Kind::Grok=>&["grok","grok-cli"],Kind::Antigravity=>&["agy","antigravity-cli"]};
    let valid=|p:&Path| p.metadata().is_ok_and(|m|m.is_file() && m.permissions().mode()&0o111!=0);
    if let Some(path)=std::env::var_os(env_key) {
        let path=PathBuf::from(path);
        anyhow::ensure!(valid(&path),"{env_key} 路径无法执行");
        return Ok(path)
    }
    if kind==Kind::Shell && let Some(path)=std::env::var_os("SHELL").map(PathBuf::from).filter(|p|valid(p)){return Ok(path)}
    let mut dirs:Vec<_>=std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    dirs.extend(["/opt/homebrew/bin","/usr/local/bin","/usr/bin","/bin"].map(PathBuf::from));
    if let Some(home)=std::env::var_os("HOME").map(PathBuf::from){
        dirs.extend([".local/bin",".volta/bin",".cargo/bin",".npm-global/bin",".asdf/shims",".bun/bin",".kimi/bin",".antigravity/bin"].map(|d|home.join(d)));
        if let Ok(entries)=std::fs::read_dir(home.join(".nvm/versions/node")){
            let mut versions:Vec<_>=entries.flatten().map(|e|e.path().join("bin")).collect();versions.sort();dirs.extend(versions.into_iter().rev());
        }
    }
    let mut candidates=dirs.iter().flat_map(|d|names.iter().map(move|n|d.join(n))).collect::<Vec<_>>();
    if matches!(kind,Kind::Codex|Kind::Cli){for app in [Some(PathBuf::from("/Applications")),std::env::var_os("HOME").map(|h|PathBuf::from(h).join("Applications"))].into_iter().flatten(){candidates.push(app.join("Codex.app/Contents/Resources/codex"));candidates.push(app.join("ChatGPT.app/Contents/Resources/codex-cli/CodexCLI.app/Contents/MacOS/codex"));}}
    candidates.into_iter().find(|p|valid(p)).ok_or_else(||anyhow::anyhow!("未找到 {}",kind.name()))
}
fn open_codex(dir:&Path)->anyhow::Result<CodexSession>{CodexSession::open(dir,Some(executable(Kind::Codex)?))}
fn open_terminal(kind:Kind,dir:&Path)->anyhow::Result<TerminalSession>{
    let term=match kind {Kind::Claude=>TerminalKind::ClaudeCode,Kind::Shell=>TerminalKind::Shell,_=>TerminalKind::CodexCli};
    let exe=executable(kind)?;
    let args=if kind==Kind::Shell {vec!["-l".into()]}else{vec![]};
    TerminalSession::spawn(term,dir,exe,&args,TerminalSize::default())
}
const COMMANDS:&[&str]=&["/new","/status","/diff","/review","/model","/compact"];
impl Station {
    pub fn suggestions(&self,draft:&str)->Vec<String>{
        if draft.starts_with('/') && !draft.contains(char::is_whitespace){
            return COMMANDS.iter().filter(|s|s.starts_with(draft)).map(|s|s.to_string()).collect();
        }
        if let Some(query)=draft.split_whitespace().last().and_then(|t|t.strip_prefix('@')) && !draft.ends_with(char::is_whitespace) && let Some(p)=self.selected {
            self.projects[p].file_names.iter().filter(|s|s.to_lowercase().contains(&query.to_lowercase())).take(8).map(|s|format!("@{s}")).collect()
        }else{vec![]}
    }
    pub fn pick_suggestion(&mut self,choice:&str,w:&mut Window,cx:&mut Context<Self>){
        if choice.starts_with('/') {self.submit(choice.into(),w,cx);return;}
        if let Some(t)=self.tab(){t.editor.update(cx,|e,cx|{
            let before=e.text().rsplit_once('@').map_or("",|(p,_)|p);
            let file=choice.trim_start_matches('@');
            let token=if file.contains(char::is_whitespace){format!("@\"{}\" ",file.replace('"',"\\\""))}else{format!("{choice} ")};
            e.set_text(format!("{before}{token}"),cx);
        });t.editor.focus_handle(cx).focus(w,cx);}
    }
    pub fn send_or_stop(&mut self,w:&mut Window,cx:&mut Context<Self>){
        let Some(t)=self.tab() else{return};
        if t.busy {
            if let (Runtime::Codex(s),Some(id),Some(turn))=(&t.runtime,&t.thread,&t.active_turn) && let Err(e)=s.cancel(id,turn){self.status=e.to_string();cx.notify();}
        }else{self.submit(t.editor.read(cx).text().to_owned(),w,cx);}
    }
    pub fn submit(&mut self,text:String,w:&mut Window,cx:&mut Context<Self>){
        let trimmed=text.trim();if trimmed.is_empty(){return}
        if matches!(trimmed,"/new"|"/status"|"/diff") {
            if let Some(t)=self.tab(){t.editor.update(cx,|e,cx|e.set_text("",cx));}
            match trimmed{"/new"=>self.create(Kind::Codex,None,w,cx),"/status"=>self.open(Surface::Usage,w,cx),_=>{
                if let Some(p)=self.selected{self.projects[p].files.update(cx,|f,cx|f.set_tab(crate::files::FilesTab::Git,cx));}
                self.open(Surface::Files,w,cx);
            }}return;
        }
        let Some(t)=self.tab_mut() else{return};
        if t.busy{return}
        if matches!(t.runtime,Runtime::Failed){self.status=t.status.clone();cx.notify();return}
        if !t.opened{
            t.pending=Some(text);
            t.status="等待连接后发送".into();cx.notify();return;
        }
        if t.transmit(&text,cx).is_err(){cx.notify();return}
        self.dismissed_suggestion=None;cx.notify();
    }
    pub fn approve(&mut self,yes:bool,cx:&mut Context<Self>){
        if let Some(t)=self.tab_mut() && let Runtime::Codex(s)=&t.runtime && let Some(a)=&t.approval{
            match s.respond_approval(a,yes){Ok(())=>{t.approval=None;t.status="执行中".into();},Err(e)=>t.status=e.to_string()}
            cx.notify();
        }
    }
    fn poll(&mut self,cx:&mut Context<Self>){
        let mut changed=false;
        let mut persist=false;
        for (pidx,p) in self.projects.iter_mut().enumerate(){
            if let Some(server)=&p.browser{
                for ev in server.poll(){
                    match ev {
                        RuntimeEvent::Ready{..}=>{let _=server.list_threads(100,None);}
                        RuntimeEvent::History(rows)=>{p.history=rows.into_iter().filter(|r|r.cwd.as_deref().is_none_or(|cwd|cwd==p.path)).collect();changed=true;}
                        RuntimeEvent::Response{error:Some(err),..}|RuntimeEvent::Error(err)=>{p.history_error=Some(err);changed=true;}
                        _=>{}
                    }
                }
            }
            for (ti,t) in p.tabs.iter_mut().enumerate(){
                let current=self.selected==Some(pidx) && p.selected==Some(ti);
                match &t.runtime {
                    Runtime::Codex(server)=>{
                        let events=server.poll();
                        let needs_scroll=!events.is_empty();
                        for ev in events {if matches!(ev,RuntimeEvent::ThreadOpened(_)){persist=true;} t.apply(ev,cx);changed=true;}
                        if current && self.follow && needs_scroll {t.scroll.scroll_to_bottom();}
                    }
                    Runtime::Pty(term)=>{
                        let events=term.poll();
                        if !events.is_empty(){
                            t.updated=SystemTime::now();changed=true;
                            for ev in events {match ev{
                                TerminalEvent::Exited(code)=>t.status=format!("已退出 · {}",code.unwrap_or_default()),
                                TerminalEvent::Error(err)=>t.status=err,_=>{}
                            }}
                            if let Some(v)=&t.tty_view {v.update(cx,|_,cx|cx.notify());}
                        }
                    }
                    Runtime::Failed=>{}
                }
            }
        }
        if changed {cx.notify();}
        if persist {self.save();}
    }
}
impl Tab {
    fn upsert(&mut self,id:String,role:&str,text:String,append:bool){
        if text.is_empty(){return}
        if let Some(m)=self.rows.iter_mut().rev().find(|m|m.id==id){
            if append {m.body.push_str(&text);}else{m.body=text;}
        }else{self.rows.push(Message{id,role:role.into(),body:text});}
        self.updated=SystemTime::now();
    }
    fn transcript_item(&mut self, item: &serde_json::Value, turn_id: Option<&str>) {
        let Some(item_id) = item["id"].as_str().filter(|id| !id.is_empty()) else {
            return;
        };
        let id = turn_id.map_or_else(|| item_id.to_owned(), |turn| format!("{turn}:{item_id}"));
        let extract = |key: &str| item.get(key).and_then(|value| value.as_str()).unwrap_or("").to_owned();
        let text_parts = |key: &str| {
            item[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|part| !matches!(part["type"].as_str(), Some("skill" | "mention")))
                .filter_map(|part| {
                    part.as_str()
                        .or_else(|| part["text"].as_str())
                        .or_else(|| part["path"].as_str())
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let tail = |value: &str| {
            let mut chars = value.chars().rev().take(64 * 1024).collect::<Vec<_>>();
            chars.reverse();
            let text = chars.into_iter().collect::<String>();
            if text.len() < value.len() {
                format!("…\n{text}")
            } else {
                text
            }
        };
        let status = extract("status");
        let mut activity = None;
        let (role, body) = match item["type"].as_str().unwrap_or_default() {
            "userMessage" => {
                let body = text_parts("content");
                let body = if body.is_empty() {
                    item["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|part| {
                            let name = part["name"].as_str()?;
                            Some(format!("{}{}", if part["type"] == "mention" { "@" } else { "$" }, name))
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                } else {
                    body
                };
                ("user", body)
            }
            "agentMessage" | "plan" => ("assistant", extract("text")),
            "reasoning" => ("reasoning", text_parts("summary")),
            "commandExecution" => {
                let raw = extract("command");
                let action = item["commandActions"]
                    .as_array()
                    .and_then(|actions| (actions.len() == 1).then(|| &actions[0]))
                    .and_then(|action| action["command"].as_str());
                let command = action.filter(|value| !value.is_empty()).unwrap_or(&raw).to_owned();
                let first_line = command.lines().next().unwrap_or("");
                let exit_code = item["exitCode"]
                    .as_i64()
                    .or_else(|| item["exitCode"].as_u64().map(|value| value as i64));
                let failed = status == "failed" || status == "declined" || exit_code.is_some_and(|code| code != 0);
                let verb = if status == "inProgress" {
                    "Running"
                } else if status == "declined" {
                    "Declined"
                } else if failed {
                    "Failed"
                } else {
                    "Ran"
                };
                let display = if first_line.chars().count() > 200 {
                    format!("{} …", first_line.chars().take(200).collect::<String>())
                } else {
                    first_line.to_owned()
                };
                activity = Some(crate::transcript::Activity {
                    context: raw,
                    output: tail(&extract("aggregatedOutput")),
                    status: status.clone(),
                    exit_code,
                    command: Some(command),
                    ..Default::default()
                });
                ("tool", format!("{verb} {display}"))
            }
            "fileChange" => {
                let changes = item["changes"].as_array().into_iter().flatten().collect::<Vec<_>>();
                let paths = changes
                    .iter()
                    .filter_map(|change| change["path"].as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let diffs = changes
                    .iter()
                    .filter_map(|change| change["diff"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                activity = Some(crate::transcript::Activity {
                    context: tail(&diffs),
                    status: status.clone(),
                    ..Default::default()
                });
                (
                    "tool",
                    format!("{}{paths}", if status == "inProgress" { "Editing " } else { "File changes · " }),
                )
            }
            "subAgentActivity" => {
                let kind = extract("kind");
                let title = match kind.as_str() {
                    "started" => "Started",
                    "interacted" => "Interacted with",
                    "interrupted" => "Interrupted",
                    "completed" => "Completed",
                    _ => "Agent activity",
                };
                let path = extract("agentPath");
                activity = Some(crate::transcript::Activity {
                    status: kind,
                    agent_id: item["agentThreadId"].as_str().map(str::to_owned),
                    agent_path: (!path.is_empty()).then_some(path.clone()),
                    context: path,
                    ..Default::default()
                });
                ("tool", title.to_owned())
            }
            "collabAgentToolCall" => {
                let states = item["agentsStates"]
                    .as_object()
                    .map(|states| {
                        states
                            .iter()
                            .map(|(id, state)| {
                                [Some(id.as_str()), state["status"].as_str(), state["message"].as_str()]
                                    .into_iter()
                                    .flatten()
                                    .collect::<Vec<_>>()
                                    .join(" · ")
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let prompt = extract("prompt");
                activity = Some(crate::transcript::Activity {
                    context: tail(&format!("{prompt}{}{}", if states.is_empty() { "" } else { "\n" }, states)),
                    status: status.clone(),
                    ..Default::default()
                });
                ("tool", extract("tool"))
            }
            "mcpToolCall" | "dynamicToolCall" => {
                let server = item["server"].as_str().or_else(|| item["namespace"].as_str()).unwrap_or("");
                let tool = extract("tool");
                let arguments = item
                    .get("arguments")
                    .map(|value| serde_json::to_string_pretty(value).unwrap_or_default())
                    .unwrap_or_default();
                let result = item
                    .get("result")
                    .and_then(|value| value.get("content"))
                    .or_else(|| item.get("contentItems"));
                let output = result
                    .and_then(|value| value.as_array())
                    .into_iter()
                    .flatten()
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                let error = item["error"]["message"].as_str().unwrap_or("");
                activity = Some(crate::transcript::Activity {
                    context: tail(&arguments),
                    output: tail(&format!("{output}{}{}", if output.is_empty() || error.is_empty() { "" } else { "\n" }, error)),
                    status: status.clone(),
                    ..Default::default()
                });
                (
                    "tool",
                    [server, tool.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" / "),
                )
            }
            "webSearch" => ("tool", format!("网页搜索 · {}", extract("query"))),
            "imageView" => ("tool", format!("查看图片 · {}", extract("path"))),
            "enteredReviewMode" => (
                "tool",
                format!("进入审查模式 · {}", item["review"].as_str().unwrap_or("工作区变更")),
            ),
            "exitedReviewMode" => ("assistant", item["review"].as_str().unwrap_or("审查已完成。").to_owned()),
            "contextCompaction" => ("tool", "压缩会话上下文".to_owned()),
            _ => return,
        };
        if role == "user" && self.title.starts_with("Codex ·") && !body.is_empty() {
            self.title = body.lines().next().unwrap_or("").chars().take(56).collect();
        }
        if let Some(previous) = self
            .rows
            .iter()
            .rev()
            .find(|message| message.id == id)
            .and_then(|message| message.activity.clone())
        {
            if let Some(current) = activity.as_mut() {
                if current.output.is_empty() {
                    current.output = previous.output;
                }
                if current.context.is_empty() {
                    current.context = previous.context;
                }
                if current.agent_id.is_none() {
                    current.agent_id = previous.agent_id;
                }
                if current.agent_path.is_none() {
                    current.agent_path = previous.agent_path;
                }
            }
        }
        if body.is_empty() && activity.is_none() {
            return;
        }
        self.upsert(id.clone(), role, body, false);
        if let Some(message) = self.rows.iter_mut().rev().find(|message| message.id == id) {
            message.activity = activity;
        }
    }
    fn transmit(&mut self,text:&str,cx:&mut Context<Station>)->anyhow::Result<()> {
        let Runtime::Codex(s)=&self.runtime else{return Ok(())};
        let Some(id)=&self.thread else{return Ok(())};
        let result=match text.trim() {
            "/review"=>s.start_review(id), "/compact"=>s.compact_thread(id), "/model"=>s.list_models(),
            _=>s.send_message(id,text,&[],&[]),
        };
        match result{
            Ok(_)=>{self.busy=text.trim()!="/model";self.status=if self.busy{"执行中".into()}else{"就绪".into()};self.editor.update(cx,|e,cx|e.set_text("",cx));Ok(())}
            Err(err)=>{self.status=err.to_string();Err(err)}
        }
    }
    fn apply(&mut self,event:RuntimeEvent,cx:&mut Context<Station>){
        let Runtime::Codex(server)=&self.runtime else{return};
        match event{
            RuntimeEvent::Ready{..}=>{
                let result=if let Some(id)=&self.thread{server.resume_thread(id,"on-request","workspace-write")}else{server.start_thread("on-request","workspace-write")};
                if let Err(err)=result{self.status=err.to_string();}
            }
            RuntimeEvent::ThreadOpened(row)=>{
                self.thread=Some(row.id);self.opened=true;self.status="就绪".into();
                if let Some(m)=row.model {self.model=m;}
                if !row.title.is_empty()&&row.title!="Codex 会话"{self.title=row.title;}
                if let Some(turns)=row.raw["turns"].as_array(){for turn in turns {let turn_id=turn["id"].as_str();for item in turn["items"].as_array().into_iter().flatten(){self.transcript_item(item,turn_id);}}}
                if let Some(queued)=self.pending.take() && self.editor.read(cx).text()==queued {let _=self.transmit(&queued,cx);}
            }
            RuntimeEvent::AssistantDelta{turn_id,item_id,text}=>self.upsert(format!("{turn_id}:{item_id}"),"assistant",text,true),
            RuntimeEvent::ToolOutput{turn_id,item_id,text,..}=>{
                let id=format!("{turn_id}:{item_id}");
                if !self.rows.iter().any(|row|row.id==id){self.upsert(id.clone(),"tool","Running command".into(),false);}
                if let Some(message)=self.rows.iter_mut().rev().find(|row|row.id==id){
                    let activity=message.activity.get_or_insert_with(||crate::transcript::Activity{status:"inProgress".into(),..Default::default()});
                    activity.output.push_str(&text);
                    let mut chars=activity.output.chars().rev().take(64*1024).collect::<Vec<_>>();chars.reverse();
                    activity.output=chars.into_iter().collect();
                }
            },
            RuntimeEvent::ItemStarted(event)|RuntimeEvent::ItemUpdated(event)|RuntimeEvent::ItemCompleted(event)=>self.transcript_item(&event.raw,event.turn_id.as_deref()),
            RuntimeEvent::Message{role,item_id,text,..}=>{if item_id=="thread-name"{self.title=text;}else{self.upsert(item_id,&role,text,false);}}
            RuntimeEvent::Approval(a)=>{self.status="等待审批".into();self.approval=Some(a);}
            RuntimeEvent::ApprovalResolved{request_id}=>{if self.approval.as_ref().is_some_and(|a|a.rpc_id==request_id){self.approval=None;}}
            RuntimeEvent::TurnStarted{turn_id,..}=>{self.active_turn=Some(turn_id);self.busy=true;self.status="执行中".into();}
            RuntimeEvent::TurnCompleted{turn_id,status,raw}=>{
                self.active_turn=None;self.busy=false;self.status=match status.as_deref(){Some("interrupted")=>"已中断",Some("failed")=>"失败",_=>"就绪"}.into();
                if status.as_deref()==Some("interrupted"){
                    let prefix=format!("{turn_id}:");
                    for row in self.rows.iter_mut().filter(|row|row.id.starts_with(&prefix)){
                        if let Some(activity)=row.activity.as_mut() && activity.status=="inProgress"{
                            activity.status="interrupted".into();
                            if row.body.starts_with("Running "){row.body.replace_range(.."Running".len(),"Interrupted");}
                        }
                    }
                    let id=format!("{turn_id}:interrupt");
                    self.upsert(id,"interrupted","Conversation interrupted - use /feedback if something went wrong".into(),false);
                }else if status.as_deref()==Some("failed"){
                    let error=raw["turn"]["error"]["message"].as_str().unwrap_or("本次运行失败。").to_owned();
                    self.upsert(format!("{turn_id}:error"),"error",error,false);
                }
            }
            RuntimeEvent::Usage(u)=>{self.usage=u.total;self.input_tokens=u.input.unwrap_or(0);self.output_tokens=u.output.unwrap_or(0);}
            RuntimeEvent::Response{method,result,error,..}=>{
                if let Some(err)=error{
                    if method=="thread/resume"&&err.to_lowercase().contains("already has an active writer"){
                        self.opened=true;self.status="只读 · 跟随外部会话".into();
                        if let Some(id)=self.thread.clone(){let _=server.read_thread(&id,true);}
                    }else{
                        self.status=err.clone();self.busy=false;self.pending=None;self.upsert(format!("error-{}",self.rows.len()),"error",err,false);
                    }
                }
                else if let Some(value)=result{
                    if method=="thread/start"||method=="thread/resume"{
                        if let Some(model)=value["model"].as_str(){self.model=model.into();}
                        if method=="thread/resume" && self.rows.is_empty() && let Some(id)=&self.thread {let _=server.list_turns(id,100,None);}
                    } else if method=="thread/read"{
                        if let Some(thread)=value.get("thread"){
                            if let Some(model)=thread["model"].as_str(){self.model=model.into();}
                            let turns=thread["turns"].as_array();
                            if let Some(turns)=turns{
                                for turn in turns{let turn_id=turn["id"].as_str();for item in turn["items"].as_array().into_iter().flatten(){self.transcript_item(item,turn_id);}}
                            }
                            if turns.is_none_or(|turns|turns.is_empty())&&let Some(id)=&self.thread{let _=server.list_turns(id,20,None);}
                            self.status="只读 · 跟随外部会话".into();
                            if let Some(id)=self.thread.clone(){
                                let server=server.clone();
                                cx.spawn(async move |entity,cx|{
                                    loop{
                                        cx.background_executor().timer(Duration::from_secs(1)).await;
                                        let keep_following=entity.update(cx,|station,_|{
                                            station.projects.iter().flat_map(|project|project.tabs.iter())
                                                .any(|tab|tab.thread.as_deref()==Some(&id)&&tab.status=="只读 · 跟随外部会话")
                                        }).unwrap_or(false);
                                        if !keep_following{break;}
                                        let _=server.list_turns(&id,4,None);
                                    }
                                }).detach();
                            }
                        }
                    } else if method=="thread/turns/list"{
                        for turn in value["data"].as_array().into_iter().flatten().rev(){let turn_id=turn["id"].as_str();for item in turn["items"].as_array().into_iter().flatten(){self.transcript_item(item,turn_id);}}
                    }else if method=="model/list"{
                        let models=value["data"].as_array().into_iter().flatten().filter_map(|r|r["model"].as_str()).collect::<Vec<_>>().join("\n");
                        self.upsert("models".into(),"system",models,false);
                    }
                }
            }
            RuntimeEvent::Error(e)=>{self.status=e.clone();self.busy=false;self.upsert(format!("error-{}",self.rows.len()),"error",e,false);}
            RuntimeEvent::Stderr(e)=>{if !e.trim().is_empty(){self.status=e.clone();self.upsert(format!("stderr-{}",self.rows.len()),"error",e,false);}}
            RuntimeEvent::Closed{code}=>{self.status=code.filter(|code|*code!=0).map_or_else(||"连接已关闭".into(),|code|format!("Codex 已退出 · {code}"));if code.is_some_and(|code|code!=0){self.upsert(format!("error-{}",self.rows.len()),"error",self.status.clone(),false);}self.opened=false;self.busy=false;self.runtime=Runtime::Failed;}
            _=>{}
        }
    }
}
impl Drop for Project {
    fn drop(&mut self){
        if let Some(browser)=&self.browser{browser.close();}
        for tab in &self.tabs{match &tab.runtime{Runtime::Codex(s)=>s.close(),Runtime::Pty(t)=>t.close(),Runtime::Failed=>{}}}
    }
}
