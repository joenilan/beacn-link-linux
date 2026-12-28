//! Shared packet decoding for Sound output menu actions.
use super::{LinkView, Rejection};

impl LinkView {
    /// Resolve a menu token against this exact, complete displayed view.
    /// Transport magic, revision freshness and current-view identity belong
    /// to the caller that owns the packet's publication history.
    pub(super) fn output_choice(&self, packet: &[u8]) -> Result<&str, Rejection> {
        use Rejection::*;

        if packet.len() != 44 || !matches!(packet[4], 9..=14) {
            return Err(InvalidRequest);
        }
        let page = usize::from(packet[6]);
        let token = u32::from_le_bytes(packet[24..28].try_into().unwrap());
        let studio = matches!(packet[4], 11 | 12 | 14);
        if packet[5] != 0
            || packet[7] != 0
            || packet[28..].iter().any(|&b| b != 0)
            || studio != (token == 0)
            || (studio && page != 0)
        {
            return Err(InvalidRequest);
        }

        let visible = self.map_page(page)?;
        if !studio && !visible.outputs.contains(&token) {
            return Err(ChangedOutput);
        }
        let mut choices = self.outputs.iter().filter(|output| {
            if studio {
                output.object.is_none()
            } else {
                self.map.output(&output.name) == token
            }
        });
        let output = choices.next().ok_or(ChangedOutput)?;
        if choices.next().is_some()
            || output.name.is_empty()
            || self
                .outputs
                .iter()
                .filter(|candidate| candidate.name == output.name)
                .count()
                != 1
            || self.default_output.as_ref() == Some(&output.name)
        {
            return Err(ChangedOutput);
        }
        Ok(&output.name)
    }
}

#[cfg(all(test, feature = "blood-monitor"))]
mod tests {
    use super::*;
    use crate::link::monitor::tests::sample;

    fn packet(tag: u8, page: u8, token: u32) -> [u8; 44] {
        let mut packet = [0; 44];
        packet[4] = tag;
        packet[6] = page;
        packet[24..28].copy_from_slice(&token.to_le_bytes());
        packet
    }

    #[test]
    fn decodes_visible_output_and_studio_choices() {
        let view = sample();
        let speakers = view.map.output("Speakers");
        assert_eq!(view.output_choice(&packet(9, 0, speakers)), Ok("Speakers"));
        assert_eq!(
            view.output_choice(&packet(14, 0, 0)),
            Ok(crate::link::LINX_OUTPUT)
        );
    }

    #[test]
    fn rejects_malformed_or_stale_menu_tokens() {
        let view = sample();
        assert_eq!(
            view.output_choice(&packet(8, 0, 1)),
            Err(Rejection::InvalidRequest)
        );
        assert_eq!(
            view.output_choice(&packet(9, 0, 0)),
            Err(Rejection::InvalidRequest)
        );
        assert_eq!(
            view.output_choice(&packet(9, 0, u32::MAX)),
            Err(Rejection::ChangedOutput)
        );
        let mut malformed = packet(9, 0, view.map.output("Speakers"));
        malformed[5] = 1;
        assert_eq!(
            view.output_choice(&malformed),
            Err(Rejection::InvalidRequest)
        );
        let mut padded = packet(9, 0, view.map.output("Speakers"));
        padded[43] = 1;
        assert_eq!(view.output_choice(&padded), Err(Rejection::InvalidRequest));
    }
}
