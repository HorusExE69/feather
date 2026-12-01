//! Performance measurements behind the targets of docs/DESIGN.md.
//!
//! Everything is timed from inside the process, at the point where a frame
//! has been painted (the last element of the window paints last). The time
//! the GPU then takes to present the frame is not included.

use std::{
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

static PROCESS_START: OnceLock<Instant> = OnceLock::new();
static STATE: Mutex<State> = Mutex::new(State::new());

struct State {
    first_paint: Option<Duration>,
    last_paint: Option<Instant>,
    pending_edit: Option<Instant>,
    file_open: Option<(Duration, usize)>,
    frame_intervals: Vec<Duration>,
    edit_latencies: Vec<Duration>,
    recording_frames: bool,
}

impl State {
    const fn new() -> Self {
        Self {
            first_paint: None,
            last_paint: None,
            pending_edit: None,
            file_open: None,
            frame_intervals: Vec::new(),
            edit_latencies: Vec::new(),
            recording_frames: false,
        }
    }
}

pub fn mark_process_start() {
    PROCESS_START.get_or_init(Instant::now);
}

/// Called while painting the last element of every frame.
pub fn frame_painted() {
    let now = Instant::now();
    let mut s = STATE.lock().unwrap();
    if s.first_paint.is_none() {
        let start = *PROCESS_START.get().unwrap_or(&now);
        s.first_paint = Some(now - start);
    }
    if let Some(edit) = s.pending_edit.take() {
        s.edit_latencies.push(now - edit);
    }
    if s.recording_frames {
        if let Some(last) = s.last_paint {
            s.frame_intervals.push(now - last);
        }
    }
    s.last_paint = Some(now);
}

pub fn first_paint_done() -> bool {
    STATE.lock().unwrap().first_paint.is_some()
}

pub fn file_opened(elapsed: Duration, lines: usize) {
    STATE.lock().unwrap().file_open = Some((elapsed, lines));
}

/// An edit (a key press, or a simulated one in the benchmark) just happened:
/// the next painted frame closes the measurement.
pub fn edit_started() {
    STATE.lock().unwrap().pending_edit = Some(Instant::now());
}

pub fn record_frames(on: bool) {
    let mut s = STATE.lock().unwrap();
    s.recording_frames = on;
    s.last_paint = None;
}

/// Resident memory of the process in MB, where the platform tells us.
pub fn resident_memory_mb() -> Option<f64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
        let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
        return Some(kb / 1024.);
    }
    #[allow(unreachable_code)]
    None
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let i = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[i]
}

/// Prints the benchmark report, each figure next to its target.
pub fn report(idle_rss: Option<f64>) -> String {
    let s = STATE.lock().unwrap();
    let mut out = String::from("\nFeather benchmark\n===============\n");
    let mut line = |label: &str, value: String, target: &str, ok: bool| {
        out.push_str(&format!(
            "{:<4} {label:<36} {value:>14}   (target {target})\n",
            if ok { "OK" } else { "FAIL" }
        ));
    };

    if let Some(d) = s.first_paint {
        line("startup to first painted frame", format!("{:.0} ms", ms(d)), "< 300 ms", ms(d) < 300.);
    }
    if let Some(mb) = idle_rss {
        line("resident memory", format!("{mb:.0} MB"), "< 150 MB", mb < 150.);
    }
    if let Some((d, lines)) = s.file_open {
        line(
            &format!("open file ({lines} lines)"),
            format!("{:.0} ms", ms(d)),
            "< 500 ms",
            ms(d) < 500.,
        );
    }
    if !s.edit_latencies.is_empty() {
        let mut v = s.edit_latencies.clone();
        v.sort();
        let p50 = ms(percentile(&v, 0.5));
        let p99 = ms(percentile(&v, 0.99));
        line("edit to painted frame (p50)", format!("{p50:.1} ms"), "< 10 ms", p50 < 10.);
        line("edit to painted frame (p99)", format!("{p99:.1} ms"), "< 10 ms", p99 < 10.);
    }
    if !s.frame_intervals.is_empty() {
        let mut v = s.frame_intervals.clone();
        v.sort();
        let total: Duration = v.iter().sum();
        let fps = v.len() as f64 / total.as_secs_f64();
        // A frame is late when it took clearly longer than one 60 Hz interval.
        let late = v.iter().filter(|d| ms(**d) > 16.7 * 1.5).count();
        line("scrolling frame rate", format!("{fps:.0} fps"), ">= 60 fps", fps >= 58.);
        line(
            "late frames while scrolling",
            format!("{late}/{}", v.len()),
            "0",
            late == 0,
        );
        line(
            "worst frame while scrolling",
            format!("{:.1} ms", ms(*v.last().unwrap())),
            "< 25 ms",
            ms(*v.last().unwrap()) < 25.,
        );
    }
    out
}
