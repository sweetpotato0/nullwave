use crate::{appearance::Colors,station::{Station,Kind,WHEEL},storage::display_name,views::glyph};
use gpui::{prelude::*,*};
use std::f32::consts::{TAU,FRAC_PI_2};

fn target(local:Point<Pixels>)->Option<usize>{
    let x=f32::from(local.x)-155.;let y=f32::from(local.y)-155.;
    (55.0..=143.).contains(&x.hypot(y)).then(||(((y.atan2(x)+FRAC_PI_2)/(TAU/6.)).round() as i32).rem_euclid(6) as usize)
}
fn tint(i:usize)->Hsla{rgb([0x8ee7ce,0xffae68,0xb5ff69,0x9cd7ff,0xf3dfa0,0xcab7f8][i]).into()}
fn sector(i:usize,inner:f32,outer:f32,center:Point<Pixels>,stroke:bool)->Option<gpui::Path>{
    let a=TAU*i as f32/6.-FRAC_PI_2;let half=28.9f32.to_radians();
    let mut p=if stroke{PathBuilder::stroke(px(0.9))}else{PathBuilder::fill()};
    for k in 0..=44 {let t=if k<=22{k as f32/22.}else{(44-k) as f32/21.};let r=if k<=22{outer}else{inner};let angle=a-half+half*2.*t;
        let pt=center+point(px(angle.cos()*r),px(angle.sin()*r));if k==0{p.move_to(pt)}else{p.line_to(pt)}
    }p.close();p.build().ok()
}
impl Station{
    pub(crate) fn launcher(&self,c:Colors,cx:&mut Context<Self>)->Div{
        let index=self.wheel_index;let center=self.origin;
        let position=move|w:&Window|{let width=f32::from(w.viewport_size().width);let height=f32::from(w.viewport_size().height);
            let x=if center.x>px(0.){f32::from(center.x)}else{width/2.};let y=if center.y>px(0.){f32::from(center.y)+17.}else{height/2.};
            point(px(x.clamp(165.,width-165.)-155.),px(y.clamp(182.,height-182.)-172.))};
        let face=canvas(|_,_,_|(),move|b,(),w,_|{
            let at=b.origin+point(px(155.),px(155.));
            for j in 0..72{let angle=TAU*j as f32/72.;let major=j%6==0;let mut p=PathBuilder::stroke(px(if major{1.5}else{0.7}));let pt=|r|at+point(px(angle.cos()*r),px(angle.sin()*r));
                p.move_to(pt(if major{145.}else{148.}));p.line_to(pt(152.));if let Ok(p)=p.build(){w.paint_path(p,c.dim.opacity(if major{0.9}else{0.44}));}}
            for i in 0..6 {let active=i==index;let ink=tint(i);
                if let Some(p)=sector(i,55.,143.,at,false){w.paint_path(p,ink.opacity(if active{0.20}else{0.06}));}
                if let Some(p)=sector(i,55.,143.,at,true){w.paint_path(p,ink.opacity(if active{0.85}else{0.19}));}
                if active&&let Some(p)=sector(i,140.,143.,at,false){w.paint_path(p,ink);}
            }
        }).absolute().inset_0();
        div().flex().flex_col().w(px(310.)).h(px(344.)).items_center().gap(px(5.)).child(div().id("tool-wheel").w(px(310.)).h(px(310.)).rounded_full().relative().bg(c.base).border_1().border_color(c.edge).shadow_lg().cursor_pointer().child(face)
            .children(WHEEL.into_iter().enumerate().map(|(i,k)|{let a=TAU*i as f32/6.-FRAC_PI_2;div().absolute().left(px(155.+99.*a.cos()-44.)).top(px(155.+99.*a.sin()-20.)).w(px(88.)).h(px(40.)).flex().flex_col().items_center().justify_center()
                .child(div().flex().items_center().gap_1().child(glyph(k,c,17.)).child(div().text_size(px(9.)).line_height(px(12.)).px(px(3.)).rounded_sm().border_1().border_color(tint(i).opacity(0.36)).text_color(tint(i)).child((i+1).to_string())))
                .child(div().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).child(k.name()))}))
            .child(div().absolute().left(px(105.5)).top(px(105.5)).size(px(99.)).rounded_full().bg(c.raised).border_1().border_color(tint(index).opacity(0.55)).flex().flex_col().items_center().justify_center()
                .child(div().max_w(px(74.)).truncate().text_size(px(9.)).text_color(c.dim).child(self.selected.map(|p|display_name(&self.projects[p].path)).unwrap_or_default()))
                .child(div().flex().items_center().gap_1().child(glyph(Kind::Codex,c,15.)).child("Codex")).child(div().text_size(px(10.)).text_color(tint(index)).child("⌘N")))
            .on_mouse_move(cx.listener(move|s,e:&MouseMoveEvent,w,cx|{if let Some(i)=target(e.position-position(w))&&i!=s.wheel_index{s.wheel_index=i;cx.notify();}}))
            .on_click(cx.listener(move|s,e:&ClickEvent,w,cx|{let local=e.position()-position(w);if let Some(i)=target(local){s.create(WHEEL[i],None,w,cx);}else if f32::from(local.x-px(155.)).hypot(f32::from(local.y-px(155.)))<50.{s.create(Kind::Codex,None,w,cx);}})))
            .child(div().rounded_full().bg(c.base).border_1().border_color(c.edge).px_3().text_size(px(10.)).text_color(c.dim).child("1–6 直达   │   ← → 选择 · ↵ 启动   Esc 关闭"))
    }
}
