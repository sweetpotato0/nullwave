//! Read-only SMC fields matching mac/HardwareThermalSensors.swift.
use std::{
    ffi::{c_char, c_void},
    mem::zeroed,
};
#[derive(Default)]
pub(crate) struct Hardware {
    pub disk: Option<(u64, u64)>,
    pub temperature: Option<f64>,
    pub fans: Option<Vec<f64>>,
}
#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(service: u32, task: u32, kind: u32, connection: *mut u32) -> i32;
    fn IOObjectRelease(service: u32) -> i32;
    fn IOServiceClose(connection: u32) -> i32;
    fn IOConnectCallStructMethod(
        connection: u32,
        selector: u32,
        input: *const u8,
        input_size: usize,
        output: *mut u8,
        output_size: *mut usize,
    ) -> i32;
}
struct Smc(u32);
impl Drop for Smc {
    fn drop(&mut self) {
        unsafe {
            IOServiceClose(self.0);
        }
    }
}
impl Smc {
    fn open() -> Option<Self> {
        // SAFETY: the matching call consumes the dictionary. Release the returned service once.
        unsafe {
            let matching = IOServiceMatching(c"AppleSMC".as_ptr());
            if matching.is_null() {
                return None;
            }
            let service = IOServiceGetMatchingService(0, matching);
            if service == 0 {
                return None;
            }
            let mut port = 0;
            let ok = IOServiceOpen(service, mach2::traps::mach_task_self(), 0, &mut port) == 0;
            IOObjectRelease(service);
            ok.then(|| Self(port))
        }
    }
    fn request(&self, key: u32, op: u8, size: u32) -> Option<[u8; 80]> {
        let mut input = [0; 80];
        input[..4].copy_from_slice(&key.to_ne_bytes());
        input[28..32].copy_from_slice(&size.to_ne_bytes());
        input[42] = op;
        let mut output = [0; 80];
        let mut len = output.len();
        // SAFETY: selector 2 reads and writes fixed 80-byte buffers, checked on return.
        let result = unsafe {
            IOConnectCallStructMethod(
                self.0,
                2,
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
                &mut len,
            )
        };
        (result == 0 && len == 80 && output[40] == 0).then_some(output)
    }
    fn read(&self, name: &str, kind: &[u8; 4]) -> Option<f64> {
        let key = u32::from_be_bytes(name.as_bytes().try_into().ok()?);
        let info = self.request(key, 9, 0)?;
        let format = u32::from_ne_bytes(info[32..36].try_into().ok()?).to_be_bytes();
        let size = u32::from_ne_bytes(info[28..32].try_into().ok()?);
        if &format != kind && !(format == *b"flt " && kind != b"ui8 ") {
            return None;
        }
        let length = match &format {
            b"flt " => 4,
            b"ui8 " => 1,
            b"sp78" | b"fpe2" => 2,
            _ => return None,
        };
        if size != length {
            return None;
        }
        let data = self.request(key, 5, length)?;
        let v = &data[48..52];
        Some(match &format {
            b"flt " => f32::from_ne_bytes(v.try_into().ok()?) as f64,
            b"sp78" => i16::from_be_bytes([v[0], v[1]]) as f64 / 256.,
            b"fpe2" => u16::from_be_bytes([v[0], v[1]]) as f64 / 4.,
            _ => f64::from(v[0]),
        })
    }
}
fn keys() -> String {
    let mut brand = [0u8; 128];
    let mut len = brand.len();
    // SAFETY: sysctl writes at most len bytes into the fixed buffer.
    if unsafe {
        libc::sysctlbyname(
            c"machdep.cpu.brand_string".as_ptr(),
            brand.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    } != 0
    {
        return String::new();
    }
    let name = String::from_utf8_lossy(&brand);
    if name.contains("Intel") {
        return "TC0D TCAC TCBC ".to_owned()
            + &(0..=9)
                .map(|i| format!("TC{i}c TC{i}C "))
                .collect::<String>();
    }
    match name.trim_end_matches('\0').split_whitespace().nth(1) {
        Some("M1")=>"Tp09 Tp0T Tp01 Tp05 Tp0D Tp0H Tp0L Tp0P Tp0X Tp0b",
        Some("M2")=>"Tp1h Tp1t Tp1p Tp1l Tp01 Tp05 Tp09 Tp0D Tp0X Tp0b Tp0f Tp0j",
        Some("M3")=>"Te05 Te0L Te0P Te0S Tf04 Tf09 Tf0A Tf0B Tf0D Tf0E Tf44 Tf49 Tf4A Tf4B Tf4D Tf4E",
        Some("M4")=>"Te05 Te0S Te09 Te0H Tp01 Tp05 Tp09 Tp0D Tp0V Tp0Y Tp0b Tp0e",
        Some("M5")=>"Tp00 Tp04 Tp08 Tp0C Tp0G Tp0K Tp0O Tp0R Tp0U Tp0X Tp0a Tp0d Tp0g Tp0j Tp0m Tp0p Tp0u Tp0y",
        Some("M6")=>"Tp0j Tp0g Tp09 Tp07 Tp0m Tp0L Tp0I Tp0d Tp0E Tp0G Tp0b Tp05 Te07 Te08 Te09 Te0c Te0h Te0i",
        _=>""
    }.into()
}
impl Hardware {
    pub(super) fn sample() -> Self {
        let mut result = Self::default();
        // SAFETY: statfs writes one initialized statfs on success.
        let mut fs: libc::statfs = unsafe { zeroed() };
        if unsafe { libc::statfs(c"/".as_ptr(), &mut fs) } == 0
            && fs.f_blocks > 0
            && fs.f_bavail <= fs.f_blocks
        {
            let bytes = u64::from(fs.f_bsize);
            result.disk = Some((
                (fs.f_blocks - fs.f_bavail).saturating_mul(bytes),
                fs.f_blocks.saturating_mul(bytes),
            ));
        }
        let Some(smc) = Smc::open() else {
            return result;
        };
        let temperatures: Vec<_> = keys()
            .split_whitespace()
            .filter_map(|k| smc.read(k, b"sp78"))
            .filter(|&x| x > 0. && x < 130.)
            .collect();
        if !temperatures.is_empty() {
            result.temperature = Some(temperatures.iter().sum::<f64>() / temperatures.len() as f64);
        }
        if let Some(count) = smc.read("FNum", b"ui8 ").filter(|&n| n <= 16.) {
            let speeds: Vec<_> = (0..count as usize)
                .filter_map(|i| smc.read(&format!("F{i:X}Ac"), b"fpe2"))
                .filter(|v| (0. ..=40000.).contains(v))
                .collect();
            if count == 0. || !speeds.is_empty() {
                result.fans = Some(speeds);
            }
        }
        result
    }
}
