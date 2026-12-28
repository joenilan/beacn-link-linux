//! Opt-in counters and launch validation for isolated UI benchmarking.
use std::sync::atomic::{AtomicU64, Ordering};

pub static UI_RENDERS: AtomicU64 = AtomicU64::new(0);
pub static MAP_RENDERS: AtomicU64 = AtomicU64::new(0);

pub fn require_private_session() -> Result<(), String> {
    if std::env::var("LINX_BENCHMARK_PRIVATE").as_deref() != Ok("1") {
        return Err("--benchmark requires LINX_BENCHMARK_PRIVATE=1 from the private session runner".into());
    }
    let root = std::env::var_os("LINX_BENCH_ROOT")
        .map(std::path::PathBuf::from)
        .ok_or("LINX_BENCH_ROOT is missing")?;
    let root = root.canonicalize().map_err(|_| "benchmark root must exist")?;
    for name in ["HOME", "XDG_RUNTIME_DIR", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "DBUS_SESSION_BUS_ADDRESS"] {
        let value = std::env::var_os(name).ok_or_else(|| format!("isolated {name} is required"))?;
        if name == "DBUS_SESSION_BUS_ADDRESS" {
            let value = value.to_string_lossy();
            if !value.starts_with("unix:path=") || !value.contains(root.to_string_lossy().as_ref()) {
                return Err("benchmark D-Bus address must belong to the private session".into());
            }
        } else {
            let path = std::path::PathBuf::from(value).canonicalize()
                .map_err(|_| format!("isolated {name} must exist"))?;
            if !path.starts_with(&root) {
                return Err(format!("{name} is outside the private benchmark root"));
            }
        }
    }
    Ok(())
}

pub fn counter_snapshot() -> (u64, u64) {
    (UI_RENDERS.load(Ordering::Relaxed), MAP_RENDERS.load(Ordering::Relaxed))
}

#[cfg(all(test, feature = "gpui-fast"))]
mod path_geometry_tests {
    use gpui_kit::{Path, PathBuilder, point, px};
    fn sparkline(x: f32, y: f32, id: usize) -> Path {
        let mut builder = PathBuilder::stroke(px(1.5));
        builder.move_to(point(px(x), px(y)));
        for step in 1..150 {
            builder.line_to(point(px(x + step as f32 * 3.), px(y + ((step * 7) % 11) as f32 + id as f32 / 128.)));
        }
        builder.build().unwrap()
    }
    #[test]
    fn geometry_and_translation_survive_path_cache_pressure() {
        let original = sparkline(0., 0., 0);
        let translated = sparkline(100., 250., 0);
        for id in 1..2500 { let _ = sparkline(0., 0., id); }
        let rebuilt = sparkline(100., 250., 0);
        assert_eq!(format!("{translated:?}"), format!("{rebuilt:?}"));
        assert_ne!(format!("{original:?}"), format!("{rebuilt:?}"));
        #[cfg(feature = "perf-harness")]
        if std::env::var("LINX_PATH_CACHE_BYTES").as_deref() == Ok("8388608") {
            assert!(linx_fast::path_cache_probe()[1] <= 8 * 1024 * 1024);
        }
    }
}

#[cfg(feature = "perf-harness")]
use beacn_link_protocol::{link_bus, metering::Reading};
#[cfg(feature = "perf-harness")]
use beacn_linx_core::link::{LinkApp, LinkView};

#[cfg(feature = "perf-harness")]
const STRIP_DB: [f32; 4] = [-6., -14., -9., -21.];

#[cfg(feature = "perf-harness")]
pub(crate) fn configure_mixer(view: &mut LinkView) {
    view.levels = STRIP_DB.map(|db| link_bus::Level {
        known: true,
        volume: 10.0f32.powf(db / 20.),
        mute: false,
    });
    // Enable the normal four return displays in the in-memory view.
    view.link_out = link_bus::LinkOut {
        sources_ready: 4,
        transport: link_bus::Transport::Running,
        links: 8,
        ..Default::default()
    };
}

#[cfg(feature = "perf-harness")]
fn stereo(t: f32, gain: f32) -> [f32; 2] {
    [
        (0.52 + 0.34 * (t * 3.1).sin() + 0.13 * (t * 14.).sin()) * gain,
        (0.52 + 0.30 * (t * 3.1 + 0.5).sin() + 0.15 * (t * 10.).cos()) * gain,
    ]
}

// Same offline stereo signal as the Blood console's Clock.sample_levels.
#[cfg(feature = "perf-harness")]
fn mix_apps(tick: u64, apps: &[LinkApp]) -> [[f32; 2]; 4] {
    let mut mix = [[0.0f32; 2]; 4];
    for (i, app) in apps.iter().enumerate() {
        if !app.running || app.mute || !(1..=4).contains(&app.channel) {
            continue;
        }
        let pair = &mut mix[usize::from(app.channel - 1)];
        let gain = f32::from(app.volume.unwrap_or(1000)) / 1000.;
        let peak = stereo(tick as f32 * 0.033 + i as f32 * 1.35, gain);
        pair[0] += peak[0];
        pair[1] += peak[1];
    }
    mix
}

