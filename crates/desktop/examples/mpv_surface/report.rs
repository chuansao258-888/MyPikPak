//! CLI contract (exit code 2 on any violation), run identity and the JSON
//! report writer (schemaVersion 1, never overwrites, M8-R53).
//! `measured_or_null` is the shared null-with-reason seam for report fields.

use std::collections::hash_map::RandomState;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::ffi::{ProbeError, ProbeResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Headless,
    Visible,
    VisibleSmoke,
    ResumeProbe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceKind {
    Parent,
    Child,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedArgs {
    pub mode: Mode,
    pub surface: SurfaceKind,
    pub libmpv: PathBuf,
    pub samples: PathBuf,
    pub probe_json: Option<PathBuf>,
    pub manual_json: Option<PathBuf>,
    pub quick: bool,
    pub resume_phase: Option<String>,
}

/// Pure CLI table. Rules: `--libmpv`, `--samples` mandatory and absolute;
/// headless is the default mode; `--headless` and `--visible` are exclusive;
/// `--visible` requires `--surface parent|child` and `--manual-json`;
/// headless requires `--probe-json`; `--quick` is headless-only.
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<ParsedArgs, Vec<String>> {
    let mut errors = Vec::new();
    let mut mode = None;
    let mut surface = None;
    let mut libmpv = None;
    let mut samples = None;
    let mut probe_json = None;
    let mut manual_json = None;
    let mut quick = false;
    let mut resume_phase = None;
    let mut seen = std::collections::HashSet::new();

    let mut iter = args.into_iter().peekable();
    while let Some(flag) = iter.next() {
        if !seen.insert(flag.clone()) {
            errors.push(format!("duplicate flag {flag}"));
        }
        let mut take_value = |what: &str, errors: &mut Vec<String>| -> Option<String> {
            match iter.peek() {
                Some(v) if !v.starts_with("--") => Some(iter.next().expect("peeked")),
                _ => {
                    errors.push(format!("{flag} is missing its {what} value"));
                    None
                }
            }
        };
        match flag.as_str() {
            "--headless" => {
                if mode.replace(Mode::Headless).is_some() {
                    errors.push("only one of --headless/--visible".into());
                }
            }
            "--visible" => {
                if mode.replace(Mode::Visible).is_some() {
                    errors.push("only one of --headless/--visible/--visible-smoke".into());
                }
            }
            "--visible-smoke" => {
                if mode.replace(Mode::VisibleSmoke).is_some() {
                    errors.push("only one of --headless/--visible/--visible-smoke".into());
                }
            }
            "--resume-probe" => {
                if mode.replace(Mode::ResumeProbe).is_some() {
                    errors.push(
                        "only one of --headless/--visible/--visible-smoke/--resume-probe".into(),
                    );
                }
            }
            "--resume-phase" => {
                if let Some(v) = take_value("resume phase", &mut errors) {
                    if crate::resume_env::phase_names().contains(&v.as_str()) {
                        resume_phase = Some(v);
                    } else {
                        let known = crate::resume_env::phase_names().join(",");
                        errors.push(format!("--resume-phase must be one of {known}, got {v}"));
                    }
                }
            }
            "--surface" => {
                if let Some(v) = take_value("surface", &mut errors) {
                    match v.as_str() {
                        "parent" => surface = Some(SurfaceKind::Parent),
                        "child" => surface = Some(SurfaceKind::Child),
                        other => {
                            errors.push(format!("--surface must be parent|child, got {other}"))
                        }
                    }
                }
            }
            "--libmpv" => libmpv = take_value("dll path", &mut errors),
            "--samples" => samples = take_value("samples dir", &mut errors),
            "--probe-json" => probe_json = take_value("probe json path", &mut errors),
            "--manual-json" => manual_json = take_value("manual json path", &mut errors),
            "--quick" => quick = true,
            other => errors.push(format!("unknown argument {other}")),
        }
    }

    let mode = mode.unwrap_or(Mode::Headless); // default is headless
    let mut check_abs = |value: Option<String>, what: &str| -> Option<PathBuf> {
        let v = value?;
        let path = Path::new(&v);
        if !path.is_absolute() {
            errors.push(format!("{what} must be an absolute path, got {v}"));
            return None;
        }
        Some(path.to_path_buf())
    };
    let libmpv = check_abs(libmpv, "--libmpv");
    let samples_dir = check_abs(samples, "--samples");
    let probe_json = check_abs(probe_json, "--probe-json");
    let manual_json = check_abs(manual_json, "--manual-json");
    if !seen.contains("--libmpv") {
        errors.push("--libmpv <abs dll> is required".into());
    }
    if !seen.contains("--samples") {
        errors.push("--samples <abs dir> is required".into());
    }
    if libmpv
        .as_ref()
        .is_some_and(|p| !p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dll")))
    {
        errors.push("--libmpv must point at the DLL file itself".into());
    }
    match mode {
        Mode::Headless => {
            if manual_json.is_some() {
                errors.push("--manual-json is only valid with --visible".into());
            }
            if probe_json.is_none() {
                errors.push("--probe-json <abs file> is required for headless".into());
            }
        }
        Mode::Visible => {
            if surface.is_none() {
                errors.push("--visible requires --surface parent|child".into());
            }
            if manual_json.is_none() {
                errors.push("--manual-json <abs file> is required for --visible".into());
            }
            if quick {
                errors.push("--quick is headless-only".into());
            }
            if probe_json.is_some() {
                errors.push("--probe-json is headless-only".into());
            }
        }
        Mode::VisibleSmoke => {
            if surface.is_none() {
                errors.push("--visible-smoke requires --surface parent|child".into());
            }
            if manual_json.is_none() {
                errors.push("--manual-json <abs file> is required for --visible-smoke".into());
            }
            if quick {
                errors.push("--quick is headless-only".into());
            }
        }
        Mode::ResumeProbe => {
            if probe_json.is_none() {
                errors.push("--probe-json <abs file> is required for --resume-probe".into());
            }
            if manual_json.is_some() {
                errors.push("--manual-json is only valid with --visible".into());
            }
            if quick {
                errors.push("--quick is headless-only".into());
            }
            if surface.is_some() {
                errors.push("--surface is visible-only".into());
            }
        }
    }
    if resume_phase.is_some() && mode != Mode::ResumeProbe {
        errors.push("--resume-phase is only valid with --resume-probe".into());
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(ParsedArgs {
        mode,
        surface: surface.unwrap_or(SurfaceKind::Parent),
        libmpv: libmpv.ok_or_else(|| vec!["--libmpv <abs dll> is required".to_string()])?,
        samples: samples_dir.ok_or_else(|| vec!["--samples <abs dir> is required".to_string()])?,
        probe_json,
        manual_json,
        quick,
        resume_phase,
    })
}

/// Random per-run id (M8-R53): timestamp plus machine entropy, hex tail.
pub fn run_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            ^ ((std::process::id() as u64) << 32),
    );
    let salt = hasher.finish();
    format!("{}-{:08x}", chrono_like_stamp(), salt & 0xffff_ffff)
}

/// UTC-ish "yyyyMMdd-HHmmss" built from civil time without new crates.
pub fn chrono_like_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let (y, mo, d, h, mi, s) = civil_from_secs(secs);
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}")
}

