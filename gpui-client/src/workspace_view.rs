use crate::{appearance::*, chrome::{icon,mark,keycap},station::{Station,Surface,Kind},storage::display_name,views::{elapsed,glyph}};
use gpui::{prelude::*,*};
use std::f32::consts::TAU;

pub(crate) fn tool(id: &'static str, symbol:&'static str,label:&'static str,c:Colors)->Stateful<Div>{
    div().id(id).role(Role::Button).aria_label(label).size(px(28.)).rounded_md().flex_none().flex().items_center().justify_center().cursor_pointer().hover(move|v|v.bg(c.raised)).child(icon(symbol,c.dim,15.))
}

pub(crate) fn signal(t:f32)->impl IntoElement {
    canvas(|_,_,_|(),move|b,(),w,_|{
        let(width,height)=(f32::from(b.size.width),f32::from(b.size.height));let scale=(width*0.35).min(height*0.45);
        let center=b.origin+point(px(width*0.52),px(height*0.5));let step=(scale/3.).max(18.);
        let mut grid=PathBuilder::stroke(px(0.55));
        let mut x=(width*0.52)%step;while x<width{grid.move_to(b.origin+point(px(x),px(0.)));grid.line_to(b.origin+point(px(x),b.size.height));x+=step;}
        let mut y=(height*0.5)%step;while y<height{grid.move_to(b.origin+point(px(0.),px(y)));grid.line_to(b.origin+point(b.size.width,px(y)));y+=step;}
        if let Ok(p)=grid.build(){w.paint_path(p,rgba(0x66fcdb15));}
        let phase=(t%64.)*TAU/64.;let (sb,cb)=(0.26+0.37*phase.sin()).sin_cos();let(st,ct)=(0.8+0.18*(2.*phase).sin()).sin_cos();let(sk,ck)=(-0.34f32).sin_cos();
        for strand in 0..34{
            let (sa,ca)=(TAU*strand as f32/34.).sin_cos();
            let mut path=PathBuilder::stroke(px(if strand%6==0{1.18}else{0.68}));
            for i in 0..=160 {let theta=i as f32*TAU/160.;let(s,c)=(2.*theta).sin_cos();let(turn,twist)=(3.*theta).sin_cos();
                let r=0.70+0.32*twist+0.14*(ca*twist-sa*turn);let z=0.43*turn+0.19*(sa*twist+ca*turn);
                let x=r*(c*cb-s*sb);let y=r*(s*cb+c*sb)*ct-z*st;
                let p=center+point(px(scale*(x*ck-y*sk)),px(scale*(x*sk+y*ck)));
                if i==0{path.move_to(p)}else{path.line_to(p)}
            }
            if let Ok(path)=path.build(){let a=0.45+0.43*(1.+ca)*0.5;w.paint_path(path,linear_gradient(85.,linear_color_stop(rgb(0x78a1ff).opacity(a),0.),linear_color_stop(rgb(0xb5ff69).opacity(a),1.)));}
        }
    }).size_full()
}

