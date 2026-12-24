//! macOS host-wide counters. Only a completed sample crosses back to the UI.
mod hardware;
mod processes;
#[derive(Default)]
pub(super) struct Monitor {
    pub history: std::collections::VecDeque<(Instant, Reading)>,
    pub rankings: Option<processes::Rankings>,
    pub hardware: Option<hardware::Hardware>,
    pub sort_memory: bool,
}

use super::{Context, Duration, NullwaveApp, Panel};
use std::mem::{size_of, zeroed};
use std::{collections::BTreeMap, time::Instant};

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub(crate) struct Reading {
    pub cpu: Option<f64>,
    pub used: Option<u64>,
    pub total: u64,
    pub upload: Option<f64>,
    pub download: Option<f64>,
    pub trend: [f64; 19],
    pub length: usize,
}
impl Reading {
    pub fn cpu_text(self) -> String {
        self.cpu
            .map(|n| format!("{}%", n.round() as u32))
            .unwrap_or_else(|| "—".into())
    }
    pub fn memory_text(self) -> String {
        self.used
            .map(|n| format!("{:.1}G", n as f64 / 1073741824.))
            .unwrap_or_else(|| "—".into())
    }
    pub fn rate(rate: Option<f64>, compact: bool) -> String {
        let Some(mut n) = rate.filter(|n| n.is_finite() && *n >= 0.) else {
            return "—".into();
        };
        if n < 999.5 {
            return format!("{n:.0} B/s");
        }
        let mut i = 0;
        let units = ["K", "M", "G", "T", "P"];
        n /= 1000.;
        while n >= 999.95 && i < units.len() - 1 {
            n /= 1000.;
            i += 1;
        }
        format!("{n:.1} {}{}", units[i], if compact { "/s" } else { "B/s" })
    }
}

