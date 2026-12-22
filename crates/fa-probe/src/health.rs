//! The report types live in `fa-core` (the UI reads them too); here, their test fixtures.

pub use fa_core::health::*;

/// Test fixtures: two complete reports, a healthy desktop-like run and a throttling laptop.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use crate::verdict::evaluate;

    fn cpu() -> CpuInfo {
        CpuInfo {
            model: "Intel(R) Core(TM) i5-11400H @ 2.70GHz".into(),
            physical_cores: 6,
            logical_cpus: 12,
            invariant_tsc: true,
            tsc_hz: 2_688_000_000,
            avx2: true,
            avx512: true,
            waitpkg: false,
            mwaitx: false,
        }
    }

    fn module() -> MemoryModule {
        MemoryModule {
            capacity_bytes: 16 << 30,
            configured_speed: Some(3200),
            rated_speed: Some(3200),
            bank: "BANK 0".into(),
        }
    }

    fn memory(modules: Vec<MemoryModule>, read: f64) -> MemoryInfo {
        let p = |kib, ns| CachePoint {
            kib,
            ns_per_load: ns,
        };
        MemoryInfo {
            page_size: "4 Kio".into(),
            latency_curve: vec![p(32, 1.25), p(512, 4.4), p(65_536, 108.0)],
            cache: vec![
                CacheLine {
                    level: 1,
                    topology_kib: 48,
                    detected_kib: Some(48),
                    agrees: true,
                },
                CacheLine {
                    level: 3,
                    topology_kib: 12_288,
                    detected_kib: Some(1_024),
                    agrees: false,
                },
            ],
            bandwidth_threads: 6,
            read_gbs: Some(read),
            write_gbs: Some(30.0),
            copy_gbs: Some(28.0),
            modules: Some(modules),
            modules_error: None,
        }
    }

    fn base(
        timestamp: &str,
        curve: Vec<f64>,
        modules: Vec<MemoryModule>,
        read: f64,
        wake: WakeStats,
    ) -> HealthReport {
        let verdicts = evaluate(
            &curve,
            false,
            Some(4.31),
            Some(&modules),
            Some(read),
            Some(&wake),
        );
        HealthReport {
            schema_version: SCHEMA_VERSION,
            timestamp: timestamp.into(),
            cpu: cpu(),
            frequency: FrequencyInfo {
                load_isa: "AVX-512".into(),
                single_core_peak_ghz: vec![(0, 4.19), (2, 4.31), (4, 4.29)],
                sampler_cpu: 4,
                load_cpus: vec![0, 2, 6, 8, 10],
                curve_ghz: curve,
            },
            memory: memory(modules, read),
            scheduling: Some(wake),
            power: PowerInfo {
                source: "ac".into(),
                scheme: "Consigliati da HP".into(),
                overlay: Some("{00000000-0000-0000-0000-000000000000}".into()),
            },
            gpu: Some(GpuInfo {
                name: "NVIDIA GeForce RTX 3060 Laptop GPU".into(),
                performance_state: "P8".into(),
                power_limit_watts: None,
            }),
            verdicts,
            checks: vec![
                "fréquence : pic mono-cœur et courbe sous charge FMA de 60 s".into(),
                "mémoire : latence, débit, tailles de cache, modules WMI".into(),
                "ordonnancement : latence de réveil du timer haute résolution".into(),
                "alimentation : source, plan, mode".into(),
            ],
        }
    }

    pub fn healthy() -> HealthReport {
        let wake = WakeStats {
            n: 2000,
            p50_us: 520.0,
            p99_us: 2_500.0,
            max_us: 11_000.0,
        };
        base(
            "20261122T101500Z",
            vec![4.09; 60],
            vec![module(), module()],
            32.0,
            wake,
        )
    }

    pub fn throttling_laptop() -> HealthReport {
        let mut curve = vec![4.2; 25];
        curve.extend(vec![3.1; 35]);
        let wake = WakeStats {
            n: 2000,
            p50_us: 600.0,
            p99_us: 7_200.0,
            max_us: 30_000.0,
        };
        base("20261122T103000Z", curve, vec![module()], 22.0, wake)
    }
}
