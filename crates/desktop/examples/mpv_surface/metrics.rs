//! Raw measurement primitives: percentiles, CPU sampling, per-process
//! resource counts and the M8-R49 growth rule (probe-side policy table).

use crate::ffi::{ProbeError, ProbeResult};

/// Nearest-rank percentile over unsorted samples; `q` in [0, 100].
/// Table (used by tests): for [1..=100], p50=50, p95=95, p100=100.
pub fn percentile(samples: &[f64], q: f64) -> Option<f64> {
    if samples.is_empty() || !(0.0..=100.0).contains(&q) {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let rank = (q / 100.0 * sorted.len() as f64)
        .ceil()
        .clamp(1.0, sorted.len() as f64);
    Some(sorted[(rank as usize) - 1])
}

#[derive(Clone, Copy, Debug)]
pub struct LatencyStats {
    pub count: usize,
    pub p50: f64,
    pub p95: f64,
    pub max: f64,
}

impl LatencyStats {
    pub fn from_millis(samples: &[f64]) -> Option<Self> {
        Some(Self {
            count: samples.len(),
            p50: percentile(samples, 50.0)?,
            p95: percentile(samples, 95.0)?,
            max: percentile(samples, 100.0)?,
        })
    }

    pub fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "count": self.count,
            "p50Ms": self.p50,
            "p95Ms": self.p95,
            "maxMs": self.max,
        })
    }
}

/// Deterministic PRNG for the fixed-seed seek targets (no new crates).
pub struct Lcg(pub u64);

impl Lcg {
    pub const SEEK_SEED: u64 = 0x5EED_1234_ABCD_0001;

    pub fn next_u64(&mut self) -> u64 {
        // Numerical Recipes LCG constants.
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 11
    }

    /// Uniform value in [low, high].
    pub fn range(&mut self, low: i64, high: i64) -> i64 {
        if high <= low {
            return low;
        }
        let span = (high - low + 1) as u64;
        low + (self.next_u64() % span) as i64
    }
}

// ---------------------------------------------------------------------------
// Time and CPU
// ---------------------------------------------------------------------------

pub fn qpc_now() -> i64 {
    let mut v = 0i64;
    unsafe {
        // SAFETY: QueryPerformanceCounter accepts a valid i64 out-pointer.
        windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut v);
    }
    v
}

pub fn qpc_frequency() -> i64 {
    let mut f = 0i64;
    unsafe {
        // SAFETY: QueryPerformanceFrequency accepts a valid i64 out-pointer.
        windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&mut f);
    }
    f
}

pub fn millis_between(q0: i64, q1: i64, freq: i64) -> f64 {
    if freq <= 0 {
        return 0.0;
    }
    (q1 - q0) as f64 * 1000.0 / freq as f64
}

#[derive(Clone, Copy, Debug)]
pub struct CpuTimes {
    pub kernel_100ns: u64,
    pub user_100ns: u64,
    pub wall_qpc: i64,
}

pub fn process_cpu_snapshot() -> ProbeResult<CpuTimes> {
    let mut creation = windows_sys::Win32::Foundation::FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut exit, mut kernel, mut user) = (creation, creation, creation);
    let ok = unsafe {
        // SAFETY: GetCurrentProcess is the pseudo-handle for this process;
        // the four out-pointers are valid FILETIME storage.
        windows_sys::Win32::System::Threading::GetProcessTimes(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        return Err(ProbeError::Win32(format!(
            "GetProcessTimes failed: {}",
            crate::window::last_error()
        )));
    }
    Ok(CpuTimes {
        kernel_100ns: filetime_u64(&kernel),
        user_100ns: filetime_u64(&user),
        wall_qpc: qpc_now(),
    })
}

