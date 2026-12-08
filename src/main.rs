use sigmaos_linux_cachy::*;
use std::path::Path;
use std::process::Command;

fn which(b: &str) -> bool {
    Command::new("which")
        .arg(b)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn main() {
    let r = audit(Path::new("/"), which("gamemoded"), which("cpupower"));
    println!("cpufreq policies: {}", r.policies.len());
    for p in &r.policies {
        println!(
            "  {} cpus={}-{} gov={} epp={:?} freq={}-{}MHz",
            p.id,
            p.affected_cpus.first().unwrap_or(&0),
            p.affected_cpus.last().unwrap_or(&0),
            p.governor,
            p.epp,
            p.min_freq / 1000,
            p.max_freq / 1000
        );
    }
    println!("THP: {:?}", r.thp);
    println!(
        "gamemode: {} cpupower: {}",
        r.gamemode_present, r.cpupower_present
    );
    println!("sched knobs: {}", r.sched.len());
    for (k, v) in r.sched.iter().take(8) {
        println!("  {k} = {v}");
    }
    println!("notes:");
    for n in &r.notes {
        println!("  ! {n}");
    }
}