#[cfg(feature = "perf-harness")]
pub(crate) fn map_peaks(tick: u64, apps: &[LinkApp]) -> [f32; 4] {
    let mix = mix_apps(tick, apps);
    std::array::from_fn(|i| {
        let peak = mix[i][0].max(mix[i][1]) * 10.0f32.powf(STRIP_DB[i] / 20.);
        peak.clamp(0., 1.)
    })
}

#[cfg(feature = "perf-harness")]
pub(crate) fn mixer_readings(tick: u64, view: &LinkView) -> [Reading; 8] {
    let mix = mix_apps(tick, &view.apps);
    std::array::from_fn(|i| {
        let (peak, right) = if i < 4 {
            let level = &view.levels[i];
            let gain = if level.mute { 0. } else { level.volume };
            (mix[i].map(|v| v * gain), 0.62)
        } else {
            let t = tick as f32 * 0.033 + (i - 4) as f32 * 1.35;
            (stereo(t * 0.7 + 2., 0.32), 0.55)
        };
        Reading {
            sequence: (tick * 2) as u32,
            frames: tick * 3168,
            peak,
            rms: [peak[0] * 0.62, peak[1] * right],
        }
    })
}

// Compare both channels of every send and return after smoothing, including
// the hold fall after one second. Run outside the timed window.
#[cfg(feature = "perf-harness")]
pub(crate) fn mixer_checkpoints() -> Vec<[i32; 6]> {
    let mut view = beacn_linx_core::link::synthetic_fixture(4, true);
    configure_mixer(&mut view);
    let mut meters: [crate::meter::Ballistics; 8] = Default::default();
    let start = std::time::Instant::now();
    let mut result = Vec::new();
    for tick in 1..=90 {
        let now = start + std::time::Duration::from_millis(tick * 33);
        for (meter, sample) in meters.iter_mut().zip(mixer_readings(tick, &view)) {
            let d = meter.update(Some((sample.peak, sample.rms)), now).unwrap();
            if matches!(tick, 1 | 16 | 45 | 90) {
                let values = [d.peak_db, d.rms_db, d.hold_db];
                result.push(std::array::from_fn(|j| (values[j / 2][j % 2] * 100.).round() as i32));
            }
        }
    }
    result
}

#[cfg(feature = "perf-harness")]
pub(crate) fn follow(levels: &mut [f32; 4], peaks: [f32; 4], steps: u64) {
    let decay = 0.9f32.powf(steps as f32);
    for (level, peak) in levels.iter_mut().zip(peaks) {
        *level = peak + (*level - peak).max(0.) * decay;
    }
}

#[cfg(feature = "perf-harness")]
pub(crate) fn pulse_checkpoints() -> [[u32; 4]; 4] {
    let apps = beacn_linx_core::link::synthetic_fixture(4, true).apps;
    let mut levels = [0.; 4];
    let mut tick = 0;
    [1, 16, 45, 90].map(|end| {
        while tick < end {
            tick += 1;
            follow(&mut levels, map_peaks(tick, &apps), 1);
        }
        levels.map(|v| (v * 100_000.).round() as u32)
    })
}

#[cfg(all(test, feature = "perf-harness"))]
mod signal_tests {
    use super::*;
    use beacn_linx_core::link::synthetic_fixture;

    #[test]
    fn strip_levels_drive_sends_but_returns_are_independent() {
        let mut view = synthetic_fixture(4, true);
        configure_mixer(&mut view);
        assert!(view.link_out.complete());
        assert!(view.levels.iter().all(|l| l.known && !l.mute));
        let frame = mixer_readings(45, &view);
        assert!(frame.iter().all(|r| r.peak[0] > 0. && r.peak[1] > 0.));
        assert_eq!(map_peaks(45, &view.apps), std::array::from_fn(|i| {
            frame[i].peak[0].max(frame[i].peak[1])
        }));
        view.levels[1].mute = true;
        view.apps[3].running = false;
        let quiet = mixer_readings(45, &view);
        assert_eq!(quiet[1].rms, [0.; 2]);
        assert_eq!(quiet[3].peak, [0.; 2]);
        assert_eq!(frame[4..], quiet[4..]);
        let checkpoints = mixer_checkpoints();
        assert_eq!(checkpoints.len(), 32);
        assert_ne!(checkpoints[..8], checkpoints[24..]);
    }

    #[test]
    fn pulses_follow_actual_routes_and_catch_up_after_skipped_ticks() {
        let mut view = synthetic_fixture(4, false);
        assert_eq!(map_peaks(1, &view.apps), [0.; 4]);
        view.apps[0].running = true;
        let peaks = map_peaks(1, &view.apps);
        assert!(peaks[0] > 0. && peaks[1..] == [0.; 3]);
        view.apps[0].channel = 2;
        let moved = map_peaks(1, &view.apps);
        assert!(moved[0] == 0. && moved[1] > 0. && moved[1] < peaks[0]);
        view.apps[0].mute = true;
        assert_eq!(map_peaks(1, &view.apps), [0.; 4]);
        let mut levels = [1., 0., 0., 0.];
        follow(&mut levels, moved, 2);
        assert!((levels[0] - 0.81).abs() < 1e-6);
        assert_eq!(levels[1], moved[1]);
    }
}