fn filetime_u64(ft: &windows_sys::Win32::Foundation::FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

/// (per-core percent, whole-machine percent) between two snapshots.
pub fn cpu_percent(t0: &CpuTimes, t1: &CpuTimes, cores: usize) -> (f64, f64) {
    let proc_ns = (t1.kernel_100ns.saturating_sub(t0.kernel_100ns)
        + t1.user_100ns.saturating_sub(t0.user_100ns)) as f64;
    let freq = qpc_frequency();
    let wall_ns = if freq > 0 {
        (t1.wall_qpc - t0.wall_qpc) as f64 * 1_000_000_000.0 / freq as f64 / 10.0
    } else {
        0.0
    };
    if wall_ns <= 0.0 {
        return (0.0, 0.0);
    }
    let per_core = proc_ns / wall_ns * 100.0;
    let machine = per_core / cores.max(1) as f64;
    (per_core, machine)
}

pub fn cpu_count() -> usize {
    unsafe {
        // SAFETY: SYSTEM_INFO is fully initialized by GetSystemInfo.
        let mut si =
            std::mem::zeroed::<windows_sys::Win32::System::SystemInformation::SYSTEM_INFO>();
        windows_sys::Win32::System::SystemInformation::GetSystemInfo(&mut si);
        si.dwNumberOfProcessors.max(1) as usize
    }
}

/// e.g. "10.0.26300" — from ntdll!RtlGetVersion (GetVersionEx is lying).
pub fn os_build() -> String {
    type RtlGetVersionFn = unsafe extern "system" fn(*mut std::ffi::c_void) -> i32;
    unsafe {
        // SAFETY: GetModuleHandleW(NULL) is valid for already-loaded modules.
        let ntdll = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(
            "ntdll.dll\0".encode_utf16().collect::<Vec<u16>>().as_ptr(),
        );
        if ntdll.is_null() {
            return "unknown".into();
        }
        let name = b"RtlGetVersion\0";
        // SAFETY: RtlGetVersion is a documented ntdll export; the
        // OSVERSIONINFOW layout matches the declared size field.
        let proc = windows_sys::Win32::System::LibraryLoader::GetProcAddress(ntdll, name.as_ptr());
        if proc.is_none() {
            return "unknown".into();
        }
        let func: RtlGetVersionFn = std::mem::transmute(proc.unwrap());
        #[repr(C)]
        struct OsVersionInfo {
            size: u32,
            major: u32,
            minor: u32,
            build: u32,
            platform: u32,
            csd: [u16; 128],
        }
        let mut info = std::mem::zeroed::<OsVersionInfo>();
        info.size = std::mem::size_of::<OsVersionInfo>() as u32;
        if func(std::ptr::addr_of_mut!(info) as *mut std::ffi::c_void) == 0 {
            format!("{}.{}.{}", info.major, info.minor, info.build)
        } else {
            "unknown".into()
        }
    }
}

pub fn cpu_model() -> String {
    std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_else(|_| "unknown".into())
}

// ---------------------------------------------------------------------------
// Resource counts (M8-R49)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessCounts {
    pub threads: usize,
    pub handles: usize,
    pub user_objects: usize,
    pub gdi_objects: usize,
}

pub fn process_counts() -> ProbeResult<ProcessCounts> {
    let threads = thread_count()?;
    let handles = handle_count()?;
    let (user_objects, gdi_objects) = gui_resources()?;
    Ok(ProcessCounts {
        threads,
        handles,
        user_objects,
        gdi_objects,
    })
}

fn thread_count() -> ProbeResult<usize> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp as th;
    let pid = std::process::id();
    let snapshot = unsafe {
        // SAFETY: TH32CS_SNAPTHREAD with pid 0 snapshots all threads.
        th::CreateToolhelp32Snapshot(th::TH32CS_SNAPTHREAD, 0)
    };
    if snapshot as isize == -1 || snapshot.is_null() {
        return Err(ProbeError::Win32("CreateToolhelp32Snapshot failed".into()));
    }
    let mut count = 0usize;
    unsafe {
        // SAFETY: entry is valid TOOLHELP storage with dwSize set.
        let mut entry: th::THREADENTRY32 = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<th::THREADENTRY32>() as u32;
        if th::Thread32First(snapshot, &mut entry) != 0 {
            loop {
                if entry.th32OwnerProcessID == pid {
                    count += 1;
                }
                if th::Thread32Next(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        // SAFETY: close the snapshot handle created above.
        windows_sys::Win32::Foundation::CloseHandle(snapshot);
    }
    Ok(count)
}

fn handle_count() -> ProbeResult<usize> {
    let mut count = 0u32;
    let ok = unsafe {
        // SAFETY: pseudo-handle plus valid out-pointer.
        windows_sys::Win32::System::Threading::GetProcessHandleCount(
            windows_sys::Win32::System::Threading::GetCurrentProcess(),
            &mut count,
        )
    };
    if ok == 0 {
        Err(ProbeError::Win32("GetProcessHandleCount failed".into()))
    } else {
        Ok(count as usize)
    }
}

fn gui_resources() -> ProbeResult<(usize, usize)> {
    use windows_sys::Win32::System::Threading::{
        GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
    };
    let user = unsafe {
        // SAFETY: pseudo-handle plus valid flag constants.
        GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS)
    };
    let gdi = unsafe {
        // SAFETY: same as above for GDI objects.
        GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS)
    };
    if user == u32::MAX && gdi == u32::MAX {
        let err = crate::window::last_error();
        if err != 0 {
            return Err(ProbeError::Win32(format!("GetGuiResources failed: {err}")));
        }
    }
    Ok((user as usize, gdi as usize))
}

