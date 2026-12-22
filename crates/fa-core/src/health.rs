//! The data of one `fa check` run. One struct, rendered twice (French text for the terminal, JSON for the file and the
//! baseline). The JSON keeps numbers, not translated strings, so later lots can compare runs.
//!
//! Everything derives `deny_unknown_fields`: the baseline is a user-writable file and is read like untrusted input.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

pub const SCHEMA_VERSION: u32 = 1;

/// A number as French text: comma as the decimal separator (`4,09`). The JSON keeps plain numbers.
pub fn fr_num(v: f64, decimals: usize) -> String {
    format!("{v:.decimals$}").replace('.', ",")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HealthReport {
    pub schema_version: u32,
    /// UTC, `YYYYMMDDTHHMMSSZ`.
    pub timestamp: String,
    pub cpu: CpuInfo,
    pub frequency: FrequencyInfo,
    pub memory: MemoryInfo,
    pub scheduling: Option<WakeStats>,
    pub power: PowerInfo,
    pub gpu: Option<GpuInfo>,
    pub verdicts: Vec<Verdict>,
    /// What was checked, in the order of the report (printed when nothing is found).
    pub checks: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CpuInfo {
    pub model: String,
    pub physical_cores: u32,
    pub logical_cpus: u32,
    pub invariant_tsc: bool,
    pub tsc_hz: u64,
    pub avx2: bool,
    pub avx512: bool,
    pub waitpkg: bool,
    pub mwaitx: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrequencyInfo {
    /// ISA of the FMA load ("AVX-512", "AVX2" or "scalaire").
    pub load_isa: String,
    /// Peak clock of each core in turn with one core busy: `(logical CPU, GHz)`.
    pub single_core_peak_ghz: Vec<(u32, f64)>,
    /// Logical CPU whose clock is sampled once per second during the load.
    pub sampler_cpu: u32,
    /// Logical CPUs running the load (one per other physical core; the sampler's core and its SMT sibling excluded).
    pub load_cpus: Vec<u32>,
    /// Median clock of the sampler CPU for each second of the load, in GHz.
    pub curve_ghz: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CachePoint {
    pub kib: u64,
    pub ns_per_load: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheLine {
    pub level: u8,
    pub topology_kib: u64,
    pub detected_kib: Option<u64>,
    pub agrees: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryInfo {
    /// "4 Kio" or "2 Mio" (pages used by the latency chase).
    pub page_size: String,
    pub latency_curve: Vec<CachePoint>,
    pub cache: Vec<CacheLine>,
    pub bandwidth_threads: u32,
    pub read_gbs: Option<f64>,
    pub write_gbs: Option<f64>,
    pub copy_gbs: Option<f64>,
    pub modules: Option<Vec<MemoryModule>>,
    pub modules_error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PowerInfo {
    /// "ac", "battery" or "unknown".
    pub source: String,
    pub scheme: String,
    pub overlay: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verdict {
    pub id: String,
    pub fired: bool,
    pub confidence: Confidence,
    /// The numbers behind the verdict, with the rule thresholds.
    pub evidence: BTreeMap<String, f64>,
    /// The French sentence.
    pub text: String,
}

/// One physical memory module (a DIMM or soldered chip) as WMI reports it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryModule {
    pub capacity_bytes: u64,
    /// `ConfiguredClockSpeed`: what the module runs at. WMI documents it as MHz but reports the data rate in MT/s on
    /// DDR; the raw number is kept and used as MT/s (to confirm on the target machine).
    pub configured_speed: Option<u32>,
    /// `Speed`: the rated speed.
    pub rated_speed: Option<u32>,
    pub bank: String,
}

/// What NVML says about the first GPU.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GpuInfo {
    pub name: String,
    /// "P0".."P15" or "inconnu".
    pub performance_state: String,
    pub power_limit_watts: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WakeStats {
    pub n: usize,
    pub p50_us: f64,
    pub p99_us: f64,
    pub max_us: f64,
}

/// A real report is a few kilobytes; anything above this is refused unread.
pub const BASELINE_MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum BaselineError {
    #[error("baseline is larger than {BASELINE_MAX_BYTES} bytes")]
    TooLarge,
    #[error("baseline does not parse: {0}")]
    Parse(String),
    #[error("baseline schema version {0} is not {SCHEMA_VERSION}")]
    Version(u32),
    #[error("baseline is a link or reparse point")]
    Link,
    #[error("baseline cannot be read: {0}")]
    Io(#[from] io::Error),
}

/// Reads and validates a baseline file (untrusted input: checked on the handle, links refused, no content in errors).
pub fn read_baseline(path: &Path) -> Result<HealthReport, BaselineError> {
    let bytes = crate::untrusted::read_file(path, BASELINE_MAX_BYTES).map_err(|e| match e {
        crate::untrusted::UntrustedError::TooLarge(_) => BaselineError::TooLarge,
        crate::untrusted::UntrustedError::ReparsePoint => BaselineError::Link,
        crate::untrusted::UntrustedError::Io(k) => BaselineError::Io(io::Error::from(k)),
    })?;
    let r: HealthReport = serde_json::from_slice(&bytes).map_err(|e| {
        BaselineError::Parse(format!(
            "{:?} at line {} column {}",
            e.classify(),
            e.line(),
            e.column()
        ))
    })?;
    if r.schema_version != SCHEMA_VERSION {
        return Err(BaselineError::Version(r.schema_version));
    }
    Ok(r)
}
