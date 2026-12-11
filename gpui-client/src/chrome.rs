use gpui::{prelude::*, *};
use std::{cell::RefCell,collections::HashMap,sync::Arc};

thread_local! {
    static SYMBOLS: RefCell<HashMap<(&'static str,u32), Option<Arc<Image>>>> = RefCell::new(HashMap::new());
}

#[cfg(target_os="macos")]
fn system_symbol(name: &str, color: u32) -> Option<Arc<Image>> {
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSImage, NSImageSymbolConfiguration};
    use objc2_foundation::{NSDictionary, NSString};
    let symbol = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)?;
    let channel = |shift: u32| ((color >> shift) & 255) as f64 / 255.;
    let ink = NSColor::colorWithSRGBRed_green_blue_alpha(channel(16), channel(8), channel(0), 1.);
    let tint = NSImageSymbolConfiguration::configurationWithHierarchicalColor(&ink);
    let size = NSImageSymbolConfiguration::configurationWithPointSize_weight(36., 0.23);
    let symbol = symbol.imageWithSymbolConfiguration(&size.configurationByApplyingConfiguration(&tint))?;
    let data=symbol.TIFFRepresentation()?;
    let bitmap = NSBitmapImageRep::imageRepWithData(&data)?;
    // An empty dictionary requests AppKit's default PNG encoder options.
    let png = unsafe {bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())}?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec())))
}
#[cfg(not(target_os="macos"))]
fn system_symbol(_: &str, _:u32)->Option<Arc<Image>> {None}

pub fn icon(name: &'static str, tint: Hsla, side: f32) -> AnyElement {
    let rgb = u32::from(tint.to_rgb()) >> 8;
    let image = SYMBOLS.with(|map| map.borrow_mut().entry((name,rgb)).or_insert_with(||system_symbol(name,rgb)).clone());
    if let Some(image) = image { img(image).size(px(side)).object_fit(ObjectFit::Contain).into_any_element() }
    else { div().size(px(side)).text_color(tint).child("◇").into_any_element() }
}

pub fn mark(c: Hsla, side: f32)->impl IntoElement {
    svg().path("nullwave.svg").size(px(side)).text_color(c)
}

pub fn keycap(key: &'static str,c:crate::appearance::Colors)->Div {
    div().flex_none().rounded(px(5.)).px(px(4.)).h(px(17.)).line_height(px(15.)).border_1()
        .border_color(c.dim.opacity(0.28)).bg(c.text.opacity(0.035)).text_color(c.dim).text_size(px(10.)).font_family("Menlo").child(key)
}

#[derive(Default)]
pub struct Telemetry {
    pub samples: std::collections::VecDeque<u8>,
    pub memory: Option<f64>,
    previous: Option<[u32;4]>,
}
impl Telemetry {
    #[cfg(target_os="macos")]
    pub fn sample(&mut self) {
        use std::mem::MaybeUninit;
        #[allow(deprecated)]
        unsafe {
            let host=libc::mach_host_self();
            let mut ticks=[0u32;4]; let mut count=4;
            if libc::host_statistics(host,libc::HOST_CPU_LOAD_INFO,ticks.as_mut_ptr().cast(),&mut count)==0 && count==4 {
                if let Some(prev)=self.previous {
                    let delta=std::array::from_fn::<u64,4,_>(|i|ticks[i].wrapping_sub(prev[i]) as u64);
                    let total:u64=delta.iter().sum();
                    if total>0 {self.samples.push_back(((total-delta[2])*100/total) as u8);if self.samples.len()>30 {self.samples.pop_front();}}
                }
                self.previous=Some(ticks);
            }
            let mut info=MaybeUninit::<libc::vm_statistics64>::zeroed();
            let mut count=libc::HOST_VM_INFO64_COUNT;
            if libc::host_statistics64(host,libc::HOST_VM_INFO64,info.as_mut_ptr().cast(),&mut count)==0 && count>=libc::HOST_VM_INFO64_COUNT {
                let info=info.assume_init(); let pages=u64::from(info.active_count)+u64::from(info.wire_count)+u64::from(info.compressor_page_count);
                self.memory=Some(pages as f64 * libc::sysconf(libc::_SC_PAGESIZE) as f64 / 1073741824.);
            }
            unsafe extern "C" {static mach_task_self_:u32; fn mach_port_deallocate(task:u32,name:u32)->i32;}
            mach_port_deallocate(mach_task_self_,host);
        }
    }
    #[cfg(not(target_os="macos"))]
    pub fn sample(&mut self) {}
}