type Ports = BTreeMap<u32, (u64, u64)>;
struct Snapshot {
    time: Instant,
    cpu: Option<[u32; 4]>,
    used: Option<u64>,
    total: u64,
    ports: Ports,
}
fn cpu_fraction(a: [u32; 4], b: [u32; 4]) -> Option<f64> {
    let delta = std::array::from_fn::<_, 4, _>(|i| u64::from(b[i].wrapping_sub(a[i])));
    let total = delta.iter().sum::<u64>();
    (total > 0).then(|| (total - delta[libc::CPU_STATE_IDLE as usize]) as f64 * 100. / total as f64)
}
fn traffic(before: &Ports, after: &Ports, seconds: f64) -> (Option<f64>, Option<f64>) {
    if seconds <= 0. {
        return (None, None);
    }
    if after.is_empty() {
        return (Some(0.), Some(0.));
    }
    let mut up = None;
    let mut down = None;
    for (port, (tx, rx)) in after {
        if let Some((a, b)) = before.get(port) {
            if let Some(n) = tx.checked_sub(*a) {
                *up.get_or_insert(0.) += n as f64 / seconds;
            }
            if let Some(n) = rx.checked_sub(*b) {
                *down.get_or_insert(0.) += n as f64 / seconds;
            }
        }
    }
    (up, down)
}
fn counters() -> Ports {
    let mut ports = Ports::new();
    // SAFETY: getifaddrs owns the linked list until freeifaddrs. Only query
    // link-layer entries, using the 64-bit counters for each physical adapter.
    unsafe {
        let mut head = std::ptr::null_mut();
        if libc::getifaddrs(&mut head) != 0 {
            return ports;
        }
        let mut item = head;
        while let Some(interface) = item.as_ref() {
            item = interface.ifa_next;
            if interface.ifa_name.is_null()
                || interface.ifa_addr.is_null()
                || (*interface.ifa_addr).sa_family != libc::AF_LINK as u8
            {
                continue;
            }
            let name = std::ffi::CStr::from_ptr(interface.ifa_name).to_bytes();
            if ![b"en".as_slice(), b"fw", b"pdp_ip"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
            {
                continue;
            }
            let id = libc::if_nametoindex(interface.ifa_name);
            if id == 0 {
                continue;
            }
            let mut mib = [
                libc::CTL_NET,
                libc::PF_LINK,
                libc::NETLINK_GENERIC,
                libc::IFMIB_IFDATA,
                id as i32,
                libc::IFDATA_GENERAL,
            ];
            let mut data: libc::ifmibdata = zeroed();
            let mut length = size_of::<libc::ifmibdata>();
            if libc::sysctl(
                mib.as_mut_ptr(),
                mib.len() as u32,
                (&raw mut data).cast(),
                &mut length,
                std::ptr::null_mut(),
                0,
            ) == 0
                && length >= size_of::<libc::ifmibdata>()
                && data
                    .ifmd_name
                    .iter()
                    .take_while(|c| **c != 0)
                    .map(|c| *c as u8)
                    .eq(name.iter().copied())
            {
                ports.insert(id, (data.ifmd_data.ifi_obytes, data.ifmd_data.ifi_ibytes));
            }
        }
        libc::freeifaddrs(head);
    }
    ports
}
impl Snapshot {
    fn sample() -> Self {
        use mach2::{
            mach_init::mach_host_self, mach_port::mach_port_deallocate, traps::mach_task_self,
        };
        // SAFETY: Each Mach flavor matches its integer buffer and capacity. Only
        // fields returned by the kernel are read. Drop the send right on exit.
        let (cpu, used, total) = unsafe {
            let host = mach_host_self();
            let mut ticks: libc::host_cpu_load_info = zeroed();
            let mut vm: libc::vm_statistics64 = zeroed();
            let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
            let cpu = (libc::host_statistics(
                host,
                libc::HOST_CPU_LOAD_INFO,
                (&raw mut ticks).cast(),
                &mut count,
            ) == 0
                && count == libc::HOST_CPU_LOAD_INFO_COUNT)
                .then_some(ticks.cpu_ticks);
            count = libc::HOST_VM_INFO64_COUNT;
            let status = libc::host_statistics64(
                host,
                libc::HOST_VM_INFO64,
                (&raw mut vm).cast(),
                &mut count,
            );
            mach_port_deallocate(mach_task_self(), host);
            let page = libc::sysconf(libc::_SC_PAGESIZE);
            let min = std::mem::offset_of!(libc::vm_statistics64, compressor_page_count) + 4;
            let used = (status == 0 && count as usize * 4 >= min && page > 0).then(|| {
                (u64::from(vm.active_count)
                    + u64::from(vm.wire_count)
                    + u64::from(vm.compressor_page_count))
                    * page as u64
            });
            let mut total = 0u64;
            let mut length = 8;
            libc::sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut total).cast(),
                &mut length,
                std::ptr::null_mut(),
                0,
            );
            (cpu, used, total)
        };
        Self {
            time: Instant::now(),
            cpu,
            used,
            total,
            ports: counters(),
        }
    }
    fn reading(&self, prev: Option<&Self>, mut value: Reading) -> Reading {
        value.total = self.total;
        value.used = self.used;
        value.cpu = prev.and_then(|p| cpu_fraction(p.cpu?, self.cpu?));
        if let Some(cpu) = value.cpu {
            if value.length == value.trend.len() {
                value.trend.rotate_left(1)
            } else {
                value.length += 1
            }
            value.trend[value.length - 1] = cpu;
        }
        (value.upload, value.download) = prev
            .map(|p| {
                traffic(
                    &p.ports,
                    &self.ports,
                    self.time.duration_since(p.time).as_secs_f64(),
                )
            })
            .unwrap_or_default();
        value
    }
}
impl NullwaveApp {
    pub(super) fn monitor_resources(&mut self, cx: &mut Context<Self>) {
        self.monitor.rankings = None;
        self.monitor.hardware = None;
        self.monitor.sort_memory = false;
        if !self.main_visible || self.panel != Some(Panel::Resources) {
            return;
        }
        let token = self.panel_revision.next();
        let check = token.clone();
        cx.spawn(async move |this, cx| {
            let mut sampler = processes::Sampler::default();
            loop {
                if check.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                let cancel = check.clone();
                let (next, rankings) = cx
                    .background_executor()
                    .spawn(async move {
                        let result = sampler.sample(&cancel);
                        (sampler, result)
                    })
                    .await;
                sampler = next;
                if !this
                    .update(cx, |a, cx| {
                        if !a.main_visible
                            || a.panel != Some(Panel::Resources)
                            || !a.panel_revision.accepts(&check)
                        {
                            return false;
                        }
                        a.monitor.rankings = Some(rankings);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                if token.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                let result = cx
                    .background_executor()
                    .spawn(async { hardware::Hardware::sample() })
                    .await;
                if !this
                    .update(cx, |a, cx| {
                        if !a.main_visible
                            || a.panel != Some(Panel::Resources)
                            || !a.panel_revision.accepts(&token)
                        {
                            return false;
                        }
                        a.monitor.hardware = Some(result);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(5)).await;
            }
        })
        .detach();
    }
    pub(super) fn meter(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.meter_task = None;
        if !visible {
            self.telemetry = None;
            self.monitor.history.clear();
            return;
        }
        self.meter_task = Some(cx.spawn(async move |this, cx| {
            let mut previous = None;
            loop {
                let snapshot = cx
                    .background_executor()
                    .spawn(async { Snapshot::sample() })
                    .await;
                let Ok(delay) = this.update(cx, |app, cx| {
                    app.telemetry = Some(
                        snapshot.reading(previous.as_ref(), app.telemetry.unwrap_or_default()),
                    );
                    if let Some(status) = &mut app.menu_status {
                        status.update(app.telemetry.unwrap_or_default());
                    }
                    let history = &mut app.monitor.history;
                    while history.front().is_some_and(|(time, _)| {
                        snapshot.time.duration_since(*time) > Duration::from_secs(60)
                    }) || history.len() >= 61
                    {
                        history.pop_front();
                    }
                    history.push_back((snapshot.time, app.telemetry.unwrap_or_default()));
                    if app.main_visible {
                        cx.notify();
                    }
                    if app.main_visible && app.panel == Some(Panel::Resources) {
                        1
                    } else {
                        2
                    }
                }) else {
                    break;
                };
                previous = Some(snapshot);
                cx.background_executor()
                    .timer(Duration::from_secs(delay))
                    .await;
            }
        }));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_and_rollover() {
        assert_eq!(cpu_fraction([0; 4], [0; 4]), None);
        assert_eq!(cpu_fraction([u32::MAX, 2, 1, 0], [0, 2, 4, 0]), Some(25.))
    }
    #[test]
    fn ignore_reset_or_new_ports() {
        let prior = Ports::from([(1, (7, 20)), (2, (15, 42))]);
        let next = Ports::from([(1, (6, 28)), (3, (300, 700))]);
        assert_eq!(traffic(&prior, &next, 2.), (None, Some(4.)));
        assert_eq!(Reading::rate(Some(999_960.), true), "1.0 M/s");
        assert_eq!(Reading::rate(None, true), "—");
    }
    #[test]
    fn system_counters_are_available() {
        let s = Snapshot::sample();
        assert!(s.cpu.is_some());
        assert!(s.total > 0);
        assert!(s.used.is_some_and(|v| v > 0 && v <= s.total));
    }
}

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_app_kit::{NSAccessibility, NSStatusBar, NSStatusItem};
use objc2_foundation::{NSObject, NSString};

define_class!(
    // SAFETY: AppKit invokes this action on the main thread. Only enqueue the
    // click, as GPUI may already be borrowed during a native callback.
    #[unsafe(super(NSObject))]
    #[thread_kind=MainThreadOnly]
    #[ivars=async_channel::Sender<()>]
    struct NullwaveStatusTarget;
    impl NullwaveStatusTarget {
        #[unsafe(method(showNullwaveResources:))]
        fn show(&self,_sender:&objc2::runtime::AnyObject){let _=self.ivars().try_send(());}
    }
);

pub(super) struct Status {
    item: Retained<NSStatusItem>,
    _target: Retained<NullwaveStatusTarget>,
    last: String,
}
impl Drop for Status {
    fn drop(&mut self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
impl Status {
    fn update(&mut self, r: Reading) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(button) = self.item.button(mtm) else {
            return;
        };
        let cpu = r.cpu_text();
        let memory = r
            .used
            .map(|v| format!("{:.1} GiB", v as f64 / 1073741824.))
            .unwrap_or_else(|| "—".into());
        let up = Reading::rate(r.upload, true);
        let down = Reading::rate(r.download, true);
        let value = format!("CPU {cpu}，内存 {memory}，上传 {up}，下载 {down}");
        if value == self.last {
            return;
        }
        if let Some(image) =
            crate::quartz::status_image(&cpu, &memory, &format!("↑ {up}"), &format!("↓ {down}"))
        {
            button.setImage(Some(&image));
            button.setToolTip(Some(&NSString::from_str(&format!("Nullwave · {value}"))));
            button.setAccessibilityValueDescription(Some(&NSString::from_str(&value)));
            self.last = value;
        }
    }
}
impl NullwaveApp {
    pub(super) fn set_menu_status(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if enabled == self.menu_status.is_some() {
            return;
        }
        if enabled {
            let Some(mtm) = MainThreadMarker::new() else {
                return;
            };
            let (tx, rx) = async_channel::bounded(1);
            let allocated = NullwaveStatusTarget::alloc(mtm).set_ivars(tx);
            // SAFETY: NSObject initializer, ivars were initialized above.
            let target: Retained<NullwaveStatusTarget> =
                unsafe { msg_send![super(allocated), init] };
            let item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.);
            item.setAutosaveName(Some(&NSString::from_str("NullwaveNetworkSpeed")));
            item.setVisible(true);
            if let Some(button) = item.button(mtm) {
                // SAFETY: the Status owns the target through removal of the item.
                unsafe {
                    button.setTarget(Some(&target));
                    button.setAction(Some(sel!(showNullwaveResources:)));
                }
                button.setAccessibilityLabel(Some(&NSString::from_str("Nullwave 系统资源")));
            }
            let mut status = Status {
                item,
                _target: target,
                last: String::new(),
            };
            status.update(self.telemetry.unwrap_or_default());
            self.menu_status = Some(status);
            let handle = self.main_window;
            cx.spawn(async move |app, cx| {
                while rx.recv().await.is_ok() {
                    if handle
                        .update(cx, |_, window, cx| {
                            cx.activate(true);
                            window.activate_window();
                        })
                        .is_err()
                    {
                        break;
                    }
                    if app
                        .update(cx, |a, cx| {
                            if a.panel != Some(Panel::Resources) {
                                a.toggle(Panel::Resources, cx);
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        } else {
            self.menu_status = None;
        }
        self.meter(self.main_visible || enabled, cx);
    }
}
