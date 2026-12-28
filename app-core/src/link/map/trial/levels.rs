//! Synthetic mixer adapter. Shared decoding and identity checks live in the
//! parent map module; this file only applies a confirmed fixture edit.
pub(super) use super::super::levels::local_token;
use super::super::levels::{Adjustment as Shared, Subject};
use super::*;

#[derive(Clone, Debug)]
pub(super) struct Adjustment(Shared);

impl Adjustment {
    pub(super) fn capture(view: &LinkView, packet: &[u8]) -> Result<Self, Rejection> {
        Shared::capture(view, packet).map(Self)
    }

    pub(super) fn apply(&self, view: &mut LinkView) -> Result<Outcome, Rejection> {
        let edit = &self.0;
        edit.validate(view)?;
        if edit.unchanged() {
            return Ok(Outcome::Unchanged);
        }
        let (volume, mute) = edit.requested();
        view.set_fixture_level(match edit.subject() {
            Subject::Send(channel) => LinkCommand::Level {
                channel: *channel,
                volume,
                mute,
            },
            Subject::Local(name) => LinkCommand::OutputLevel {
                name: name.clone(),
                volume,
                mute,
            },
            Subject::App(key) => LinkCommand::AppLevel {
                key: key.clone(),
                volume,
                mute,
            },
        });
        Ok(if edit.matches(view) {
            Outcome::Confirmed
        } else {
            Outcome::Incomplete
        })
    }
}