impl Station{
    pub(crate) fn top(&self,c:Colors,w:&Window,cx:&mut Context<Self>)->Div {
        let width=f32::from(w.viewport_size().width);let n=self.projects.iter().map(|p|p.tabs.len()).sum::<usize>();
        let center=if let Some(t)=self.tab(){
            let native=matches!(t.kind,Kind::Codex|Kind::Cli);
            let (label,status_color)=status_badge(&t.status,t.busy,t.rows.iter().any(|r|r.role=="assistant"));
            let body:Hsla=rgb(0x92b7ff).into();
            div().id("model-usage").role(Role::Button).aria_label("模型与用量详情").flex().gap(px(6.)).items_center().max_w(px((width*0.31).min(350.))).h(px(if native{30.}else{28.})).px(px(12.)).rounded_full().border_1()
                .bg(if native{linear_gradient(90.,linear_color_stop(rgb(0x414a65),0.),linear_color_stop(rgb(0x2c3043),1.)).into()}else{Background::from(c.blue.opacity(0.055))})
                .border_color(if native{body.opacity(0.56)}else{c.blue.opacity(0.3)}).text_color(if native{body}else{c.text}).font_family("Menlo").font_weight(FontWeight::SEMIBOLD).text_size(px(12.)).line_height(px(16.))
                .when(native,|v|v.cursor_pointer().child(div().flex_none().size(px(6.)).rounded_full().bg(status_color)))
                .child(glyph(t.kind,c,15.)).child(div().truncate().min_w_0().font_family(".AppleSystemUIFont").text_size(px(13.)).font_weight(FontWeight::BOLD).child(if t.model.is_empty(){t.kind.name().to_owned()}else{t.model.clone()}))
                .when_some(t.effort.as_ref().filter(|_|native),|v,effort|v.child(div().flex_none().text_size(px(9.)).px(px(4.)).rounded(px(4.)).border_1().border_color(body.opacity(0.48)).child(effort.to_uppercase())))
                .when(native,|v|v.child(div().flex_none().h(px(15.)).w(px(1.)).bg(c.dim.opacity(0.24)))
                    .child(div().flex_none().text_color(rgb(0xffb57f)).child(compact_tokens(t.last_usage.as_ref().map(|u|u.total))))
                    .child(div().text_color(c.dim).child("·")).child(div().flex_none().text_color(rgb(0xf291b8)).child(t.cost_label())).child(div().text_color(c.dim).child("·")))
                .child(div().flex_none().text_color(status_color).child(label)).on_click(cx.listener(move|s,e,w,cx|if native{s.pulse(e,cx);s.toggle(Surface::Meter,w,cx)})).into_any_element()
        }else{div().flex().items_center().gap_1().child(mark(c.accent,22.)).child(div().italic().font_weight(FontWeight::BLACK).text_size(px(13.)).child("NULLWAVE")).into_any_element()};
        div().relative().flex_none().h(px(49.)).bg(linear_gradient(90.,linear_color_stop(c.panel,0.),linear_color_stop(c.panel,1.))).flex().items_center().justify_between().pl(px(76.)).pr(px(12.))
            .window_control_area(WindowControlArea::Drag)
            .child(div().absolute().inset_0().flex().child(div().flex_1().bg(linear_gradient(90.,linear_color_stop(c.panel,0.),linear_color_stop(rgb(0x171e18),1.)))).child(div().flex_1().bg(linear_gradient(90.,linear_color_stop(rgb(0x171e18),0.),linear_color_stop(c.panel,1.)))))
            .child(div().flex().items_center().gap_2().when(width>=1020.,|v|v.child(mark(c.accent,24.))).child(div().id("sidebar").role(Role::Button).aria_label("显示或隐藏项目索引").size(px(27.)).rounded_full().flex().items_center().justify_center().cursor_pointer().when(self.sidebar,|v|v.bg(c.accent.opacity(0.1))).child(icon("sidebar.leading",if self.sidebar{c.accent}else{c.text},14.)).on_click(cx.listener(|s,_,_,cx|{s.sidebar=!s.sidebar;cx.notify()}))))
            .child(div().absolute().left(px(width*0.5-(width*0.31).min(350.)*0.5)).w(px((width*0.31).min(350.))).h_full().flex().items_center().justify_center().child(center))
            .child(div().flex().items_center().gap(px(if width>=1100.{7.}else{3.})).child(div().flex().items_center().gap(px(7.)).rounded_full().bg(c.base.opacity(0.56)).h(px(26.)).px_2().font_family("Menlo").text_size(px(10.)).text_color(c.dim)
                .child(format!("{n} 会话")).child(format!("│ CPU {}",self.telemetry.samples.back().map_or("—".into(),|x|format!("{x}%"))))
                .when(width>=1030.,|v|v.child(div().flex().gap(px(0.8)).items_end().w(px(38.)).h(px(13.)).children(self.telemetry.samples.iter().skip(self.telemetry.samples.len().saturating_sub(19)).map(|&s|div().w(px(1.2)).h(px((s as f32*0.13).max(2.))).bg(c.accent)))))
                .child(format!("│ MEM {}",self.telemetry.memory.map_or("—".into(),|m|format!("{m:.1}G")))))
                .child(div().id("commands").role(Role::Button).aria_label("命令面板 ⌘K").h(px(27.)).px(px(5.)).flex().items_center().gap(px(5.)).rounded_full().cursor_pointer().child(icon("command",c.text,13.)).when(width>=1280.,|v|v.child(keycap("⌘K",c))).on_click(cx.listener(|s,e,w,cx|{s.pulse(e,cx);s.toggle(Surface::Commands,w,cx)})))
                .child(tool("settings","slider.horizontal.3","设置 ⌘,",c).on_click(cx.listener(|s,e,w,cx|{s.pulse(e,cx);s.toggle(Surface::Settings,w,cx)})))
                .when(self.tab().is_some(),|v|v.child(tool("prompts","ellipsis.circle","提示词足迹",c).on_click(cx.listener(|s,_,w,cx|s.toggle(Surface::Prompts,w,cx))))))
    }

