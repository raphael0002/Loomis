//! What rings for this person and whom they ring.
use domain::SHORT_ANSWERS;
use protocol::{CallState, MessageRow, RingState};

use super::View;
use crate::message::{CallLine, CallWent, CallsData, Coming, RingWent, Rings};

impl View<'_> {
    pub(super) fn calls(&self) -> CallsData {
        let coming = self.model.rings_coming().into_iter();
        let going = self.model.ringing_into().into_iter();
        CallsData {
            coming: coming
                .filter_map(|ring| {
                    let channel = self.model.channel(ring.channel)?;
                    Some(Coming {
                        channel: ring.channel,
                        name: self.chat_name(channel),
                        by: self.person(ring.by)?,
                        until_ms: ring.until_ms,
                        soft: ring.soft,
                    })
                })
                .collect(),
            going: going
                .flat_map(|channel| self.model.rings_going(channel))
                .filter_map(|ring| {
                    let (went, said, quiet_until) = match ring.state {
                        RingState::Ringing => (RingWent::Rings, String::new(), None),
                        RingState::Accepted => (RingWent::Accepted, String::new(), None),
                        RingState::Declined { said } => (RingWent::Declined, said, None),
                        // From a newer version: whatever it is, they did not come.
                        RingState::NoAnswer | RingState::Unknown => {
                            (RingWent::NoAnswer, String::new(), None)
                        }
                        RingState::Quiet { until_ms } => (RingWent::Quiet, String::new(), until_ms),
                    };
                    Some(Rings {
                        channel: ring.channel,
                        person: self.person(ring.user)?,
                        until_ms: ring.until_ms,
                        went,
                        said,
                        quiet_until,
                        in_call: ring.in_call,
                        again_ms: self.model.ring_again_at(ring.user),
                    })
                })
                .collect(),
            rings_from: self.model.rings_from(),
            answers: SHORT_ANSWERS.map(str::to_owned).to_vec(),
            ahead_ms: self.model.server_ahead_ms(),
        }
    }

    /// The call that a line in a channel is about.
    pub(super) fn call_line(&self, row: &MessageRow) -> Option<CallLine> {
        let call = row.call.as_ref()?;
        let went = match call.state {
            CallState::Runs => CallWent::Runs,
            CallState::Over => CallWent::Over,
            CallState::Missed => CallWent::Missed,
            // From a newer version: the line says it in words.
            CallState::Unknown => return None,
        };
        let people = call.people.iter();
        Some(CallLine {
            went,
            began_ms: call.began_ms,
            met_ms: call.met_ms,
            ended_ms: call.ended_ms,
            people: people.filter_map(|&user| self.person(user)).collect(),
        })
    }
}
