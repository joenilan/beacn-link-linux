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
    use gpui_kit::{Path, PathBuilder, Pixels, point, px};
    fn sparkline(x: f32, y: f32, id: usize) -> Path<Pixels> {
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
        assert_eq!(rebuilt.bounds, translated.bounds);
        assert_eq!(rebuilt.vertices.len(), translated.vertices.len());
        assert_eq!(original.vertices.len(), rebuilt.vertices.len());
        for ((before, after), origin) in translated.vertices.iter().zip(&rebuilt.vertices).zip(&original.vertices) {
            assert_eq!(before.xy_position, after.xy_position);
            assert_eq!(before.st_position, after.st_position);
            assert_eq!(before.content_mask, after.content_mask);
            assert_eq!(after.xy_position, origin.xy_position + point(px(100.), px(250.)));
        }
        #[cfg(feature = "perf-harness")]
        if std::env::var("LINX_PATH_CACHE_BYTES").as_deref() == Ok("8388608") {
            assert!(linx_fast::path_cache_probe()[1] <= 8 * 1024 * 1024);
        }
    }
}
