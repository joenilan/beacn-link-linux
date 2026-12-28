//! Compare the actual console ballistics with Blood without linking the desktop app.
mod meter;

use std::hint::black_box;
use std::time::{Duration, Instant};

const METERS: usize = 8;
const ROUNDS: usize = 12;
const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [2, 1, 0],
    [1, 2, 0],
    [0, 2, 1],
    [2, 0, 1],
    [1, 0, 2],
];
const REPLAYS: usize = 64;

// The layouts and slice ABI are declared in build/meters.h.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Reading {
    present: u32,
    peak: [f32; 2],
    rms: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Display {
    present: u32,
    peak: [f32; 2],
    rms: [f32; 2],
    hold: [f32; 2],
}

#[link(name = "meters", kind = "static")]
unsafe extern "C" {
    fn linx_replay(
        times: *const u64,
        ticks: usize,
        input: *const Reading,
        count: usize,
        out: *mut Display,
        capacity: usize,
    ) -> u64;
    fn blood_last_trap_code() -> i32;
}

struct Trace {
    ns: Vec<u64>,
    instants: Vec<Instant>,
    input: Vec<Reading>,
}

impl Trace {
    fn new(
        times_ms: impl Iterator<Item = u64>,
        mut sample: impl FnMut(usize, usize) -> Reading,
    ) -> Self {
        let start = Instant::now();
        let ns: Vec<_> = times_ms.map(|ms| ms * 1_000_000).collect();
        let instants = ns
            .iter()
            .map(|&t| start + Duration::from_nanos(t))
            .collect();
        let mut input = Vec::with_capacity(ns.len() * METERS);
        for tick in 0..ns.len() {
            for strip in 0..METERS {
                input.push(sample(tick, strip));
            }
        }
        Self {
            ns,
            instants,
            input,
        }
    }
}

fn replay<M: Default, T: Copy>(
    times: &[T],
    input: &[Reading],
    out: &mut [Display],
    update: fn(&mut M, Reading, T) -> Display,
) {
    let mut meters: [M; METERS] = Default::default();
    for ((&now, frame), dest) in times
        .iter()
        .zip(input.chunks_exact(METERS))
        .zip(out.chunks_exact_mut(METERS))
    {
        for ((meter, sample), slot) in meters.iter_mut().zip(frame).zip(dest) {
            *slot = update(meter, *sample, now);
        }
    }
}

fn compact(trace: &Trace, out: &mut [Display]) {
    replay(&trace.ns, &trace.input, out, meter::Compact::update);
}

fn rust(trace: &Trace, out: &mut [Display]) {
    replay(
        &trace.instants,
        &trace.input,
        out,
        |meter: &mut meter::Ballistics, sample, now| {
            let reading = (sample.present != 0).then_some((sample.peak, sample.rms));
            match meter.update(reading, now) {
                Some(d) => Display {
                    present: 1,
                    peak: d.peak_db,
                    rms: d.rms_db,
                    hold: d.hold_db,
                },
                None => Display::default(),
            }
        },
    );
}

fn blood(trace: &Trace, out: &mut [Display]) {
    // SAFETY: the two immutable slices and exclusive destination are live and
    // disjoint throughout the synchronous call. Blood retains no pointers.
    unsafe {
        let written = linx_replay(
            trace.ns.as_ptr(),
            trace.ns.len(),
            trace.input.as_ptr(),
            trace.input.len(),
            out.as_mut_ptr(),
            out.len(),
        );
        assert_eq!(blood_last_trap_code(), 0);
        assert_eq!(written, out.len() as u64);
    }
}

fn check(name: &str, trace: &Trace) {
    let mut reference = vec![Display::default(); trace.input.len()];
    rust(trace, &mut reference);
    for (label, run) in [
        ("compact", compact as fn(&Trace, &mut [Display])),
        ("Blood", blood),
    ] {
        check_candidate(&format!("{name} {label}"), trace, &reference, run);
    }
    count_changes(name, &reference);
}

fn check_candidate(
    name: &str,
    trace: &Trace,
    reference: &[Display],
    run: fn(&Trace, &mut [Display]),
) {
    let mut candidate = vec![
        Display {
            present: u32::MAX,
            ..Default::default()
        };
        trace.input.len()
    ];
    run(trace, &mut candidate);
    let mut max_error = 0.0_f32;
    for (i, (a, b)) in reference.iter().zip(&candidate).enumerate() {
        assert_eq!(a.present, b.present, "{name} reading {i}");
        for (left, right) in [(a.peak, b.peak), (a.rms, b.rms), (a.hold, b.hold)] {
            for (x, y) in left.into_iter().zip(right) {
                let error = (x - y).abs();
                assert!(error <= 0.0001, "{name} reading {i}: {a:?} vs {b:?}");
                max_error = max_error.max(error);
            }
        }
    }
    println!(
        "{name}: {} stereo updates matched, max error {max_error:.7} dB",
        reference.len()
    );
}

