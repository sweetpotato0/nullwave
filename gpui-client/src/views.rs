use crate::{*, appearance::*,station::{Station,Surface,Kind,Runtime,Tab},storage::display_name,transcript::message};
use gpui::{prelude::*,*};
use std::time::Duration;
use crate::{chrome::{icon,keycap},workspace_view::{signal,tool},station::WHEEL};

pub(crate) fn glyph(kind:Kind,c:Colors,side:f32)->AnyElement {
    match kind {
        Kind::Codex|Kind::Cli|Kind::Claude=>svg().path(if kind==Kind::Claude{"claude.svg"}else{"codex.svg"}).text_color(if kind==Kind::Claude{c.amber}else{c.accent}).size(px(side)).into_any_element(),
        k=>{let (name,tint)=match k{Kind::Shell=>("terminal.fill",0x8ee7ce),Kind::Kimi=>("moon.stars.fill",0x9cd7ff),Kind::Grok=>("bolt.fill",0xf3dfa0),_=>("triangle.fill",0xcab7f8)};icon(name,rgb(tint).into(),side)}
    }
}
pub(crate) fn elapsed(date:std::time::SystemTime)->String {
    let secs=date.elapsed().unwrap_or_default().as_secs();
    if secs<60 {"刚刚".into()}else if secs<3600{format!("{} 分钟",secs/60)}else if secs<86400{format!("{} 小时",secs/3600)}else{format!("{} 天",secs/86400)}
}
impl Station {
    pub(crate) fn animation_time(&self)->f32 {if self.prefs.still {0.}else{self.since.elapsed().as_secs_f32()}}
    fn tab_content(&self,t:&Tab,c:Colors,compact:bool)->Div {
        let mut content=div().flex().flex_col().gap_2();
        if let Runtime::Pty(terminal)=&t.runtime {return crate::terminal_view::preview(terminal,c);}
        if t.rows.is_empty(){
            if compact{return content.child(t.kind.name()).child(div().text_color(c.dim).child("等待第一条消息…"));}
            let project=self.selected.map(|p|display_name(&self.projects[p].path)).unwrap_or_default();
            return content.child(div().flex().items_center().gap_3().child(div().w(px(100.)).h(px(61.)).child(signal(0.))).child(div().child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child("新建对话")).child(div().text_size(px(11.)).text_color(c.dim).child(project))))
                .child(div().flex().gap_2().children(["/ 命令","@ 引用文件","⇧↵ 换行"].map(|hint|pill(hint,c.dim))));
        }
        for row in if compact {&t.rows[t.rows.len().saturating_sub(5)..]}else{&t.rows[..]}{
            content=content.child(message(row,c,compact));
        }
        content
    }
    fn chat(&self,c:Colors,cx:&mut Context<Self>)->Div {
        let Some(t)=self.tab() else{return self.home(c,cx)};
        let tty=t.kind!=Kind::Codex;
        let content=div().id("transcript").flex_1().min_h_0().min_w_0().relative().p_3()
            .font_family(self.prefs.font_family().to_owned()).font_weight(self.prefs.gpui_font_weight()).text_size(px(self.prefs.font_size)).line_height(px(self.prefs.font_size*self.prefs.line_height))
            .when(!tty,|v|v.overflow_y_scroll().track_scroll(&t.scroll))
            .child(if let Some(view)=&t.tty_view {view.clone().into_any_element()}else{self.tab_content(t,c,false).into_any_element()});

        let mut view=panel(c).size_full().relative().flex().flex_col()
            .child(div().flex_none().h(px(45.)).px(px(13.)).border_b_1().border_color(c.accent.opacity(0.5)).bg(c.panel).flex().items_center().gap(px(10.))
                .child(div().size(px(28.)).rounded(px(5.)).bg(c.raised).flex().items_center().justify_center().child(glyph(t.kind,c,18.)))
                .child(div().min_w_0().flex_1().child(div().truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(t.title.clone())).child(div().truncate().line_height(px(13.)).text_size(px(10.)).text_color(c.dim).child(self.selected.map(|p|self.projects[p].path.display().to_string()).unwrap_or_default())))
                .child(div().text_size(px(10.)).text_color(c.dim).child(t.kind.name())).child(keycap("⌘1",c)))
            .child(div().relative().min_h_0().flex_1().flex().flex_col().child(content));
        if t.busy{view=view.child(div().px_4().text_color(c.blue).text_size(px(12.)).child(format!("●  {} …",t.status)));}
        if let Some(approval)=&t.approval {
            view=view.child(div().flex().items_center().gap_3().p_3().child(div().flex_1().flex().flex_col().child(approval.title.clone()).child(div().text_xs().text_color(c.dim).child(approval.detail.clone())))
                .children([(true,"允许"),(false,"拒绝")].map(|(yes,label)|button(label,c,yes).on_click(cx.listener(move|s,_,_,cx|s.approve(yes,cx))))));
        }
        if !tty {
            let draft=t.editor.read(cx).text();
            if self.dismissed_suggestion.as_deref()!=Some(draft) {
                let choices=self.suggestions(draft);
                if !choices.is_empty(){
                    view=view.child(div().px_4().flex().gap_2().flex_wrap().children(choices.into_iter().map(|cmd|{
                        let text=cmd.clone();
                        button(cmd,c,false).on_click(cx.listener(move|s,_,w,cx|s.pick_suggestion(&text,w,cx)))
                    })));
                }
            }
            view=view.child(div().flex_none().mx(px(14.)).py(px(3.)).px(px(16.)).bg(rgb(0x101713)).rounded_lg().border_1().border_color(c.edge).flex().gap_1().items_center().child(div().font_weight(FontWeight::BOLD).text_color(c.accent).child("❯"))
                .child(div().flex_1().h(px((draft.lines().count().max(1) as f32*self.prefs.font_size*self.prefs.line_height+16.).clamp(38.,160.)))
                    .font_family(self.prefs.font_family().to_owned()).font_weight(self.prefs.gpui_font_weight()).text_size(px(self.prefs.font_size)).line_height(px(self.prefs.font_size*self.prefs.line_height)).child(t.editor.clone()))
                .when(t.busy||!draft.is_empty(),|v|v.child(tool("send",if t.busy{"stop.fill"}else{"arrow.turn.down.left"},"发送或中断",c).on_click(cx.listener(|s,e,w,cx|{s.pulse(e,cx);s.send_or_stop(w,cx);})))) );
        }
        if !tty{
            view=view.child(div().h(px(28.)).px_3().flex_none().flex().items_center().gap_3().font_family("Menlo").text_size(px(10.)).text_color(c.dim)
                .child(div().text_color(c.accent).child(t.status.clone())).child("↵ 发送 · ⇧↵ 换行").child(div().flex_1())
                .child(tool("follow","arrow.down.to.line","跟随最新输出",c).on_click(cx.listener(|s,_,_,cx|{s.follow=!s.follow;if s.follow&&let Some(t)=s.tab(){t.scroll.scroll_to_bottom();}cx.notify();})))
                .child(tool("prompt-history","clock.arrow.circlepath","提示词足迹",c).on_click(cx.listener(|s,_,w,cx|s.toggle(Surface::Prompts,w,cx)))));
        }
        view
    }
    fn overview(&self,c:Colors,w:&Window,cx:&mut Context<Self>)->Div{
        let width=f32::from(w.viewport_size().width);
        let available=width-if self.sidebar{self.prefs.sidebar_width.clamp(176.,(width-540.).clamp(176.,540.))+14.}else{8.};
        let cols=if available>=760.{2}else{1};
        let mut groups=div().flex().flex_col().gap(px(22.)).px(px(26.)).py(px(24.));
        let mut total=0;
        for (p,project) in self.projects.iter().enumerate(){
            let history=project.history.iter().filter(|row|!project.tabs.iter().any(|t|t.thread.as_ref()==Some(&row.id))).collect::<Vec<_>>();
            let count=project.tabs.len()+history.len();if count==0{continue}total+=count;
            let mut group=div().flex().flex_col().child(div().flex().items_center().gap(px(7.)).pb(px(12.)).border_b_1().border_color(c.edge)
                .child(icon("folder",c.text,15.)).child(div().font_weight(FontWeight::SEMIBOLD).child(display_name(&project.path)))
                .when_some(project.branch.clone(),|v,b|v.child(div().text_size(px(11.)).text_color(c.dim).child(b))));
            let mut grid=div().pt(px(26.)).flex().flex_col().gap(px(32.));
            for start in (0..count).step_by(cols){
                let mut row=div().flex().gap(px(30.)).w_full();
                for n in start..start+cols{
                    if n>=count {row=row.child(div().flex_1());continue}
                    let tab=project.tabs.get(n);let hist=n.checked_sub(project.tabs.len()).and_then(|h|history.get(h)).copied();
                    let id=hist.map(|t|t.id.clone());let title=tab.map(|t|t.title.clone()).or_else(||hist.map(|t|t.title.clone())).unwrap_or_default();
                    let active=self.selected==Some(p)&&project.selected==Some(n);let tint=if hist.is_some(){c.dim}else{c.accent};
                    let font_size=(self.prefs.font_size*0.64).clamp(10.,12.);
                    let mut contents=div().h(px(224.)).w_full().overflow_hidden().font_family(self.prefs.font_family().to_owned()).text_size(px(font_size)).line_height(px(font_size*1.24));
                    if let Some(t)=tab{contents=contents.child(self.tab_content(t,c,true));}else if let Some(h)=hist{
                        contents=contents.child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone())).child(div().text_color(tint).child(h.model.clone().unwrap_or_else(||"Codex".into()))).child(div().text_color(c.dim).child("历史会话 · 点击打开完整记录"));
                    }
                    let preview=div().rounded(px(11.)).border_1().border_color(c.edge.opacity(0.82)).bg(rgb(0x0c120e)).p(px(12.)).flex().flex_col().gap(px(7.))
                        .child(div().h(px(10.)).flex().items_center().gap(px(5.)).children([rgb(0xff9686).into(),c.amber,tint].map(|col|div().size(px(6.)).rounded_full().bg(col)))
                            .child(div().font_family("Menlo").text_size(px(8.)).line_height(px(10.)).text_color(c.dim).child("SESSION PREVIEW"))).child(contents);
                    let card=div().relative().id(format!("preview-{p}-{n}")).role(Role::Button).aria_label(format!("打开会话 {title}")).min_w_0().flex_1().h(px(348.)).p(px(16.)).rounded(px(14.)).border_1()
                        .border_color(if active{tint.opacity(0.9)}else{c.edge}).bg(c.panel).shadow_md().cursor_pointer().hover(move|v|v.border_color(tint).shadow_lg())
                        .flex().flex_col().gap(px(13.)).child(div().flex().items_center().gap(px(9.)).h(px(22.))
                            .child(tab.map(|t|glyph(t.kind,c,22.)).unwrap_or_else(||icon("clock.arrow.circlepath",c.dim,16.)))
                            .child(div().flex_1().truncate().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(title)).child(icon("arrow.up.right",c.dim,10.)))
                        .child(preview).child(div().flex_1()).child(div().flex().items_center().justify_between().text_size(px(10.)).line_height(px(12.)).font_family("Menlo")
                            .child(div().text_color(tint).child(tab.map(|t|format!("●  {}",t.status)).unwrap_or_else(||"历史会话".into())))
                            .child(div().text_color(c.dim).truncate().child(tab.map(|t|t.model.clone()).or_else(||hist.map(|h|h.updated_label())).unwrap_or_default())))
                        .child(orbit(self.animation_time(),n as f32*0.28,tint))
                        .on_click(cx.listener(move|s,e,w,cx|{s.pulse(e,cx);if let Some(id)=id.clone(){s.selected=Some(p);s.create(Kind::Codex,Some(id),w,cx);}else{s.select_tab(p,n,w,cx);}}));
                    row=row.child(card);
                }
                grid=grid.child(row);
            }
            group=group.child(grid);groups=groups.child(group);
        }
        if total==0{groups=groups.child(div().h(px(120.)).child(signal(0.))).child(div().text_color(c.dim).child("暂无已打开的会话"));}
        div().size_full().child(div().id("overview-scroll").size_full().overflow_y_scroll()
            .child(div().px(px(26.)).pt(px(24.)).flex().items_center().gap_2().child(div().text_size(px(30.)).line_height(px(36.)).font_weight(FontWeight::BOLD).child("会话总览")).child(div().text_size(px(22.)).text_color(c.accent).child(total.to_string())))
            .child(groups).child(div().px(px(26.)).pb(px(24.)).child(button("新建 Codex 会话",c,false).on_click(cx.listener(|s,_,w,cx|s.create(Kind::Codex,None,w,cx))))))
    }
    fn command_view(&self,c:Colors,cx:&mut Context<Self>)->Div{
        div().size_full().p_5().flex().flex_col().gap_3().child(div().h(px(42.)).rounded_lg().bg(c.base).p_2().child(self.palette.clone()))
            .children(self.commands(self.palette.read(cx).text()).into_iter().map(|(name,act,key)|button(format!("{name}    {key}"),c,false)
                .on_click(cx.listener(move|s,e,w,cx|{s.pulse(e,cx);s.command(act,w,cx);}))))
    }
    fn prompts(&self,c:Colors,cx:&mut Context<Self>)->Div {
        let mut list=div().id("prompt-history").overflow_y_scroll().flex().flex_col().gap_3();
        for (i,row) in self.tab().into_iter().flat_map(|t|t.rows.iter().filter(|r|r.role=="user")).enumerate(){
            let text=row.body.clone();
            list=list.child(div().id(("prompt",i)).p_3().rounded_md().bg(c.raised).cursor_pointer().child(text.clone()).on_click(cx.listener(move|s,_,w,cx|{
                if let Some(t)=s.tab(){t.editor.update(cx,|e,cx|e.set_text(text.clone(),cx));}
                s.open(Surface::Chat,w,cx);
            })));
        }
        div().p_5().gap_3().size_full().flex().flex_col().child(div().text_xl().child("提示词足迹")).child(list)
    }
    fn meter(&self,c:Colors,cx:&mut Context<Self>)->Div{
        let mut box_=div().flex().flex_col().gap_3().p_4();
        if let Some(t)=self.tab(){ for (key,value) in [("模型",t.model.clone()),("会话",t.thread.clone().unwrap_or_else(||t.kind.name().into())),("输入",t.input_tokens.to_string()),("输出",t.output_tokens.to_string()),("总用量",t.usage.to_string())]{
            box_=box_.child(div().flex().justify_between().gap_3().child(div().text_color(c.dim).child(key)).child(value));
        }}
        div().w(px(460.)).flex().flex_col().items_center().child(panel(c).w_full().child(box_).child(button("查看用量分析",c,true)
            .on_click(cx.listener(|s,_,w,cx|s.open(Surface::Usage,w,cx)))))
    }

}
impl Render for Station {
    fn render(&mut self,w:&mut Window,cx:&mut Context<Self>)->impl IntoElement {
        let c=self.colors();
        let overlay=!matches!(self.surface,Surface::Chat|Surface::Files);
        let is_files=self.surface==Surface::Files || (overlay && self.underneath==Surface::Files);
        let main=if is_files && let Some(p)=self.selected {
            panel(c).size_full().child(self.projects[p].files.clone())
        }else{self.chat(c,cx)};
        let mut stack=div().size_full().min_h_0().flex().flex_col().child(div().min_h_0().flex_1().flex().child(main));
        if let Some(p)=self.selected && let Some(i)=self.projects[p].split && self.projects[p].selected!=Some(i) &&
            let Some(t)=self.projects[p].tabs.get(i) && let Some(term)=&t.tty_view{
            stack=stack.child(div().h(px(7.)).cursor(CursorStyle::ResizeUpDown).on_mouse_down(MouseButton::Left,cx.listener(|s,_,_,_|s.split_drag=true)))
                .child(panel(c).h(px(self.split_height.min(f32::from(w.viewport_size().height)*0.6))).flex_none().flex().flex_col()
                    .child(div().px_3().py_1().text_xs().text_color(c.dim).child("Shell  ·  ⇧⌘J")).child(div().min_h_0().flex_1().font_family(self.prefs.font_family().to_owned()).font_weight(self.prefs.gpui_font_weight()).child(term.clone())));
        }
        let width=f32::from(w.viewport_size().width);let height=f32::from(w.viewport_size().height);
        let side=self.prefs.sidebar_width.clamp(176.,(width-540.).clamp(176.,540.));
        let body=div().min_h_0().min_w_0().flex_1().size_full().relative().flex().child(stack);
        let mut root=div().id("nullwave").key_context("Workbench").track_focus(&self.focus)
            .size_full().flex().flex_col().text_color(c.text).text_size(px(14.)).line_height(px(22.)).bg(c.base).font_family(".AppleSystemUIFont")
            .on_action(cx.listener(|s,_:&NewProject,w,cx|s.new_project(w,cx)))
            .on_action(cx.listener(|s,_:&SearchCommands,w,cx|s.toggle(Surface::Commands,w,cx)))
            .on_action(cx.listener(|s,_:&Prompts,w,cx|s.toggle(Surface::Prompts,w,cx)))
            .on_action(cx.listener(|s,_:&OpenProject,w,cx|s.choose(w,cx)))
            .on_action(cx.listener(|s,_:&NewChat,w,cx|s.create(Kind::Codex,None,w,cx)))
            .on_action(cx.listener(|s,_:&NewShell,w,cx|s.create(Kind::Shell,None,w,cx)))
            .on_action(cx.listener(|s,_:&NewCli,w,cx|s.create(Kind::Cli,None,w,cx)))
            .on_action(cx.listener(|s,_:&NewClaude,w,cx|s.create(Kind::Claude,None,w,cx)))
            .on_action(cx.listener(|s,_:&Overview,w,cx|s.toggle(Surface::Overview,w,cx)))
            .on_action(cx.listener(|s,_:&Usage,w,cx|s.toggle(Surface::Usage,w,cx)))
            .on_action(cx.listener(|s,_:&Files,w,cx|s.toggle(Surface::Files,w,cx)))
            .on_action(cx.listener(|s,_:&Settings,w,cx|s.toggle(Surface::Settings,w,cx)))
            .on_action(cx.listener(|s,_:&Launcher,w,cx|s.toggle(Surface::Launcher,w,cx)))
            .on_action(cx.listener(|s,_:&FocusChat,w,cx|s.open(Surface::Chat,w,cx)))
            .on_action(cx.listener(|s,_:&Sidebar,_,cx|{s.sidebar=!s.sidebar;cx.notify();}))
            .on_action(cx.listener(|s,_:&CloseSession,w,cx|s.close_tab(w,cx)))
            .on_action(cx.listener(|s,_:&SplitTerminal,w,cx|s.split(w,cx)))
            .on_action(cx.listener(|s,_:&NextSession,w,cx|s.step(1,w,cx)))
            .on_action(cx.listener(|s,_:&PreviousSession,w,cx|s.step(-1,w,cx)))
            .on_key_down(cx.listener(|s,e:&KeyDownEvent,w,cx|{
                if e.keystroke.key=="escape" {
                    if s.surface!=Surface::Chat{s.dismiss(w,cx);}else if let Some(t)=s.tab(){s.dismissed_suggestion=Some(t.editor.read(cx).text().into());cx.notify();}
                }
                if s.surface==Surface::Launcher && !s.closing {match e.keystroke.key.as_str(){
                    "1"|"2"|"3"|"4"|"5"|"6"=>{s.create(WHEEL[e.keystroke.key.as_bytes()[0] as usize-49],None,w,cx);cx.stop_propagation();},
                    "enter"=>{s.create(WHEEL[s.wheel_index],None,w,cx);cx.stop_propagation();},
                    "right"|"down"|"tab"|"left"|"up"=>{let d=if matches!(e.keystroke.key.as_str(),"left"|"up") || e.keystroke.modifiers.shift {5}else{1};s.wheel_index=(s.wheel_index+d)%6;cx.notify();cx.stop_propagation();},_=>{}}
                }
            }))
            .on_mouse_move(cx.listener(|s,e:&MouseMoveEvent,w,cx|{if s.split_drag{ if e.pressed_button==Some(MouseButton::Left){s.split_height=(f32::from(w.viewport_size().height)-f32::from(e.position.y)-44.).clamp(90.,f32::from(w.viewport_size().height)*0.6);cx.notify();}else{s.split_drag=false;} }
                if s.resizing{
                if e.pressed_button==Some(MouseButton::Left){s.prefs.sidebar_width=(f32::from(e.position.x)-8.).clamp(176.,(f32::from(w.viewport_size().width)-540.).clamp(176.,540.));cx.notify();}
                else {s.resizing=false;s.save();}
            }}))
            .on_mouse_up(MouseButton::Left,cx.listener(|s,_,_,_|{s.split_drag=false;if s.resizing{s.resizing=false;s.save();}}))
            .child(self.top(c,w,cx)).child(div().flex_1().min_h_0().flex().px(px(6.)).py(px(5.))
                .when(self.sidebar,|v|v.child(self.index(c,side,cx)).child(div().id("index-divider").w(px(8.)).h_full().flex().items_center().justify_center().cursor(CursorStyle::ResizeLeftRight)
                    .child(div().w(px(3.)).h(px(25.)).rounded_full().bg(c.dim.opacity(0.55)))
                    .on_mouse_down(MouseButton::Left,cx.listener(|s,e:&MouseDownEvent,_,cx|{if e.click_count==2{s.prefs.sidebar_width=244.;s.save();cx.notify();}else{s.resizing=true;}}))))
                .child(body))
            .child(div().h(px(34.)).px(px(12.)).flex_none().border_t_1().border_color(c.edge).bg(c.panel).flex().gap(px(10.)).items_center()
                .child(button("分屏终端  ⇧⌘J",c,false).text_size(px(11.)).on_click(cx.listener(|s,_,w,cx|s.split(w,cx))))
                .child(div().flex_1().truncate().text_size(px(10.)).font_family("Menlo").text_color(c.dim).child(if self.status.is_empty(){self.selected.map(|p|self.projects[p].path.display().to_string()).unwrap_or_else(||"未打开项目".into())}else{self.status.clone()}))
                .when(self.tab().is_some(),|v|v.child(button("聚焦会话  ⌘1",c,false).text_size(px(11.)).on_click(cx.listener(|s,_,w,cx|s.open(Surface::Chat,w,cx))))));
        if self.prefs.scene!=SCENES[0]{root=root.child(backdrop(self.prefs.scene.clone(),self.animation_time(),c));}
        if overlay{
            let detail=matches!(self.surface,Surface::Overview|Surface::Usage);
            let progress=if self.prefs.still{1.}else if self.closing{(1.-self.animation_start.elapsed().as_secs_f32()/0.175).clamp(0.,1.)}else{(self.animation_start.elapsed().as_secs_f32()/0.19).clamp(0.,1.)};
            let ease=1.-(1.-progress).powi(3);
            let mut backdrop=div().id("modal-backdrop").absolute().inset_0().bg(black().opacity(if detail{0.22*ease}else if self.surface==Surface::Meter{0.03}else{0.41*ease})).occlude()
                .on_mouse_down(MouseButton::Left,cx.listener(|s,_,w,cx|{s.dismiss(w,cx);cx.stop_propagation();}));
            if detail{
                let left=if self.sidebar{side+14.}else{8.};
                // Leave the launcher dock interactive so a second press reverses the transition.
                backdrop=backdrop.top(px(54.)).left(px(left));
                let width=width-left;let height=height-54.;let scale=0.08+0.92*ease;let origin_y=(f32::from(self.origin.y)-54.).clamp(0.,height);
                let content=if self.surface==Surface::Usage{div().size_full().when_some(self.usage_view.clone(),|v,u|v.child(u))}else{self.overview(c,w,cx)};
                root=root.child(backdrop).child(div().absolute().left(px(left)).top(px(54.+origin_y*(1.-scale))).w(px(width*scale)).h(px(height*scale)).bg(c.panel).border_1().border_color(c.edge).overflow_hidden().opacity(ease).occlude().track_focus(&self.utility)
                    .child(div().w(px(width)).h(px(height)).child(content)));
            }else{
                let content=match self.surface{Surface::Settings=>self.settings(c,w,cx),Surface::Meter=>self.meter(c,cx),Surface::Commands=>panel(c).w(px(596.)).h(px(446.)).child(self.command_view(c,cx)),Surface::Prompts=>panel(c).w(px(420.)).max_h(px(500.)).child(self.prompts(c,cx)),_=>self.launcher(c,cx)};
                let modal=div().absolute().inset_0().flex().flex_col().items_center().justify_center().track_focus(&self.utility).when(self.surface==Surface::Meter,|v|v.justify_start().pt(px(48.)))
                    .when(self.surface==Surface::Launcher,|v|{let x=if self.origin.x>px(0.){f32::from(self.origin.x)}else{width/2.};let y=if self.origin.y>px(0.){f32::from(self.origin.y)+17.}else{height/2.};v.left(px(x.clamp(165.,width-165.)-155.)).top(px(y.clamp(182.,height-182.)-172.)).w(px(310.)).h(px(344.))})
                    .opacity(ease).child(div().occlude().child(content));
                root=root.child(backdrop).child(modal);
            }
        }
        if let Some((t,pt))=self.burst && !self.prefs.still && t.elapsed()<Duration::from_millis(390){root=root.child(flash(pt,t.elapsed().as_secs_f32()/0.39,c.accent));}
        root
    }
}
