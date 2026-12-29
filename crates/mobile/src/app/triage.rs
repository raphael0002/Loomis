//! The calls about triage, templates and repeats.
use super::{Answer, Desk, SIGN_IN, done};
use crate::{message::Triage, writes::triage_ops};

impl Desk {
    pub(super) fn triage(&mut self, call: Triage) -> Answer {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let (ops, made) = triage_ops(engine, call)?;
        let Some(task) = made else {
            return self.edit(ops);
        };
        self.mutate(ops)?;
        done(task)
    }
}
