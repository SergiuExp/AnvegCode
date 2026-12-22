//! Temporary: what the app costs while idle, as a report to paste into a
//! chat. It exists to judge the display-link patch
//! (`vendor/gpui-pre-macos/PATCHED.md`): CPU time alone is too coarse, so
//! this counts wake-ups too, with the patch's pausing on and off in turn.
//!
//! The report holds counts only: no names, paths or accounts.

use std::fmt::Write as _;
use std::time::Duration;

/// The process's counters since it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    pub cpu: Duration,
    pub context_switches: u64,
    /// macOS only.
    pub power: Option<Power>,
    /// The windows' frame counters; macOS only.
    pub frames: Option<Frames>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Power {
    /// Wake-ups from interrupts (timers, the display, input).
    pub interrupt_wakeups: u64,
    /// The part of those that woke an idle processor: Activity Monitor's
    /// "Idle Wake Ups".
    pub idle_wakeups: u64,
    pub instructions: u64,
    /// The kernel's own unit; for comparing only.
    pub energy: u64,
    /// Bytes, as Activity Monitor's "Memory" (not a counter).
    pub memory: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frames {
    /// Display refreshes that reached the main thread.
    pub refreshes: u64,
    pub drawn: u64,
    /// How often a paused window started asking for frames again.
    pub joins: u64,
}

/// One measured stretch of time.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// Idle windows pause (the patch works), or keep asking for frames.
    pub pausing: bool,
    pub time: Duration,
    pub start: Sample,
    pub end: Sample,
}

type Value = fn(&Part) -> Option<f64>;

impl Part {
    fn rate(&self, start: u64, end: u64) -> f64 {
        end.saturating_sub(start) as f64 / self.time.as_secs_f64().max(0.001)
    }

    fn power_rate(&self, of: fn(&Power) -> u64) -> Option<f64> {
        Some(self.rate(of(self.start.power.as_ref()?), of(self.end.power.as_ref()?)))
    }

    fn frame_rate(&self, of: fn(&Frames) -> u64) -> Option<f64> {
        Some(self.rate(of(self.start.frames.as_ref()?), of(self.end.frames.as_ref()?)))
    }
}

/// Row name, decimals, value.
const ROWS: &[(&str, usize, Value)] = &[
    ("CPU %", 3, |p| {
        let used = p.end.cpu.saturating_sub(p.start.cpu).as_secs_f64();
        Some(used / p.time.as_secs_f64().max(0.001) * 100.0)
    }),
    ("Interrupt wake-ups/s", 1, |p| p.power_rate(|w| w.interrupt_wakeups)),
    ("Idle wake-ups/s", 1, |p| p.power_rate(|w| w.idle_wakeups)),
    ("Context switches/s", 1, |p| {
        Some(p.rate(p.start.context_switches, p.end.context_switches))
    }),
    ("Million instructions/s", 2, |p| p.power_rate(|w| w.instructions).map(|v| v / 1e6)),
    ("Energy counter/s (/1e6)", 3, |p| p.power_rate(|w| w.energy).map(|v| v / 1e6)),
    ("Screen refreshes/s", 1, |p| p.frame_rate(|f| f.refreshes)),
    ("Frames drawn/s", 2, |p| p.frame_rate(|f| f.drawn)),
    ("Pauses ended/s", 2, |p| p.frame_rate(|f| f.joins)),
    ("Memory MB", 0, |p| Some(p.end.power?.memory as f64 / 1e6)),
];

/// The report: `about` lines, a table with a column per part and the two
/// averages, and warnings about a run that can't be trusted.
pub fn report(about: &[(&str, String)], parts: &[Part]) -> String {
    let mut out = String::from("Anveg Code idle report\n");
    for (name, value) in about {
        let _ = writeln!(out, "{name}: {value}");
    }
    let seconds = parts.first().map_or(0, |p| p.time.as_secs());
    let _ = writeln!(
        out,
        "Each part: {seconds} s. on = idle windows pause (normal), off = they keep asking for frames.\n"
    );
    let average = |pausing: bool, value: Value| -> Option<f64> {
        let values: Option<Vec<f64>> = parts.iter().filter(|p| p.pausing == pausing).map(value).collect();
        let values = values.filter(|v| !v.is_empty())?;
        Some(values.iter().sum::<f64>() / values.len() as f64)
    };
    let name = |pausing: bool| if pausing { "on" } else { "off" };
    let _ = write!(out, "{:<25}", "Pausing");
    for p in parts {
        let _ = write!(out, "{:>10}", name(p.pausing));
    }
    let _ = writeln!(out, "{:>10}{:>10}", "avg on", "avg off");
    for (title, decimals, value) in ROWS {
        let _ = write!(out, "{title:<25}");
        let averages = [average(true, *value), average(false, *value)];
        for v in parts.iter().map(value).chain(averages) {
            let _ = match v {
                Some(v) => write!(out, "{v:>10.decimals$}"),
                None => write!(out, "{:>10}", "-"),
            };
        }
        out.push('\n');
    }
    for warning in warnings(parts) {
        let _ = write!(out, "\nWarning: {warning}");
    }
    out.trim_end().to_owned()
}

/// Why the numbers may not show what the patch does.
pub fn warnings(parts: &[Part]) -> Vec<&'static str> {
    let mut out = Vec::new();
    // Without pausing, a window in view gets every refresh.
    if parts
        .iter()
        .any(|p| !p.pausing && p.frame_rate(|f| f.refreshes).is_some_and(|r| r < 20.0))
    {
        out.push("no window was in view the whole time (hidden, covered or the screen was off), so on and off can't be compared.");
    }
    if parts.iter().any(|p| p.frame_rate(|f| f.drawn).is_some_and(|r| r > 1.0)) {
        out.push("the app was drawing during the run (a working session, output, or the mouse over it), so it wasn't idle.");
    }
    out
}

