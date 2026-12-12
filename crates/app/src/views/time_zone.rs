//! The workspace time zone (Shift+Z on People): the days Insights and the nightly figures count
//! in. Owners and admins pick one of the IANA names this build knows; the server checks it too.
use std::sync::LazyLock;

use domain::can_set_time_zone;
use gpui_kit::{Window, prelude::*};
use protocol::Op;

use super::{
    ChangeTimeZone, Workspace,
    panel::Aim,
    picker::{Choice, Picker, Value},
};

/// Every IANA name this build knows, sorted once, so a picked index names the same zone again.
static ZONES: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut zones: Vec<String> = jiff::tz::db()
        .available()
        .map(|name| name.as_str().to_owned())
        .collect();
    zones.sort_unstable();
    zones.dedup();
    zones
});

pub(super) fn actions(
    root: gpui_kit::Stateful<gpui_kit::Div>,
    cx: &mut Context<Workspace>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    root.on_action(cx.listener(|this, _: &ChangeTimeZone, window, cx| {
        this.open_time_zone(window, cx);
    }))
}

impl Workspace {
    fn open_time_zone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.engine.model();
        let allowed = model
            .actor(None)
            .is_some_and(|actor| can_set_time_zone(&actor));
        let current = model.time_zone().to_owned();
        drop(model);
        if !allowed {
            return self.show_toast("Only owners and admins change the time zone.", cx);
        }
        let at = ZONES.iter().position(|zone| *zone == current);
        let choices: Vec<Choice> = ZONES
            .iter()
            .zip(0_u16..)
            .map(|(zone, n)| Choice {
                label: zone.clone().into(),
                value: Value::Zone(n),
                icon: None,
                detail: None,
            })
            .collect();
        let current = at.and_then(|n| u16::try_from(n).ok()).map(Value::Zone);
        self.show_picker(Aim::TimeZone, window, cx, |window, cx| {
            Picker::new("Time zone", choices, current, window, cx)
        });
    }

    pub(super) fn set_time_zone(&mut self, value: Value, cx: &mut Context<Self>) {
        let Value::Zone(n) = value else {
            return;
        };
        let Some(name) = ZONES.get(usize::from(n)).cloned() else {
            return;
        };
        if self.engine.model().time_zone() == name {
            return self.show_toast(format!("Days already count in {name}."), cx);
        }
        let toast = format!("Days now count in {name}.");
        if let Some(step) = self.edit(vec![Op::SetTimeZone { name }], cx) {
            self.show_undo(toast, step, cx);
        }
    }
}
