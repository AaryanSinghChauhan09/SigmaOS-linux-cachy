//! SigmaOS-linux-cachy — performance tuning audit inspired by
//! CachyOS conventions: cpufreq governor/EPP, THP mode, scheduler
//! knobs, gamemode, and cache-related sysfs state.
//!
//! Reads real sysfs/procfs: /sys/devices/system/cpu/cpufreq/policy*,
//! /sys/kernel/mm/transparent_hugepage/*, /proc/sys/kernel/sched_*.

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct CpuPolicy {
    pub id: String,
    pub affected_cpus: Vec<u32>,
    pub governor: String,
    pub available_governors: Vec<String>,
    pub epp: Option<String>, // energy_performance_preference
    pub epp_available: Vec<String>,
    pub min_freq: u64, // kHz
    pub max_freq: u64,
    pub base_freq: u64,
}

/// Parse a cpulist like "0-3,5,7-9" into cpu ids.
pub fn parse_cpulist(s: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for part in s.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(lo), Ok(hi)) = (a.parse::<u32>(), b.parse::<u32>()) {
                out.extend(lo..=hi);
            }
        } else if let Ok(n) = part.parse::<u32>() {
            out.push(n);
        }
    }
    out
}

/// Read one cpufreq policy dir.
fn read_policy(dir: &Path) -> Option<CpuPolicy> {
    let rd = |f: &str| {
        std::fs::read_to_string(dir.join(f))
            .ok()
            .map(|s| s.trim().to_string())
    };
    let affected = rd("affected_cpus")
        .map(|s| parse_cpulist(&s))
        .unwrap_or_default();
    let gov = rd("scaling_governor").unwrap_or_default();
    let avail = rd("scaling_available_governors")
        .map(|s| s.split_whitespace().map(String::from).collect())
        .unwrap_or_default();
    let epp = rd("energy_performance_preference");
    let epp_avail = rd("energy_performance_available_preferences")
        .map(|s| s.split_whitespace().map(String::from).collect())
        .unwrap_or_default();
    let khz = |f: &str| rd(f).and_then(|s| s.parse().ok()).unwrap_or(0);
    Some(CpuPolicy {
        id: dir.file_name()?.to_string_lossy().to_string(),
        affected_cpus: affected,
        governor: gov,
        available_governors: avail,
        epp,
        epp_available: epp_avail,
        min_freq: khz("scaling_min_freq"),
        max_freq: khz("scaling_max_freq"),
        base_freq: khz("cpuinfo_max_freq"),
    })
}

/// Enumerate all cpufreq policies under a sysfs root.
pub fn policies(root: &Path) -> Vec<CpuPolicy> {
    let base = root.join("sys/devices/system/cpu/cpufreq");
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&base) else {
        return out;
    };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with("policy") {
            if let Some(p) = read_policy(&e.path()) {
                out.push(p);
            }
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// THP mode from /sys/kernel/mm/transparent_hugepage/enabled ([x] marked).
pub fn thp_mode(root: &Path) -> Option<String> {
    let t =
        std::fs::read_to_string(root.join("sys/kernel/mm/transparent_hugepage/enabled")).ok()?;
    for tok in t.split_whitespace() {
        if let Some(inner) = tok.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            return Some(inner.to_string());
        }
    }
    None
}

/// /proc/sys/kernel/sched_* numeric knobs.
pub fn sched_knobs(root: &Path) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    let base = root.join("proc/sys/kernel");
    let Ok(rd) = std::fs::read_dir(&base) else {
        return m;
    };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with("sched_") {
            if let Ok(v) = std::fs::read_to_string(e.path()) {
                m.insert(n, v.trim().to_string());
            }
        }
    }
    m
}

/// Gaming/low-latency posture assessment.
#[derive(Debug, Clone)]
pub struct TuningReport {
    pub policies: Vec<CpuPolicy>,
    pub thp: Option<String>,
    pub sched: BTreeMap<String, String>,
    pub gamemode_present: bool,
    pub cpupower_present: bool,
    pub notes: Vec<String>,
}

pub fn audit(root: &Path, gamemode: bool, cpupower: bool) -> TuningReport {
    let pols = policies(root);
    let thp = thp_mode(root);
    let sched = sched_knobs(root);
    let mut notes = Vec::new();
    for p in &pols {
        if p.governor == "powersave" {
            notes.push(format!("{}: powersave governor (latency unfriendly)", p.id));
        }
        if let Some(epp) = &p.epp {
            if epp == "power" {
                notes.push(format!("{}: EPP=power (battery-biased)", p.id));
            }
        }
        if p.min_freq > 0 && p.max_freq > 0 && p.min_freq == p.max_freq {
            notes.push(format!("{}: freq locked at {}kHz", p.id, p.min_freq));
        }
    }
    if thp.as_deref() == Some("always") {
        notes.push("THP=always (can add latency on some workloads)".into());
    }
    TuningReport {
        policies: pols,
        thp,
        sched,
        gamemode_present: gamemode,
        cpupower_present: cpupower,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_cpulist() {
        assert_eq!(parse_cpulist("0-3,5,7-9"), vec![0, 1, 2, 3, 5, 7, 8, 9]);
        assert_eq!(parse_cpulist("4"), vec![4]);
    }

    #[test]
    fn reads_policy() {
        let r = std::env::temp_dir().join("lc-sys");
        let d = r.join("sys/devices/system/cpu/cpufreq/policy0");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("affected_cpus"), "0-7").unwrap();
        fs::write(d.join("scaling_governor"), "schedutil\n").unwrap();
        fs::write(
            d.join("scaling_available_governors"),
            "performance powersave schedutil\n",
        )
        .unwrap();
        fs::write(d.join("energy_performance_preference"), "balance_power\n").unwrap();
        fs::write(d.join("scaling_min_freq"), "400000\n").unwrap();
        fs::write(d.join("scaling_max_freq"), "4900000\n").unwrap();
        fs::write(d.join("cpuinfo_max_freq"), "4900000\n").unwrap();
        let ps = policies(&r);
        assert_eq!(ps.len(), 1);
        assert_eq!(ps[0].governor, "schedutil");
        assert_eq!(ps[0].affected_cpus.len(), 8);
        assert_eq!(ps[0].epp.as_deref(), Some("balance_power"));
        fs::remove_dir_all(&r).ok();
    }
}
