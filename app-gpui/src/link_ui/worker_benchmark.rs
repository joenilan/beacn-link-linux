//! Full private desktop path, with synthetic aggregate readings in place of
//! PipeWire. Both clients use the same primary, LinkWorker and sample source.
use super::{LinkCore, LinkView, LinkWorker, run_primary, use_blood_desktop};
use crate::perf_harness::{configure_mixer, mixer_readings};
use crate::single_instance::{Claim, claim};
use beacn_link_protocol::metering::SyntheticMeter;
use beacn_linx_core::link::synthetic_studio_fixture;
use gpui_kit::App;
use std::env::var;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const PERIOD: Duration = Duration::from_millis(33);

#[derive(Default)]
struct Bank([SyntheticMeter; 8]);

impl Bank {
    fn attach(&self, view: &mut LinkView) {
        for (slot, meter) in view
            .meters
            .iter_mut()
            .chain(&mut view.out_meters)
            .zip(&self.0)
        {
            *slot = Some(meter.reader());
        }
    }

    fn publish(&mut self, tick: u64, view: &LinkView) {
        for (meter, reading) in self.0.iter_mut().zip(mixer_readings(tick, view)) {
            meter.publish(reading);
        }
    }

    // Use a fixed deadline, independent of either window's refresh loop.
    // Never replay a burst of old samples after a late wakeup.
    fn run(mut self, view: LinkView, stop: mpsc::Receiver<()>) -> (u64, u64) {
        let start = Instant::now();
        let mut published = 0;
        loop {
            let tick = (start.elapsed().as_nanos() / PERIOD.as_nanos()) as u64 + 1;
            self.publish(tick, &view);
            published += 1;
            let wait = (PERIOD * tick as u32).saturating_sub(start.elapsed());
            if !matches!(
                stop.recv_timeout(wait),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                return (published, tick);
            }
        }
    }
}

fn owns_console(cx: &App, blood: bool) -> bool {
    let core = cx.global::<LinkCore>();
    if core.console_opening || core.benchmark_mixer_start.is_some() {
        return false;
    }
    if blood {
        core.blood_console
            && core.worker.blood_console_ready() == Some(true)
            && cx.windows().is_empty()
    } else {
        !core.blood_console
            && cx.windows().len() == 1
            && core
                .console_window
                .is_some_and(|window| cx.windows().contains(&window))
    }
}

pub(super) fn run(active: bool, seconds: u64, apps: usize) -> Result<(), String> {
    if apps != 4 || seconds != 6 {
        return Err("worker scenes require --apps 4 --seconds 6".into());
    }
    // The benchmark launcher supplies a new runtime and D-Bus session in a
    // disposable namespace. Reject other paths before claiming an instance.
    let blood = match var("LINX_BENCH_DESKTOP").as_deref() {
        Ok("blood")
            if var("LINX_BLOOD_CONTROL").as_deref() == Ok("/blood")
                && var("LINX_WAYLAND_ACTIVATION").as_deref() == Ok("1") =>
        {
            true
        }
        Ok("rust") if std::env::var_os("LINX_BLOOD_CONTROL").is_none() => false,
        _ => return Err("missing or conflicting private desktop selection".into()),
    };
    if var("XDG_RUNTIME_DIR").as_deref() != Ok("/tmp/linx")
        || var("LINX_BENCH_ROOT").as_deref() != Ok("/tmp/linx")
        || std::env::var_os("LINX_BLOOD_MONITOR").is_some()
        || Path::new("/run/user").exists()
        || Path::new("/dev/snd").exists()
    {
        return Err("worker scenes require the private comparison runner".into());
    }
    let Claim::Primary(instance) = claim(false, false).map_err(|e| e.to_string())? else {
        return Err("another primary in private session".into());
    };
    if use_blood_desktop(Some(&instance)) != blood {
        return Err("wrong desktop owner".into());
    }
    run_primary(
        false,
        false,
        vec![],
        Some(instance),
        blood,
        None,
        move |cx| {
            let mut view = synthetic_studio_fixture(active);
            configure_mixer(&mut view);
            let bank = Bank::default();
            bank.attach(&mut view);
            let worker = LinkWorker::synthetic(view.clone());
            let (stop, rx) = mpsc::channel();
            let source = active.then(|| std::thread::spawn(move || bank.run(view, rx)));
            cx.spawn(async move |cx| {
                let start = Instant::now();
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(25))
                        .await;
                    if cx.update(|cx| owns_console(cx, blood)) {
                        break;
                    }
                    if start.elapsed() > Duration::from_secs(6) {
                        cx.update(|cx| {
                            let core = cx.global::<LinkCore>();
                            eprintln!(
                                "Desktop benchmark did not obtain the requested console: requested_blood={blood} blood_owner={} opening={} ready={:?} presented={} native_windows={}",
                                core.blood_console,
                                core.console_opening,
                                core.worker.blood_console_ready(),
                                core.worker.blood_console_was_presented(),
                                cx.windows().len(),
                            );
                            LinkCore::stop(cx);
                            cx.quit();
                        });
                        return;
                    }
                }
                eprintln!("WORKER_READY");
                let begin = Instant::now();
                cx.background_executor()
                    .timer(Duration::from_secs(seconds + 3))
                    .await;
                let _ = stop.send(());
                let (published, tick) = source
                    .map(|h| h.join().expect("synthetic meter source"))
                    .unwrap_or_default();
                cx.update(|cx| {
                    let view = cx.global::<LinkCore>().worker.view_arc();
                    let slots = view
                        .meters
                        .iter()
                        .chain(&view.out_meters)
                        .map(|s| s.as_ref().and_then(|m| m.read()).map(|r| r.sequence))
                        .collect::<Vec<_>>();
                    let result = serde_json::json!({
                        "blood":blood, "active":active, "owns_console":owns_console(cx, blood),
                        "apps":view.apps.len(), "outputs":view.outputs.len(), "sequences":slots,
                        "published":published, "tick":tick, "elapsed_ms":begin.elapsed().as_millis()
                    });
                    LinkCore::stop(cx);
                    eprintln!("WORKER_DONE {result}");
                    cx.quit();
                });
            })
            .detach();
            (worker, crate::updates::Updates::isolated())
        },
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_banks_round_trip_the_shared_signal() {
        let mut view = synthetic_studio_fixture(true);
        assert_eq!(view.outputs.len(), 3);
        assert_eq!(view.default_output.as_ref(), Some(&view.outputs[2].name));
        configure_mixer(&mut view);
        let mut bank = Bank::default();
        bank.attach(&mut view);
        let slots = || {
            view.meters
                .iter()
                .chain(&view.out_meters)
                .map(|s| s.as_ref().unwrap())
        };
        assert!(slots().all(|s| s.read().is_none()));
        for tick in [1, 16, 45, 90] {
            bank.publish(tick, &view);
            for (slot, expected) in slots().zip(mixer_readings(tick, &view)) {
                let observed = slot.read().unwrap();
                assert_eq!(observed.sequence, expected.sequence);
                assert_eq!(observed.frames, expected.frames);
                assert_eq!(observed.peak, expected.peak);
                for (a, b) in observed.rms.into_iter().zip(expected.rms) {
                    assert!((a - b).abs() < 1e-6);
                }
            }
        }
    }
}
