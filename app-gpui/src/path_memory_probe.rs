//! Synthetic window lifecycle probe for retained fast path-cache memory.
use crate::{link_ui::{self, LinkCore}, perf_harness};
use gpui_kit::*;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
struct Sample {
    ui: u64,
    map: u64,
    allocated: usize,
    mmap_bytes: usize,
    cache: [usize; 4],
    windows: usize,
}

fn allocated() -> (usize, usize) {
    #[cfg(target_os = "linux")]
    {
        #[repr(C)]
        struct Mallinfo2 {
            arena: usize, ordblks: usize, smblks: usize, hblks: usize,
            hblkhd: usize, usmblks: usize, fsmblks: usize, uordblks: usize,
            fordblks: usize, keepcost: usize,
        }
        unsafe extern "C" { fn mallinfo2() -> Mallinfo2; }
        // Report uordblks as allocated arena bytes and hblkhd as mmap bytes;
        // reading mallinfo2 does not trim or otherwise change allocator state.
        let info = unsafe { mallinfo2() };
        (info.uordblks, info.hblkhd)
    }
    #[cfg(not(target_os = "linux"))]
    { (0, 0) }
}

fn cache() -> [usize; 4] {
    #[cfg(feature = "gpui-fast")]
    { linx_fast::path_cache_probe() }
    #[cfg(not(feature = "gpui-fast"))]
    { [0; 4] }
}

fn sample(cx: &App) -> Sample {
    let (ui, map) = perf_harness::counter_snapshot();
    let (allocated, mmap_bytes) = allocated();
    Sample { ui, map, allocated, mmap_bytes, cache: cache(), windows: cx.windows().len() }
}

fn mark(_cx: &App, phase: &str, cycle: usize, sample: Sample) {
    eprintln!("MEM_PHASE {}", serde_json::json!({
        "phase": phase, "cycle": cycle, "windows": sample.windows,
        "ui_renders": sample.ui, "map_renders": sample.map,
        "glibc_allocated_arena": sample.allocated,
        "glibc_mmap_bytes": sample.mmap_bytes,
        "cache": sample.cache,
    }));
}

fn mark_done(sample: Sample, final_closed: Option<(u64, u64)>) {
    let (ui_delta, map_delta) = final_closed
        .map(|(ui, map)| (sample.ui.saturating_sub(ui), sample.map.saturating_sub(map)))
        .unwrap_or((0, 0));
    eprintln!("MEM_PHASE {}", serde_json::json!({
        "phase": "done", "cycle": 2, "windows": sample.windows,
        "ui_renders": sample.ui, "map_renders": sample.map,
        "renders_since_final_closed": {"ui": ui_delta, "map": map_delta},
        "glibc_allocated_arena": sample.allocated,
        "glibc_mmap_bytes": sample.mmap_bytes,
        "cache": sample.cache,
    }));
}

fn close_probe_windows(cx: &mut App) {
    let map = cx.global::<LinkCore>().map_window;
    let console = cx.global::<LinkCore>().console_window;
    if let Some(handle) = map {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
    if let Some(handle) = console {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
    let core = cx.global_mut::<LinkCore>();
    core.map_window = None;
    core.console_window = None;
    core.map_close_requested = false;
}

fn drag(cx: &mut App, elapsed: f32, active: &mut bool) {
    let handle = cx.global::<LinkCore>().map_window
        .and_then(|handle| handle.downcast::<crate::sound_map::SoundMap>());
    let Some(handle) = handle else { return; };
    let points = handle.update(cx, |map, _, cx| map.benchmark_drag_points(cx));
    let Ok(Some((start, end))) = points else { return; };
    // Obtain points under the entity borrow, then dispatch after it is released.
    let fraction = ((elapsed - 1.0) / 4.0).clamp(0.0, 1.0);
    let from = point(
        px(f32::from(start.x) + (f32::from(end.x) - f32::from(start.x)) * fraction),
        px(f32::from(start.y) + (f32::from(end.y) - f32::from(start.y)) * fraction),
    );
    let any = AnyWindowHandle::from(handle);
    let _ = any.update(cx, |_, window, cx| {
        if !*active {
            window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left, position: start, click_count: 1, ..Default::default()
            }), cx);
            *active = true;
        }
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent {
            position: from, pressed_button: Some(MouseButton::Left), ..Default::default()
        }), cx);
        if elapsed >= 5.8 {
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left, position: end, click_count: 1, ..Default::default()
            }), cx);
            *active = false;
        }
    });
}

