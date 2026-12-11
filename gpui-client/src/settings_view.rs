use crate::{appearance::*, chrome::icon, station::Station,views::glyph,workspace_view::tool};
use gpui::{prelude::*,*};

fn group(c:Colors)->Div {div().flex_none().w_full().flex().flex_col().gap(px(16.)).p(px(16.)).bg(c.text.opacity(0.025)).border_1().border_color(c.text.opacity(0.083)).rounded(px(4.))}
fn title(text:&'static str)->Div{div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(text)}
fn swatch(p:&ThemePalette,c:Colors)->Div {
    let mut v=div().relative().h(px(41.)).w_full().rounded(px(4.)).border_1().border_color(c.text.opacity(0.12)).overflow_hidden()
        .child(div().absolute().top_0().bottom_0().left_0().w(px(25.)).bg(black().opacity(0.2)));
    for(x,y,width,index,alpha) in [(4.,5.,15.,1,1.),(4.,12.,11.,1,0.45),(4.,18.,13.,1,0.35),(31.,6.,16.,2,1.),(51.,6.,21.,1,1.),(59.,31.,24.,0,0.5)]{
        v=v.child(div().absolute().left(px(x)).top(px(y)).w(px(width)).h(px(3.)).rounded_full().bg(rgb(p.swatches[index]).opacity(alpha)));
    }
    for i in 0..3{v=v.child(div().absolute().left(px(31.+i as f32*9.)).top(px(30.)).size(px(5.)).rounded_full().bg(rgb(p.swatches[i+1])));}
    v
}
fn toggle(id:&'static str,on:bool,c:Colors)->Stateful<Div>{
    div().id(id).role(Role::Button).aria_label(id).w(px(29.)).h(px(17.)).p(px(2.)).rounded_full().flex().items_center().cursor_pointer().bg(if on{c.accent}else{c.dim.opacity(0.4)}).when(on,|v|v.justify_end()).child(div().rounded_full().size(px(13.)).bg(white()))
}
impl Station{
    pub(crate) fn settings(&self,c:Colors,w:&Window,cx:&mut Context<Self>)->Div{
        let width=(f32::from(w.viewport_size().width)-28.).min(880.);let height=(f32::from(w.viewport_size().height)-28.).min(634.);
        let bg=rgb(theme_palette(self.preview_theme.as_deref().unwrap_or(&self.prefs.theme)).background);
        let mut options=div().p(px(18.)).px(px(24.)).flex().flex_col().gap(px(14.)).text_size(px(12.));
        if self.settings_tab==0{
            let cols=(((width-72.)/(119.+8.)).floor() as usize).clamp(1,6);
            let mut themes=group(c).child(div().flex().justify_between().child(title("深色主题")).child(div().text_size(px(10.)).text_color(c.dim).child("悬停实时预览 · 点击锁定")));
            let mut grid=div().flex().flex_col().gap(px(8.));
            for row in THEMES.chunks(cols){
                let mut r=div().flex().gap(px(8.));
                for &name in row{
                    let palette=theme_palette(name);let on=name==self.prefs.theme;
                    r=r.child(div().id(name).role(Role::Button).aria_label(name).flex_1().min_w_0().h(px(84.)).rounded(px(4.)).border_1().border_color(if on||self.preview_theme.as_deref()==Some(name){c.accent}else{c.text.opacity(0.09)}).bg(rgb(palette.background)).p(px(8.)).flex().flex_col().gap(px(8.)).cursor_pointer()
                        .child(swatch(palette,c)).child(div().truncate().text_size(px(11.)).child(if on{format!("{name}  ✓")}else{name.into()}))
                        .on_hover(cx.listener(move|s,inside,_,cx|{if *inside{s.preview_theme=Some(name.into());}else if s.preview_theme.as_deref()==Some(name){s.preview_theme=None;}cx.notify();}))
                        .on_click(cx.listener(move|s,_,_,cx|{s.prefs.theme=name.into();s.save_preferences(cx);})));
                }
                for _ in row.len()..cols{r=r.child(div().flex_1());}
                grid=grid.child(r);
            }
            themes=themes.child(grid);
            let mut scenes=group(c).max_w(px(386.)).child(div().flex().items_center().justify_between().child(title("窗口背景")).child(button("纯净深色 (0 fps)",c,false).text_size(px(11.)).on_click(cx.listener(|s,_,_,cx|{s.prefs.scene=SCENES[0].into();s.save_preferences(cx);}))));
            let icons=["waveform.path.ecg","point.3.connected.trianglepath.dotted","sparkle.magnifyingglass","star.leadinghalf.filled","water.waves","circle.dashed.inset.filled"];
            let notes=["柔和极光 · 慢速波纹 · 低对比度","细线网格 · 节点脉冲 · 科技感","粒子漂移 · 聚散呼吸 · 低负载","同心星轨 · 缓慢旋转 · 深空蓝","多层流线 · 柔和呼吸 · 低对比度","轨道环带 · 节点运动 · 科技感"];
            let mut scene_grid=div().flex().flex_col().gap(px(8.));
            for row in (0..6).step_by(2){scene_grid=scene_grid.child(div().flex().gap(px(8.)).children((row..row+2).map(|i|{
                let name=SCENES[i+1];let on=self.prefs.scene==name;
                div().id(name).role(Role::Button).aria_label(name).flex_1().min_w_0().h(px(76.)).rounded(px(4.)).border_1().border_color(if on{c.accent}else{c.text.opacity(0.08)}).bg(c.blue.opacity(0.065)).p(px(9.)).flex().flex_col().justify_between().cursor_pointer()
                    .child(div().flex().justify_between().child(icon(icons[i],c.blue,13.)).when(on,|v|v.child(div().text_size(px(9.)).text_color(c.accent).child("已启用"))))
                    .child(name).child(div().truncate().text_size(px(10.)).text_color(c.dim).child(notes[i])).on_click(cx.listener(move|s,_,_,cx|{s.prefs.scene=name.into();s.save_preferences(cx);}))
            })));}
            scenes=scenes.child(scene_grid).child(div().flex().items_center().justify_between().child(div().child("静态省电 (0 fps)").child(div().text_size(px(10.)).text_color(c.dim).child("保留静态氛围画面；窗口遮挡时自动休眠"))).child(toggle("静态省电",self.prefs.still,c).on_click(cx.listener(|s,_,_,cx|{s.prefs.still=!s.prefs.still;s.save_preferences(cx);}))));
            options=options.child(themes).child(scenes).child(self.typography(c,cx));
        }else if self.settings_tab==1{
            options=options.child(title("会话恢复")).child(div().h(px(1.)).bg(c.edge)).child(div().flex().items_center().justify_between()
                .child(div().child("启动时恢复工作区").child(div().text_size(px(11.)).text_color(c.dim).child("恢复项目、会话和终端标签。可在终端标签中重新启动进程。")))
                .child(toggle("启动时恢复工作区",self.prefs.restore_workspace,c).on_click(cx.listener(|s,_,_,cx|{s.prefs.restore_workspace=!s.prefs.restore_workspace;s.save_preferences(cx);}))));
        }else{
            options=options.child(div().flex().justify_between().items_center().child(title("本地 Agent 与 Shell")).child(button("重新检测",c,false).on_click(cx.listener(|s,_,_,cx|{s.detect_agents();cx.notify();}))));
            for (k,path) in &self.agent_paths{options=options.child(group(c).p(px(11.)).flex_row().items_center().gap_3().child(div().size(px(38.)).flex().items_center().justify_center().bg(c.raised).rounded_sm().child(glyph(*k,c,23.)))
                .child(div().flex_1().child(title(k.name())).child(div().text_size(px(11.)).text_color(c.dim).child(path.as_ref().map(|p|p.display().to_string()).unwrap_or_else(||format!("可通过 {} 指定路径",k.env_key())))))
                .child(div().text_color(if path.is_some(){c.accent}else{c.amber}).text_size(px(11.)).child(if path.is_some(){"●  已安装"}else{"●  未检测到"})));}
        }
        let mut layout=div().relative().w(px(width)).h(px(height)).flex().flex_col().bg(bg).text_color(c.text).border_1().border_color(c.text.opacity(0.13)).rounded(px(4.)).shadow_lg().occlude()
            .child(div().relative().h(px(54.)).flex_none().flex().justify_center().items_center().gap(px(7.)).children(["外观","通用","Agents"].into_iter().enumerate().map(|(i,name)|{
                let active=i==self.settings_tab;div().id(name).role(Role::Button).aria_label(name).bg(if active{c.accent.opacity(0.13)}else{c.text.opacity(0.025)}).rounded_full().border_1().border_color(if active{c.accent.opacity(0.55)}else{c.text.opacity(0.1)}).px(px(13.)).h(px(34.)).flex().items_center().gap_2().cursor_pointer()
                    .child(icon(["sparkles","slider.horizontal.3","square.stack.3d.up"][i],if active{c.text}else{c.dim},13.)).child(div().text_size(px(12.)).child(name))
                    .on_click(cx.listener(move|s,_,_,cx|{s.settings_tab=i;s.picking_font=false;if i==2{s.detect_agents();}cx.notify();}))
            })).child(div().absolute().right(px(18.)).child(tool("close-settings","xmark","关闭设置",c).on_click(cx.listener(|s,_,w,cx|s.dismiss(w,cx))))))
            .child(div().id(("settings-scroll",self.settings_tab)).min_h_0().flex_1().overflow_y_scroll().child(options))
            .child(div().h(px(30.)).flex_none().px(px(24.)).flex().items_center().justify_between().text_size(px(10.)).text_color(c.dim).child(div().text_color(c.accent).child(concat!("v",env!("CARGO_PKG_VERSION")))).child("⌘, 打开设置"));
        if self.picking_font{
            let q=self.font_query.read(cx).text().to_lowercase();
            layout=layout.child(div().absolute().inset_0().flex().items_center().justify_center().bg(black().opacity(0.22)).occlude()
                .child(panel(c).w(px(300.)).h(px(304.)).p_3().flex().flex_col().gap_2().child(div().flex().items_center().gap_2().child(div().flex_1().h(px(28.)).child(self.font_query.clone())).child(tool("close-font","xmark","关闭字体选择",c).on_click(cx.listener(|s,_,_,cx|{s.picking_font=false;cx.notify();}))))
                .child(div().id("font-list").flex_1().overflow_y_scroll().children(std::iter::once(String::new()).chain(self.font_names.iter().filter(|n|n.to_lowercase().contains(&q)).cloned()).map(|name|{
                    button(if name.is_empty(){"系统默认（等宽）".into()}else{name.clone()},c,name==self.prefs.font).w_full().justify_start().on_click(cx.listener(move|s,_,_,cx|{s.prefs.font=name.clone();s.picking_font=false;s.save_preferences(cx);}))
                })))));
        }
        layout
    }
    fn typography(&self,c:Colors,cx:&mut Context<Self>)->Div{
        let mut g=group(c).child(div().flex().justify_between().child(title("终端字体")).child(button("恢复默认",c,false).on_click(cx.listener(|s,_,_,cx|{
            let d=Prefs::default();s.prefs.font=d.font;s.prefs.font_size=d.font_size;s.prefs.line_height=d.line_height;s.prefs.font_weight=d.font_weight;s.prefs.tracking=d.tracking;s.prefs.word_wrap=d.word_wrap;s.prefs.tab_size=d.tab_size;s.save_preferences(cx);
        })))).child(div().flex().items_center().justify_between().child("字体").child(button(if self.prefs.font.is_empty(){"系统默认（等宽）"}else{&self.prefs.font}.to_owned(),c,false).on_click(cx.listener(|s,_,w,cx|{s.font_query.update(cx,|e,cx|e.set_text("",cx));s.picking_font=true;s.font_query.focus_handle(cx).focus(w,cx);cx.notify();}))));
        for (i,(label,value,min,max,step)) in [("终端字号",self.prefs.font_size,10.,26.,1.),("行高 · Line Height",self.prefs.line_height,1.,2.,0.05),("字重",self.prefs.font_weight,0.,1.,0.05),("字间距",self.prefs.tracking,-0.5,2.,0.1)].into_iter().enumerate(){
            g=g.child(div().flex().items_center().justify_between().child(label).child(div().flex().gap_2().items_center().child(format!("{value:.2}")).children([(-step,"−"),(step,"＋")].map(|(d,symbol)|button(symbol,c,false).id(format!("{label}{symbol}")).on_click(cx.listener(move|s,_,_,cx|{
                let v=match i{0=>&mut s.prefs.font_size,1=>&mut s.prefs.line_height,2=>&mut s.prefs.font_weight,_=>&mut s.prefs.tracking};
                *v=(((*v+d)/step).round()*step).clamp(min,max);s.save_preferences(cx);
            }))))));
        }
        g.child(div().flex().items_center().justify_between().child("文件自动换行").child(toggle("文件自动换行",self.prefs.word_wrap,c).on_click(cx.listener(|s,_,_,cx|{s.prefs.word_wrap=!s.prefs.word_wrap;s.save_preferences(cx);}))))
            .child(div().flex().items_center().justify_between().child("编辑器缩进").child(div().flex().gap_1().children([2,4,8].map(|n|button(format!("{n} 空格"),c,self.prefs.tab_size==n).on_click(cx.listener(move|s,_,_,cx|{s.prefs.tab_size=n;s.save_preferences(cx);}))))))
            .child(div().bg(c.base).rounded_md().p_3().font_family(self.prefs.font_family().to_owned()).font_weight(self.prefs.gpui_font_weight()).text_size(px(self.prefs.font_size)).line_height(px(self.prefs.font_size*self.prefs.line_height)).child("Codex › 你好，世界\nClaude › 字 A1  中  B2"))
    }
}
