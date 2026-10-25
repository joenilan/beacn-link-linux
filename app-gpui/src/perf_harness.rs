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
