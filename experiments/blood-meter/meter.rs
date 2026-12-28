// Include the production module so the control can also use its private
// conversion, decay functions and constants without changing LinX's API.
include!("../../app-gpui/src/meter.rs");

// Mirror the Blood state and relative clock. This is a benchmark control only.
#[derive(Default)]
pub(super) struct Compact {
    display: super::Display,
    last: u64,
    held_at: [u64; 2],
}

impl Compact {
    pub(super) fn update(&mut self, sample: super::Reading, now: u64) -> super::Display {
        if sample.present == 0
            || sample
                .peak
                .iter()
                .chain(&sample.rms)
                .any(|v| !v.is_finite() || *v < 0.0)
        {
            *self = Self::default();
            return self.display;
        }

        let d = &mut self.display;
        let elapsed = Duration::from_nanos(now.saturating_sub(self.last)).as_secs_f32();
        for i in 0..2 {
            let peak = linear_to_dbfs(sample.peak[i]);
            let rms = linear_to_dbfs(sample.rms[i]);
            if d.present == 0 {
                d.peak[i] = peak;
                d.rms[i] = rms;
            } else {
                d.peak[i] = follow_db(d.peak[i], peak, elapsed, PEAK_DECAY_SECONDS);
                d.rms[i] = follow_db(d.rms[i], rms, elapsed, RMS_DECAY_SECONDS);
            }
            if d.present == 0 || peak >= d.hold[i] {
                d.hold[i] = peak;
                self.held_at[i] = now;
            } else {
                let end = self.held_at[i] + 1_000_000_000;
                let falling =
                    Duration::from_nanos(now.saturating_sub(self.last.max(end))).as_secs_f32();
                if falling > 0.0 {
                    d.hold[i] = (d.hold[i] - falling * HOLD_FALL_DB_PER_SECOND)
                        .max(peak)
                        .max(FLOOR_DBFS);
                }
            }
        }
        d.present = 1;
        self.last = now;
        *d
    }
}