    pub(crate) fn index(&self,c:Colors,width:f32,cx:&mut Context<Self>)->Div{
        let filter=self.search.read(cx).text().trim().to_lowercase();let scale=self.index_zoom as f32/100.;
        let mut list=div().id("projects").min_h_0().flex_1().overflow_y_scroll().px(px(6.)).py(px(3.));
        for (p,project) in self.projects.iter().enumerate(){
            let name=display_name(&project.path);let all=name.to_lowercase().contains(&filter);
            if !all && !project.tabs.iter().any(|t|t.title.to_lowercase().contains(&filter)) && !project.history.iter().any(|t|t.title.to_lowercase().contains(&filter)){continue}
            let open=!filter.is_empty()||!project.folded;let selected=self.selected==Some(p);
            let mut group=div().p(px(3.)).mb(px(6.)).bg(c.base.opacity(0.42)).border_1().border_color(c.edge.opacity(0.75)).rounded(px(11.)).flex().flex_col().gap(px(2.))
                .child(div().flex().items_center().h(px(34.*scale)).px(px(5.)).rounded(px(8.)).when(selected,|v|v.bg(c.raised))
                    .child(div().id(("project",p)).h_full().flex_1().min_w_0().cursor_pointer().flex().gap_2().items_center().pl(px(4.)).text_size(px(13.*scale)).font_family("Menlo").font_weight(FontWeight::SEMIBOLD)
                        .text_color(if selected{c.accent}else{c.text}).child(icon(if open{"chevron.down"}else{"chevron.right"},if selected{c.accent}else{c.dim},10.)).child(div().truncate().child(name))
                        .on_click(cx.listener(move|s,_,w,cx|{if s.selected==Some(p){s.projects[p].folded=!s.projects[p].folded;cx.notify();}else{s.projects[p].folded=false;s.select_project(p,w,cx);}})))
                    .child(tool("add","plus","启动工具",c).id(("add-session",p)).on_click(cx.listener(move|s,e,w,cx|{s.selected=Some(p);s.pulse(e,cx);s.open(Surface::Launcher,w,cx);}))));
            if open{
                group=group.child(div().id(("files",p)).h(px(32.*scale)).pl(px(20.)).pr_2().flex().items_center().gap_2().rounded_md().cursor_pointer().hover(move|v|v.bg(c.raised))
                    .child(icon("folder",c.blue,14.)).child(div().text_size(px(12.*scale)).child("文件")).when_some(project.branch.clone(),|v,b|v.child(div().text_size(px(10.)).text_color(c.dim).truncate().child(b)))
                    .on_click(cx.listener(move|s,_,w,cx|{s.selected=Some(p);s.open(Surface::Files,w,cx);})));
                for (n,t) in project.tabs.iter().enumerate().filter(|(_,t)|all||t.title.to_lowercase().contains(&filter)){
                    let active=selected&&project.selected==Some(n)&&self.surface!=Surface::Files;
                    group=group.child(side_row(format!("tab-{p}-{n}"),t.kind,t.title.clone(),format!("{} / {}",if t.model.is_empty(){t.kind.name()}else{&t.model},t.status),elapsed(t.updated),active,scale,c)
                        .on_click(cx.listener(move|s,e,w,cx|{s.pulse(e,cx);s.select_tab(p,n,w,cx);})));
                }
                for (n,t) in project.history.iter().enumerate().filter(|(_,t)|!project.tabs.iter().any(|tab|tab.thread.as_ref()==Some(&t.id))&&(all||t.title.to_lowercase().contains(&filter))){
                    let id=t.id.clone();
                    group=group.child(side_row(format!("history-{p}-{n}"),Kind::Codex,t.title.clone(),format!("{} / 历史",t.model.as_deref().unwrap_or("Codex")),t.updated_label(),false,scale,c)
                        .on_click(cx.listener(move|s,_,w,cx|{s.selected=Some(p);s.create(Kind::Codex,Some(id.clone()),w,cx);})));
                }
            }
            list=list.child(group);
        }
        if self.projects.is_empty(){list=list.child(div().p_4().text_size(px(12.)).text_color(c.dim).child("尚未打开项目"));}
        div().w(px(width)).h_full().p(px(6.)).flex_none().min_h_0().flex().flex_col().gap(px(8.))
            .child(panel(c).flex_none().h(px(78.)).rounded(px(22.)).flex().items_center().justify_center().gap(px(17.)).children([(Surface::Overview,"square.3.layers.3d","会话总览"),(Surface::Usage,"chart.xyaxis.line","用量分析")].map(|(surface,symbol,name)|{
                let active=self.surface==surface&&!self.closing;
                div().id(name).role(Role::Button).aria_label(name).size(px(50.)).rounded_full().border_1().border_color(if active{c.accent}else{c.blue.opacity(0.8)}).bg(if active{c.accent}else{c.raised}).flex().items_center().justify_center().cursor_pointer()
                    .child(icon(symbol,if active{c.base}else{c.text},19.)).hover(move|v|v.border_color(c.accent).shadow_md()).on_click(cx.listener(move|s,e,w,cx|{s.pulse(e,cx);s.toggle(surface,w,cx);}))
            })))
            .child(panel(c).flex_1().min_h_0().flex().flex_col().child(div().flex().items_center().gap_2().px(px(11.)).h(px(53.)).flex_none()
                .child(icon("square.stack.3d.up",c.accent,16.)).child(div().flex_1().text_size(px(16.)).font_weight(FontWeight::BOLD).child("项目索引"))
                .child(div().text_size(px(11.)).text_color(c.dim).child(self.projects.len().to_string()))
                .child(tool("zoom-index","textformat.size","项目与会话列表缩放",c).on_click(cx.listener(|s,_,_,cx|{s.index_zoom=match s.index_zoom{85=>100,100=>115,115=>130,_=>85};cx.notify();})))
                .child(tool("new-project","folder.badge.plus","新建项目",c).on_click(cx.listener(|s,_,w,cx|s.new_project(w,cx)))))
                .child(div().mx(px(14.)).mb(px(14.)).h(px(28.)).flex_none().rounded_full().bg(c.base).border_1().border_color(c.edge).px_2().flex().gap_2().items_center().child(icon("line.3.horizontal.decrease",c.dim,13.)).child(div().flex_1().h(px(22.)).text_size(px(11.)).child(self.search.clone())))
                .child(list)
                .when(self.tab().is_some(),|v|v.child(div().border_t_1().border_color(c.edge).h(px(35.)).flex_none().px_2().flex().justify_between().items_center().children([(-1,"←  ⌥⌘←"),(1,"⌥⌘→  →")].map(|(dir,text)|button(text,c,false).text_size(px(10.)).on_click(cx.listener(move|s,_,w,cx|s.step(dir,w,cx))))))))
    }