pub(crate) fn start(cx: &mut App) {
    eprintln!("MEM_READY pid={}", std::process::id());
    crate::sound_map::toggle(None, cx);
    cx.spawn(async move |cx| {
        let start = Instant::now();
        let mut baseline = false;
        let mut last_scroll = Instant::now();
        let mut opened_picker = [false; 2];
        let mut reported_closed = [false; 2];
        let mut closed_first = [false; 2];
        let mut closed_second = [false; 2];
        let mut closed_marks = [false; 2];
        let mut map_opened = [true, false];
        let mut dragging = false;
        let mut min_scroll_offset = [0.0f32; 2];
        let mut final_closed_renders = None;
        loop {
            cx.background_executor().timer(Duration::from_millis(80)).await;
            let elapsed = start.elapsed().as_secs_f32();
            if elapsed >= 44.0 {
                let _ = cx.update(|cx| {
                    mark_done(sample(cx), final_closed_renders);
                    LinkCore::stop(cx);
                    cx.quit();
                });
                break;
            }
            let cycle = if elapsed < 22.0 { 0 } else if elapsed < 42.0 { 1 } else { continue; };
            let t = if cycle == 0 { elapsed - 2.0 } else { elapsed - 22.0 };
            let _ = cx.update(|cx| {
                if (0.0..6.0).contains(&t) && !map_opened[cycle] {
                    crate::sound_map::toggle(None, cx);
                    map_opened[cycle] = true;
                }
                if !baseline && elapsed >= 2.0 {
                    mark(cx, "baseline_open", 0, sample(cx));
                    baseline = true;
                }
                if (1.0..6.0).contains(&t) { drag(cx, t, &mut dragging); }
                if t >= 6.0 && !closed_first[cycle] {
                    mark(cx, "closing", cycle + 1, sample(cx));
                    close_probe_windows(cx);
                    closed_first[cycle] = true;
                }
                if t >= 8.0 && !reported_closed[cycle] {
                    mark(cx, "closed", cycle + 1, sample(cx));
                    reported_closed[cycle] = true;
                }
                if t >= 8.0 && !opened_picker[cycle] {
                    if cx.global::<LinkCore>().console_window.is_none() {
                        link_ui::open_console(cx);
                    }
                    if link_ui::memory_probe_picker(cx, None).is_some() {
                        opened_picker[cycle] = true;
                    }
                }
                if (9.0..15.0).contains(&t) && last_scroll.elapsed() >= Duration::from_millis(100) {
                    let forward = t < 12.0;
                    if let Some(offset) = link_ui::memory_probe_picker(cx, Some(if forward { -6.0 } else { 6.0 })) {
                        min_scroll_offset[cycle] = min_scroll_offset[cycle].min(offset);
                    }
                    last_scroll = Instant::now();
                }
                if t >= 15.0 && !closed_second[cycle] {
                    // Complete reverse scrolling even if profiling delayed some wheel ticks.
                    let offset = link_ui::memory_probe_picker(cx, Some(1000.0))
                        .expect("synthetic picker window/view unavailable at scroll check");
                    let returned = offset.abs() < 1.0;
                    let moved = min_scroll_offset[cycle] < -20.0;
                    eprintln!("MEM_SCROLL {}", serde_json::json!({
                        "cycle": cycle + 1, "min_offset_y": min_scroll_offset[cycle],
                        "offset_y": offset, "moved_down": moved, "returned_to_zero": returned
                    }));
                    assert!(moved, "synthetic picker did not scroll down: minimum offset {}", min_scroll_offset[cycle]);
                    assert!(returned, "synthetic picker scroll did not return to zero: {offset}");
                    close_probe_windows(cx);
                    closed_second[cycle] = true;
                }
                if t >= 18.0 && !closed_marks[cycle] {
                    let checkpoint = sample(cx);
                    mark(cx, "closed_final", cycle + 1, checkpoint);
                    if cycle == 1 {
                        final_closed_renders = Some((checkpoint.ui, checkpoint.map));
                    }
                    closed_marks[cycle] = true;
                }
            });
        }
    }).detach();
}
