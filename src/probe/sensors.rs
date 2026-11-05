//! Live clock speed and temperature, from what Windows and the NVIDIA driver expose.
//! There is no per-core CPU temperature here: that needs a kernel driver.

use crate::win::{system_fn, wide};
use std::ffi::c_void;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::core::PCWSTR;

#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    pub cpu_mhz: Option<f64>,
    /// Hottest ACPI zone. On many laptops it tracks the CPU, on some it never moves.
    pub zone_celsius: Option<f64>,
    pub gpu_celsius: Option<u32>,
}

pub struct Sensors {
    query: PDH_HQUERY,
    performance: Option<PDH_HCOUNTER>,
    base_mhz: Option<PDH_HCOUNTER>,
    zones: Option<PDH_HCOUNTER>,
    nvidia: Option<Nvidia>,
}

impl Sensors {
    pub fn open() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let add = |path: &str| {
            let path = wide(path);
            let mut counter = PDH_HCOUNTER::default();
            let status =
                unsafe { PdhAddEnglishCounterW(query, PCWSTR(path.as_ptr()), 0, &mut counter) };
            (status == 0).then_some(counter)
        };
        let sensors = Self {
            performance: add(r"\Processor Information(_Total)\% Processor Performance"),
            base_mhz: add(r"\Processor Information(_Total)\Processor Frequency"),
            zones: add(r"\Thermal Zone Information(*)\Temperature"),
            nvidia: Nvidia::open(),
            query,
        };
        // Rates need an earlier sample to compare against.
        unsafe { PdhCollectQueryData(query) };
        Some(sensors)
    }

    pub fn read(&self) -> Reading {
        unsafe { PdhCollectQueryData(self.query) };
        let speed = self.performance.and_then(value);
        let base = self.base_mhz.and_then(value);
        Reading {
            cpu_mhz: speed.zip(base).map(|(s, b)| s * b / 100.0),
            zone_celsius: self.zones.and_then(hottest),
            gpu_celsius: self.nvidia.as_ref().and_then(Nvidia::celsius),
        }
    }
}

impl Drop for Sensors {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

fn value(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut out = PDH_FMT_COUNTERVALUE::default();
    let status = unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut out) };
    (status == 0).then(|| unsafe { out.Anonymous.doubleValue })
}

fn hottest(counter: PDH_HCOUNTER) -> Option<f64> {
    let (mut bytes, mut count) = (0u32, 0u32);
    unsafe {
        PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None);
        if bytes == 0 {
            return None;
        }
        // The names are stored after the items in the same buffer, hence bytes, not count.
        let items = (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
        let mut buf = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); items];
        let status = PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut bytes,
            &mut count,
            Some(buf.as_mut_ptr()),
        );
        if status != 0 {
            return None;
        }
        buf[..count as usize]
            .iter()
            .map(|i| i.FmtValue.Anonymous.doubleValue - 273.15)
            .filter(|c| (1.0..130.0).contains(c))
            .reduce(f64::max)
    }
}

/// NVIDIA's management library ships with the driver.
struct Nvidia {
    device: *mut c_void,
    temperature: unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32,
}

impl Nvidia {
    fn open() -> Option<Self> {
        const DLL: &str = "nvml.dll";
        unsafe {
            let init: unsafe extern "C" fn() -> i32 = system_fn(DLL, "nvmlInit_v2")?;
            let get: unsafe extern "C" fn(u32, *mut *mut c_void) -> i32 =
                system_fn(DLL, "nvmlDeviceGetHandleByIndex_v2")?;
            let temperature = system_fn(DLL, "nvmlDeviceGetTemperature")?;
            let mut device = std::ptr::null_mut();
            (init() == 0 && get(0, &mut device) == 0).then_some(Self { device, temperature })
        }
    }

    fn celsius(&self) -> Option<u32> {
        let mut t = 0;
        (unsafe { (self.temperature)(self.device, 0, &mut t) } == 0).then_some(t)
    }
}
