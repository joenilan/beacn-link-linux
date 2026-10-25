mod appearance;
mod console;
mod meter;
mod shutdown;
#[cfg(target_os = "linux")]
mod platform_patch;
#[cfg(any(feature = "perf-harness", all(test, feature = "gpui-fast")))]
mod perf_harness;
#[cfg(all(feature = "perf-harness", feature = "link", target_os = "linux"))]
mod path_memory_probe;
#[cfg(all(feature = "native-control", target_os = "linux"))]
pub mod control;
#[cfg(all(feature = "native-control", target_os = "linux"))]
mod frame;
#[cfg(all(feature = "ui-qualification", target_os = "linux"))]
pub mod diagnostics;
pub mod ui;
#[cfg(all(feature = "link", target_os = "linux"))]
pub mod link_ui;
#[cfg(all(feature = "link", target_os = "linux"))]
pub mod single_instance;
#[cfg(all(feature = "link", target_os = "linux"))]
mod sound_map;
#[cfg(all(feature = "link", target_os = "linux"))]
mod hotkey;
#[cfg(all(feature = "link", target_os = "linux"))]
pub mod headless;
#[cfg(all(feature = "link", target_os = "linux"))]
mod app_icons;
#[cfg(all(feature = "link", target_os = "linux"))]
mod updates;
mod window_icon;

#[cfg(all(feature = "ui-qualification", target_os = "linux"))]
pub mod qualification;
