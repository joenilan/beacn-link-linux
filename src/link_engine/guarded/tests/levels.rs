use super::*;
use crate::link_bus::Level;
use std::collections::BTreeMap;

fn snapshot(raw: &str) -> RoutingSnapshot {
    RoutingSnapshot::parse(raw).unwrap()
}

fn send_level(raw: &str, channel: u8, volume: f32, mute: bool) -> String {
    raw.replacen(
        "default\t",
        &format!(
            "level\t{channel}\t1\t{volume}\t{}\ndefault\t",
            u8::from(mute)
        ),
        1,
    )
}

fn set_fields(raw: &str, kind: &str, id: (u32, u64), volume: &str, mute: bool) -> String {
    let mut result = String::new();
    for line in raw.lines() {
        let mut fields: Vec<_> = line.split('\t').collect();
        let matches = fields.first() == Some(&kind)
            && if kind == "stream" {
                fields.get(1).and_then(|s| s.parse::<u32>().ok()) == Some(id.0)
                    && fields.get(2).and_then(|s| s.parse::<u64>().ok()) == Some(id.1)
            } else {
                fields.get(1).and_then(|s| s.parse::<u32>().ok()) == Some(id.0)
            };
        if matches {
            let (volume_index, mute_index) = if kind == "stream" { (15, 16) } else { (9, 10) };
            fields[volume_index] = volume;
            fields[mute_index] = if mute { "1" } else { "0" };
        }
        result.push_str(&fields.join("\t"));
        result.push('\n');
    }
    result
}

#[test]
fn send_gain_distinguishes_silent_stop_from_tiny_positive_and_checks_other_property() {
    let expected = Level {
        known: true,
        volume: 0.5,
        mute: false,
    };
    let target = LevelTarget::Send(1, expected);
    let original = send_level(&records(41, 0, [(0, 41); 3]), 1, 0.5, false);
    assert_eq!(target.check(&snapshot(&original), None), Ok(true));

    let silent = send_level(&records(41, 0, [(0, 41); 3]), 1, 0.0, false);
    assert_eq!(
        target.check(&snapshot(&silent), Some(LevelEdit::Gain(0.0))),
        Ok(true)
    );

    let tiny = send_level(&records(41, 0, [(0, 41); 3]), 1, 0.00001, false);
    assert_eq!(
        target.check(&snapshot(&tiny), Some(LevelEdit::Gain(0.00001))),
        Ok(true)
    );
    assert_eq!(
        target.check(&snapshot(&tiny), Some(LevelEdit::Gain(0.0))),
        Ok(false)
    );

    let partial = send_level(&records(41, 0, [(0, 41); 3]), 1, 0.0, true);
    assert_eq!(
        target.check(&snapshot(&partial), Some(LevelEdit::Gain(0.0))),
        Ok(false)
    );
    let unknown = records(41, 0, [(0, 41); 3]);
    assert!(target.check(&snapshot(&unknown), None).is_err());
}

#[test]
fn local_level_requires_the_captured_default_instance() {
    let baseline = records(80, 0, [(0, 80); 3]);
    let baseline = set_fields(&baseline, "output", (80, 0), "0.500000", false);
    let target = LevelTarget::Local(
        sink(80),
        Level {
            known: true,
            volume: 0.5,
            mute: false,
        },
    );
    assert_eq!(target.check(&snapshot(&baseline), None), Ok(true));

    let replaced_instance = baseline.replace("output\t80\t1080", "output\t80\t9080");
    assert!(target.check(&snapshot(&replaced_instance), None).is_err());

    let replaced = records(81, 0, [(0, 81); 3]);
    let replaced = set_fields(&replaced, "output", (81, 0), "0.500000", false);
    assert!(target.check(&snapshot(&replaced), None).is_err());

    let partial = set_fields(&baseline, "output", (80, 0), "0.000000", true);
    assert_eq!(
        target.check(&snapshot(&partial), Some(LevelEdit::Gain(0.0))),
        Ok(false)
    );
}

#[test]
fn app_gain_checks_every_stream_identity_and_untouched_mutes() {
    let base = records(80, 0, [(0, 80); 3]);
    let base = set_fields(&base, "stream", (10, 110), "0.500000", false);
    let base = set_fields(&base, "stream", (11, 111), "0.700000", false);
    let target = LevelTarget::App(
        "Music".into(),
        BTreeMap::from([((10, 110), (500, false)), ((11, 111), (700, false))]),
    );
    assert_eq!(target.check(&snapshot(&base), None), Ok(true));

    let all_applied = set_fields(
        &set_fields(&base, "stream", (10, 110), "0.250000", false),
        "stream",
        (11, 111),
        "0.250000",
        false,
    );
    assert_eq!(
        target.check(&snapshot(&all_applied), Some(LevelEdit::Gain(0.25))),
        Ok(true)
    );

    let one_applied = set_fields(&base, "stream", (10, 110), "0.250000", false);
    assert_eq!(
        target.check(&snapshot(&one_applied), Some(LevelEdit::Gain(0.25))),
        Ok(false)
    );

    let wrong_mute = set_fields(&all_applied, "stream", (11, 111), "0.250000", true);
    assert_eq!(
        target.check(&snapshot(&wrong_mute), Some(LevelEdit::Gain(0.25))),
        Ok(false)
    );

    let all_muted = set_fields(
        &set_fields(&base, "stream", (10, 110), "0.500000", true),
        "stream",
        (11, 111),
        "0.700000",
        true,
    );
    assert_eq!(
        target.check(&snapshot(&all_muted), Some(LevelEdit::Mute(true))),
        Ok(true)
    );
    let one_muted = set_fields(&base, "stream", (10, 110), "0.500000", true);
    assert_eq!(
        target.check(&snapshot(&one_muted), Some(LevelEdit::Mute(true))),
        Ok(false)
    );

    let replaced = base.replace("10\t110", "10\t910");
    assert!(target.check(&snapshot(&replaced), None).is_err());

    let missing_level = set_fields(&base, "stream", (11, 111), "-1.000000", false);
    assert!(target.check(&snapshot(&missing_level), None).is_err());
}