#[cfg(unix)]
mod sys {
    #![allow(unsafe_code)]

    use std::time::Duration;

    use super::{Power, Sample};

    /// This process's counters now (without the frame counters, which the
    /// app adds).
    pub fn sample() -> Sample {
        let mut out = Sample {
            power: power(),
            ..Sample::default()
        };
        // SAFETY: `usage` is a valid place for `getrusage` to fill in, and
        // a zeroed `rusage` (plain numbers) is valid if it fails.
        let usage = unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            if libc::getrusage(libc::RUSAGE_SELF, &mut usage) != 0 {
                return out;
            }
            usage
        };
        let time = |t: libc::timeval| {
            Duration::from_secs(u64::try_from(t.tv_sec).unwrap_or(0))
                + Duration::from_micros(u64::try_from(t.tv_usec).unwrap_or(0))
        };
        out.cpu = time(usage.ru_utime) + time(usage.ru_stime);
        out.context_switches = u64::try_from(usage.ru_nvcsw + usage.ru_nivcsw).unwrap_or(0);
        out
    }

    #[cfg(target_os = "macos")]
    fn power() -> Option<Power> {
        let pid = libc::c_int::try_from(std::process::id()).ok()?;
        // SAFETY: flavor V4 fills in a `rusage_info_v4`, which is what the
        // buffer is; zeroed plain numbers are valid.
        let info = unsafe {
            let mut info: libc::rusage_info_v4 = std::mem::zeroed();
            let buffer = (&raw mut info).cast::<libc::rusage_info_t>();
            if libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, buffer) != 0 {
                return None;
            }
            info
        };
        Some(Power {
            interrupt_wakeups: info.ri_interrupt_wkups,
            idle_wakeups: info.ri_pkg_idle_wkups,
            instructions: info.ri_instructions,
            energy: info.ri_billed_energy,
            memory: info.ri_phys_footprint,
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn power() -> Option<Power> {
        None
    }
}

#[cfg(unix)]
pub use sys::sample;

/// "macOS 26.1, arm64".
pub fn system() -> String {
    let os = sysinfo::System::long_os_version().unwrap_or_else(|| std::env::consts::OS.to_owned());
    format!("{os}, {}", sysinfo::System::cpu_arch())
}

#[cfg(test)]
mod tests {
    use anyhow::{Context as _, Result};

    use super::*;

    fn part(pausing: bool, cpu_ms: u64, refreshes: u64, drawn: u64) -> Part {
        let end = Sample {
            cpu: Duration::from_millis(1000 + cpu_ms),
            context_switches: 100 + 300,
            power: Some(Power {
                interrupt_wakeups: refreshes + 30,
                memory: 139_000_000,
                ..Power::default()
            }),
            frames: Some(Frames {
                refreshes,
                drawn,
                joins: 0,
            }),
        };
        Part {
            pausing,
            time: Duration::from_secs(30),
            start: Sample {
                cpu: Duration::from_millis(1000),
                context_switches: 100,
                power: Some(Power::default()),
                frames: Some(Frames::default()),
            },
            end,
        }
    }

    fn row(text: &str, name: &str) -> Result<Vec<String>> {
        let line = text.lines().find(|l| l.starts_with(name)).context("no such row")?;
        Ok(line[name.len()..].split_whitespace().map(str::to_owned).collect())
    }

    #[test]
    fn a_row_has_every_part_and_the_two_averages() -> Result<()> {
        let parts = [
            part(true, 3, 0, 0),
            part(false, 30, 1800, 0),
            part(true, 9, 30, 0),
            part(false, 60, 3600, 0),
        ];
        let text = report(&[("System", "macOS".into())], &parts);
        assert!(text.contains("\nSystem: macOS\n"));
        assert_eq!(row(&text, "CPU %")?, ["0.010", "0.100", "0.030", "0.200", "0.020", "0.150"]);
        assert_eq!(row(&text, "Screen refreshes/s")?, ["0.0", "60.0", "1.0", "120.0", "0.5", "90.0"]);
        assert_eq!(row(&text, "Interrupt wake-ups/s")?, ["1.0", "61.0", "2.0", "121.0", "1.5", "91.0"]);
        assert_eq!(row(&text, "Memory MB")?[0], "139");
        assert!(!text.contains("Warning"));
        Ok(())
    }

    #[test]
    fn runs_that_show_nothing_are_marked() {
        // A covered window gets no refreshes either way.
        let hidden = [part(true, 1, 0, 0), part(false, 1, 0, 0)];
        assert_eq!(warnings(&hidden).len(), 1);
        // A spinner.
        let busy = [part(true, 1, 1800, 300), part(false, 1, 1800, 300)];
        assert_eq!(warnings(&busy).len(), 1);
    }

    #[test]
    fn missing_counters_are_dashes() -> Result<()> {
        let mut p = part(true, 3, 0, 0);
        p.start.power = None;
        p.end.power = None;
        p.end.frames = None;
        let text = report(&[], &[p]);
        assert_eq!(row(&text, "Idle wake-ups/s")?, ["-", "-", "-"]);
        assert_eq!(row(&text, "Memory MB")?, ["-", "-", "-"]);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn the_counters_move() {
        let before = sample();
        let mut x = 1u64;
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_millis(60) {
            x = std::hint::black_box(x.wrapping_mul(31));
        }
        std::thread::sleep(Duration::from_millis(1));
        let after = sample();
        assert!(after.cpu > before.cpu);
        assert!(after.context_switches > before.context_switches);
    }
}