// Model meter-only notifications in LinkInterface::refresh. Assume all four
// strips and IN bars are visible. console::out_meter only draws these maxima.
fn count_changes(name: &str, displays: &[Display]) {
    fn bar(d: &Display) -> (u32, f32, f32) {
        (d.present, d.peak[0].max(d.peak[1]), d.rms[0].max(d.rms[1]))
    }
    let mut prev: &[Display] = &[Display::default(); METERS];
    let mut full = 0;
    let mut visible = 0;
    for frame in displays.chunks_exact(METERS) {
        full += usize::from(frame != prev);
        let changed =
            frame[..4] != prev[..4] || frame[4..].iter().map(bar).ne(prev[4..].iter().map(bar));
        visible += usize::from(changed);
        prev = frame;
    }
    println!("{name} changed ticks: full {full}, visible {visible}");
}

fn measure(run: fn(&Trace, &mut [Display]), trace: &Trace, out: &mut [Display]) -> f64 {
    let start = Instant::now();
    for _ in 0..REPLAYS {
        run(black_box(trace), black_box(out));
        black_box(&*out);
    }
    start.elapsed().as_secs_f64() * 1e9 / (REPLAYS * trace.ns.len()) as f64
}

fn bench(name: &str, trace: &Trace) {
    let mut out = vec![Display::default(); trace.input.len()];
    let mut results = [[0.0; ROUNDS]; 3];
    let runs = [rust as fn(&Trace, &mut [Display]), compact, blood];
    for run in runs {
        measure(run, trace, &mut out);
    }
    for round in 0..ROUNDS {
        for id in ORDERS[round % ORDERS.len()] {
            results[id][round] = measure(runs[id], trace, &mut out);
        }
        println!(
            "{name} round {} ns/tick: Rust {:.1} compact {:.1} Blood {:.1}",
            round + 1,
            results[0][round],
            results[1][round],
            results[2][round]
        );
    }
    for (label, mut samples) in ["Rust", "compact", "Blood"].into_iter().zip(results) {
        samples.sort_by(f64::total_cmp);
        let median = (samples[ROUNDS / 2 - 1] + samples[ROUNDS / 2]) / 2.0;
        println!(
            "{name} {label} ns/tick median {median:.1} range {:.1}..{:.1}",
            samples[0],
            samples[ROUNDS - 1]
        );
    }
}

#[cfg_attr(test, test)]
fn compare() {
    let silent = Reading {
        present: 1,
        ..Reading::default()
    };
    let edges = Trace::new(
        [
            0, 0, 500, 999, 1000, 1001, 1500, 2500, 6000, 6033, 6066, 6099,
        ]
        .into_iter(),
        |t, i| match t {
            0 | 8 => Reading {
                peak: [1.5, 0.5],
                rms: [0.25, 0.1],
                ..silent
            },
            9 => match i {
                0 => Reading::default(),
                1 => Reading {
                    peak: [1.0, f32::NAN],
                    ..silent
                },
                2 => Reading {
                    rms: [f32::INFINITY, 0.0],
                    ..silent
                },
                3 => Reading {
                    rms: [0.0, -0.1],
                    ..silent
                },
                4 => Reading {
                    peak: [-0.1, 0.0],
                    ..silent
                },
                _ => Reading {
                    peak: [0.001, 0.0001],
                    ..silent
                },
            },
            _ => silent,
        },
    );
    let quiet = Trace::new((0..2048).map(|i| i * 100), |_, _| silent);
    // Only one return running. A varying right channel stays below a
    // sustained left channel, then both decay to silence.
    let asymmetric = Trace::new((0..256).map(|i| i * 33), |t, i| {
        if i != 4 {
            return Reading::default();
        }
        if t >= 120 {
            return silent;
        }
        let right = ((t * 71) % 97) as f32 / 200.0;
        Reading {
            present: 1,
            peak: [0.75, right],
            rms: [0.4, right * 0.5],
        }
    });
    let active = Trace::new((0..2048).map(|i| i * 33), |t, i| {
        // Offset each strip's bursts, decay tails and disconnects.
        let phase = (t + 37 * i) % 256;
        match phase {
            0..=3 => Reading::default(),
            4..=119 => {
                let left = ((phase * 71 + i * 13) % 997) as f32 / 997.0;
                let right = ((phase * 43 + i * 23) % 991) as f32 / 991.0;
                Reading {
                    present: 1,
                    peak: [left, right],
                    rms: [left * 0.6, right * 0.4],
                }
            }
            _ => silent,
        }
    });
    check("edges", &edges);
    check("one-return", &asymmetric);
    check("silence", &quiet);
    check("bursts", &active);
    if !cfg!(test) {
        bench("silence", &quiet);
        bench("bursts", &active);
    }
}

#[cfg(not(test))]
fn main() {
    compare();
}