    pub(crate) fn home(&self,c:Colors,cx:&mut Context<Self>)->Div{
        let project=self.selected.map(|p|&self.projects[p]);let open=project.is_some();
        let mut hero=div().w_full().h(relative(if open{0.36}else{0.48})).min_h(px(148.)).max_h(px(280.)).relative().flex_none().overflow_hidden().flex().flex_col().justify_center().items_start().gap(px(7.)).pl(px(22.)).bg(linear_gradient(90.,linear_color_stop(c.panel,0.),linear_color_stop(rgb(0x10201e),1.)))
            .child(div().absolute().right_0().top_0().bottom_0().w(relative(0.55)).child(signal(self.animation_time())))
            .child(div().text_size(px(10.)).text_color(c.dim).child(if open{"●  当前项目  ／  就绪"}else{"●  本地工作区"}))
            .child(div().text_size(px(43.)).line_height(px(53.)).font_weight(FontWeight::BOLD).child(project.map_or("工作空间".into(),|p|display_name(&p.path))));
        if let Some(p)=project{hero=hero.child(div().text_size(px(10.)).text_color(c.dim).child(p.path.display().to_string()));}else{
            hero=hero.child(button("打开项目   ⇧⌘O",c,true).bg(c.accent).text_color(c.base).on_click(cx.listener(|s,_,w,cx|s.choose(w,cx))));
        }
        let mut items=div().flex().flex_col().px(px(22.)).py(px(18.)).gap(px(18.));
        if let Some(p)=project {items=items.child(div().rounded(px(6.)).bg(c.panel).border_1().border_color(c.blue.opacity(0.32)).p_3().flex().flex_col()
            .child(div().flex().items_center().justify_between().child("开始 Codex 对话").child(keycap("⌘1",c)))
            .child(div().flex().gap_2().items_center().child(div().flex_1().h(px(40.)).child(p.first_message.clone())).child(button("↑",c,true).on_click(cx.listener(|s,_,w,cx|{
                if let Some(p)=s.selected{let text=s.projects[p].first_message.read(cx).text().to_owned();s.first_send(&text,w,cx);}
            })))));}
        if let Some(p)=project.filter(|p|!p.history.is_empty()){
            items=items.child(div().font_weight(FontWeight::SEMIBOLD).child("最近会话")).children(p.history.iter().take(5).map(|t|{let id=t.id.clone();button(t.title.clone(),c,false).justify_start().h(px(37.)).on_click(cx.listener(move|s,_,w,cx|s.create(Kind::Codex,Some(id.clone()),w,cx)))}));
        }else{
            items=items.child(div().flex().items_center().gap_2().child(icon("terminal",c.blue,15.)).child("本机命令行工具"))
                .child(div().flex().flex_col().children([Kind::Cli,Kind::Claude,Kind::Shell].into_iter().zip(["⇧⌘T","⇧⌘C","⌘T"]).map(|(k,key)|{
                    let path=self.agent_paths.iter().find(|(kind,_)|*kind==k).and_then(|(_,p)|p.as_ref()).map(|p|p.display().to_string()).unwrap_or_else(||"未找到".into());
                    div().id(k.name()).flex().items_center().h(px(28.)).gap_2().px_1().cursor_pointer().hover(move|v|v.bg(c.raised)).child(glyph(k,c,15.)).child(div().w(px(68.)).text_size(px(12.)).child(k.name())).child(div().flex_1().text_color(c.dim).text_size(px(10.)).child(path)).child(keycap(key,c)).on_click(cx.listener(move|s,_,w,cx|s.create(k,None,w,cx)))
                })));
        }
        panel(c).size_full().flex().flex_col().child(hero).child(div().h(px(1.)).bg(c.edge)).child(div().id("home-body").flex_1().overflow_y_scroll().child(items))
    }
}
fn side_row(id:String,kind:Kind,title:String,meta:String,date:String,active:bool,scale:f32,c:Colors)->Stateful<Div>{
    div().id(id).h(px(43.*scale)).pl(px(27.*scale)).pr(px(8.)).rounded(px(7.)).flex().items_center().gap(px(9.)).cursor_pointer().when(active,|v|v.bg(c.accent.opacity(0.09)).border_l_2().border_color(c.accent))
        .hover(move|v|v.bg(c.raised)).child(glyph(kind,c,15.*scale)).child(div().min_w_0().flex_1().flex().flex_col().justify_center()
        .child(div().flex().items_center().gap_1().child(div().truncate().flex_1().text_size(px(12.*scale)).child(title)).child(div().text_size(px(8.*scale)).text_color(c.dim).child(date)))
        .child(div().truncate().text_size(px(9.*scale)).line_height(px(13.*scale)).text_color(c.dim).child(format!("●  {meta}"))))
}

