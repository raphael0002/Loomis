//! The calls that came to the chats later.
use protocol::MessageSearch;

use super::{Answer, DONE, Desk, Mail, SIGN_IN, done};
use crate::{
    message::{Extra, FoundMessages},
    parcels::To,
    screens::{View, enough},
    writes::{extra_op, waiting_words},
};

/// What is left of a call once the server has answered, on the thread that has the workspace.
pub(super) type Rest = Box<dyn FnOnce(&mut Desk) -> Answer + Send>;

impl Desk {
    /// `None` when the answer comes later.
    pub(super) fn extra(&mut self, id: i64, call: Extra) -> Option<Answer> {
        match call {
            Extra::SearchMessages {
                text,
                channel,
                from,
                files,
                before_ms,
                skip,
            } => self.search_messages(
                id,
                MessageSearch {
                    text,
                    channel,
                    from,
                    files,
                    before_ms,
                    skip,
                },
            ),
            Extra::FinishVoice { path } => {
                self.finish_voice(id, path.into());
                Ok(())
            }
            Extra::SendVoice {
                channel,
                thread,
                path,
                reply_to,
                quiet,
            } => {
                let to = To::Chat {
                    channel,
                    thread,
                    reply_to,
                    quiet,
                };
                self.send_voice(id, to, path.into())
            }
            Extra::HearVoice { id: file } => self.hear_voice(id, file),
            Extra::AddEmoji { .. } | Extra::RemoveEmoji { .. } => self.change_emoji(id, call),
            other => return Some(self.extra_write(other)),
        }
        .err()
        .map(Err)
    }

    fn extra_write(&mut self, call: Extra) -> Answer {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        // Read before it is gone.
        let words = match call {
            Extra::DropLater { id } => Some(waiting_words(engine, id)?),
            _ => None,
        };
        let stands = matches!(
            call,
            Extra::PostPoll(_)
                | Extra::Vote { .. }
                | Extra::ClosePoll { .. }
                | Extra::SendLater { .. }
                | Extra::SendWaiting { .. }
        );
        let ops = extra_op(engine, call)?.into_iter().collect();
        if stands {
            self.mutate(ops)?;
            return Ok(DONE);
        }
        let mut answer = self.edit(ops)?;
        if let Some(words) = words {
            answer.value = done(words)?.value;
        }
        Ok(answer)
    }

    fn search_messages(&self, id: i64, asked: MessageSearch) -> Result<(), String> {
        let engine = &self.live.as_ref().ok_or(SIGN_IN)?.engine;
        let mail = self.mail.clone();
        if !enough(&asked) {
            let idle = FoundMessages {
                idle: true,
                ..FoundMessages::default()
            };
            let _ = mail.send(Mail::Answer(id, done(idle)));
            return Ok(());
        }
        let search = asked.clone();
        let found = engine.ask(async move |auth, token, workspace| {
            auth.message_search(&token, workspace, &search).await
        });
        self.runtime.spawn(async move {
            let found = found.await.ok().and_then(Result::ok);
            let rest: Rest = Box::new(move |desk| {
                let model = desk.live.as_ref().ok_or(SIGN_IN)?.engine.model();
                done(View::new(&model).found_messages(&asked, found))
            });
            let _ = mail.send(Mail::Rest(id, rest));
        });
        Ok(())
    }
}
