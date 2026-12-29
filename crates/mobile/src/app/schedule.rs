//! The calls about a project's plan.
use super::{Answer, Desk, SIGN_IN, done};
use crate::{message::Schedule, writes::schedule_op};

impl Desk {
    pub(super) fn schedule(&mut self, call: Schedule) -> Answer {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let (op, moved) = schedule_op(engine, call)?;
        let mut answer = self.edit(vec![op])?;
        answer.value = done(moved)?.value;
        Ok(answer)
    }
}