// ---------------------------------------------------------------------------
// Growth rule (M8-R49): counts must not grow with the round number beyond a
// small jitter budget, ignoring the first rounds as warm-up.
// ---------------------------------------------------------------------------

pub const GROWTH_WARMUP_ROUNDS: usize = 3;

/// Per-metric jitter budgets (absolute count slack after warm-up).
pub fn growth_budget(metric: &str) -> Option<usize> {
    match metric {
        "threads" => Some(2),
        "userObjects" => Some(2),
        "gdiObjects" => Some(2),
        "handles" => Some(256),
        _ => None,
    }
}

/// Passes when the spread (max - min) of the post-warm-up samples stays
/// within the metric budget; a monotone climb or a late spike fails.
pub fn growth_ok(series: &[usize], budget: usize, warmup: usize) -> bool {
    let rest = &series[series.len().min(warmup)..];
    let Some(&peak) = rest.iter().max() else {
        return true;
    };
    let Some(&low) = rest.iter().min() else {
        return true;
    };
    peak - low <= budget
}

pub fn growth_verdicts(rounds: &[ProcessCounts]) -> serde_json::Value {
    let series =
        |pick: fn(&ProcessCounts) -> usize| -> Vec<usize> { rounds.iter().map(pick).collect() };
    let mut out = serde_json::Map::new();
    for (key, pick) in [
        ("threads", pick_threads as fn(&ProcessCounts) -> usize),
        ("handles", pick_handles),
        ("userObjects", pick_user),
        ("gdiObjects", pick_gdi),
    ] {
        let values = series(pick);
        let budget = growth_budget(key).unwrap_or(0);
        out.insert(
            key.into(),
            serde_json::json!({
                "values": values,
                "budget": budget,
                "warmupRounds": GROWTH_WARMUP_ROUNDS,
                "pass": growth_ok(&values, budget, GROWTH_WARMUP_ROUNDS),
            }),
        );
    }
    serde_json::Value::Object(out)
}

pub fn pick_threads(c: &ProcessCounts) -> usize {
    c.threads
}
pub fn pick_handles(c: &ProcessCounts) -> usize {
    c.handles
}
pub fn pick_user(c: &ProcessCounts) -> usize {
    c.user_objects
}
pub fn pick_gdi(c: &ProcessCounts) -> usize {
    c.gdi_objects
}

// ---------------------------------------------------------------------------
// Sample-analysis helpers (raw-value computations over mpv property data).
// ---------------------------------------------------------------------------

/// fps from real mpv properties only: container-fps, then video-params/fps.
pub fn read_fps(player: &crate::player::Player) -> ProbeResult<(f64, serde_json::Value)> {
    if let Ok(f) = player.get_property_double("container-fps")
        && f > 0.0
        && f.is_finite()
    {
        return Ok((f, serde_json::json!({"fps": f, "source": "container-fps"})));
    }
    let node = player.get_property_node("video-params")?;
    let f = node
        .get("fps")
        .and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
        .filter(|v| *v > 0.0)
        .ok_or_else(|| ProbeError::NotMeasured("video-params/fps unusable".into()))?;
    Ok((
        f,
        serde_json::json!({"fps": f, "source": "video-params/fps"}),
    ))
}

/// Counts drift (shown > target+1), regressions (shown < target-1) and
/// decodes over the per-seek rows (M8-R47 judgement inputs).
pub fn score_seeks(seeks: &[serde_json::Value]) -> (usize, usize, usize) {
    let (mut drift, mut regress, mut decoded) = (0usize, 0usize, 0usize);
    for s in seeks {
        let (Some(target), Some(shown)) = (s["targetFrame"].as_i64(), s["shownFrame"].as_i64())
        else {
            continue;
        };
        decoded += 1;
        if shown > target + 1 {
            drift += 1;
        }
        if shown < target - 1 {
            regress += 1;
        }
    }
    (drift, regress, decoded)
}

pub fn track_ids(list: &serde_json::Value, kind: &str) -> Vec<i64> {
    filter_tracks(list, kind, None)
}

pub fn selected_ids(list: &serde_json::Value, kind: &str) -> Vec<i64> {
    filter_tracks(list, kind, Some(true))
}

fn filter_tracks(list: &serde_json::Value, kind: &str, selected: Option<bool>) -> Vec<i64> {
    list.as_array()
        .map(|arr| {
            arr.iter()
                .filter(|t| t["type"].as_str() == Some(kind))
                .filter(|t| selected.is_none_or(|s| t["selected"].as_bool() == Some(s)))
                .filter_map(|t| t["id"].as_i64())
                .collect()
        })
        .unwrap_or_default()
}