/// Days-from-civil algorithm (Howard Hinnant), inlined to avoid a crate.
pub fn civil_from_secs(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, mi, s) = (
        (rem / 3600) as u32,
        (rem % 3600 / 60) as u32,
        (rem % 60) as u32,
    );
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d, h, mi, s)
}

/// Writes a brand-new file; refuses to overwrite any existing one (M8-R53).
pub fn write_report_new(path: &Path, json: &serde_json::Value) -> ProbeResult<PathBuf> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| ProbeError::Win32(format!("create {}: {e}", parent.display())))?;
    }
    let mut file = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(ProbeError::Usage(format!(
                "refusing to overwrite existing report {}",
                path.display()
            )));
        }
        Err(e) => return Err(ProbeError::Win32(format!("create {}: {e}", path.display()))),
    };
    let pretty = serde_json::to_string_pretty(json)
        .map_err(|e| ProbeError::Usage(format!("serialize report: {e}")))?;
    file.write_all(pretty.as_bytes())
        .and_then(|()| file.flush())
        .map_err(|e| ProbeError::Win32(format!("write {}: {e}", path.display())))?;
    Ok(path.to_path_buf())
}

/// Top-level report skeleton (schemaVersion 1). All optional measurements
/// serialize as null; reasons land in `unmeasuredReasons` (M8-R53).
#[derive(Default)]
pub struct ReportBuilder {
    pub run_id: String,
    pub started_at: String,
    pub finished_at: std::sync::Mutex<Option<String>>,
    pub environment: serde_json::Map<String, serde_json::Value>,
    pub samples: Vec<serde_json::Value>,
    pub release: Vec<serde_json::Value>,
    pub tracks: Option<serde_json::Value>,
    pub gate: serde_json::Map<String, serde_json::Value>,
    pub errors: Vec<String>,
    pub unmeasured_reasons: std::collections::BTreeMap<String, String>,
    pub blocked_items: Vec<String>,
}

impl ReportBuilder {
    pub fn new(run_id: String, started_at: String) -> Self {
        Self {
            run_id,
            started_at,
            ..Default::default()
        }
    }

    pub fn note_unmeasured(&mut self, key: &str, reason: &str) {
        self.unmeasured_reasons
            .insert(key.to_string(), reason.to_string());
    }

    pub fn mark_blocked(&mut self, item: &str, reason: &str) {
        self.blocked_items.push(format!("{item}: {reason}"));
    }

    pub fn to_json(&self) -> serde_json::Value {
        let status = if self.blocked_items.is_empty() {
            "ok"
        } else {
            "BLOCKED"
        };
        serde_json::json!({
            "schemaVersion": 1,
            "runId": self.run_id,
            "status": status,
            "startedAt": self.started_at,
            "finishedAt": self.finished_at.lock().unwrap().clone(),
            "environment": serde_json::Value::Object(self.environment.clone()),
            "samples": self.samples,
            "release": self.release,
            "tracks": self.tracks,
            "gate": serde_json::Value::Object(self.gate.clone()),
            "errors": self.errors,
            "unmeasuredReasons": self.unmeasured_reasons,
            "blockedItems": self.blocked_items,
        })
    }
}

/// `measured` returns the value for JSON or null, recording the reason when
/// the measurement is absent (M8-R53: no invented defaults, ever).
pub fn measured_or_null(
    value: Option<serde_json::Value>,
    key: &str,
    reasons: &mut std::collections::BTreeMap<String, String>,
) -> serde_json::Value {
    match value {
        Some(v) => v,
        None => {
            reasons.insert(key.to_string(), format!("not measured: {key}"));
            serde_json::Value::Null
        }
    }
}

pub fn finish(builder: &mut ReportBuilder, path: &Path) -> ProbeResult<PathBuf> {
    *builder.finished_at.lock().unwrap() = Some(chrono_like_stamp());
    write_report_new(path, &builder.to_json())
}