// Keep the badge's content bounded even when a process returns a multi-line diagnostic.
pub(crate) fn status_badge(raw:&str,busy:bool,has_reply:bool)->(&'static str,Hsla){
    if raw.contains("active writer")||raw.contains("只读"){("只读",rgb(0xffb57f).into())}
    else if raw.contains("审批")||raw.contains("等待输入"){("等待输入",rgb(0xffb57f).into())}
    else if raw=="连接中"||raw=="等待连接后发送"{("连接中",rgb(0x92b7ff).into())}
    else if busy||matches!(raw,"执行中"|"运行中"){("运行中",rgb(0x92b7ff).into())}
    else if raw=="就绪"{(if has_reply{"已完成"}else{"就绪"},rgb(0xa5dfae).into())}
    else if raw=="已中断"{("已中断",rgb(0xffb57f).into())}
    else if raw.starts_with("已退出")||raw=="连接已关闭"{("已退出",rgb(0xb8bfda).into())}
    else {("出错",rgb(0xf291b8).into())}
}
pub(crate) fn compact_tokens(count:Option<u64>)->String{
    let Some(n)=count else{return "—".into()};if n<1000{return n.to_string()}
    let (d,s)=if n>=1_000_000_000{(1e9,"B")}else if n>=1_000_000{(1e6,"M")}else{(1000.,"k")};
    let x=n as f64/d;if x<10. && x.fract()!=0.{format!("{x:.1}{s}")}else{format!("{x:.0}{s}")}
}
impl crate::station::Tab{
    pub(crate) fn cost_label(&self)->String{
        let Some(u)=&self.last_usage else{return "—".into()};
        crate::usage::session_cost(&self.model,u.input,u.cached_input,u.cache_write_input,u.output).map(|n|format!("${n:.2}")).unwrap_or_else(||"—".into())
    }
}
#[cfg(test)]
mod header_tests{
    use super::{status_badge,compact_tokens};
    #[test] fn phase_does_not_expose_backend_diagnostic_in_titlebar(){
        assert_eq!(status_badge("thread abc already has an active writer",false,false).0,"只读");
        assert_eq!(status_badge("error: backend diagnostic with a\nsecond line",false,false).0,"出错");
        assert_eq!(status_badge("就绪",false,true).0,"已完成");
    }
    #[test] fn usage_distinguishes_unknown_from_zero(){
        assert_eq!(compact_tokens(None),"—");assert_eq!(compact_tokens(Some(0)),"0");assert_eq!(compact_tokens(Some(1530)),"1.5k");
    }
}
