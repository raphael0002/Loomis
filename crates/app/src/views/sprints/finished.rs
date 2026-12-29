//! How a sprint went, right after it was completed: what got done, where the rest went, and how
//! that compares with the team's usual speed.
use std::cmp::Ordering;

use gpui_kit::{AnyElement, FocusHandle, FontWeight, Role, SharedString, Window, div, prelude::*};

use super::change::{points_count, tasks_text};
use crate::{
    icons::Icon,
    scale::px,
    theme,
    ui::{self, tokens},
    views::{Workspace, people::kit},
};

pub(in crate::views) struct Finished {
    pub(super) ends: kit::Ends,
    pub(super) name: String,
    /// The points and tasks done, and all there were.
    pub(super) points: (u32, u32),
    pub(super) tasks: (usize, usize),
    /// Where the unfinished ones went, when there were any.
    pub(super) moved: Option<String>,
    /// What the team finished in a sprint before this one.
    pub(super) usual: Option<u32>,
    pub(super) back: FocusHandle,
}

impl Finished {
    /// Each part's name and what it says.
    fn lines(&self) -> Vec<(&'static str, String)> {
        let ((done, all), (tasks, every)) = (self.points, self.tasks);
        let done_text = if all == 0 {
            format!("{tasks} of {}", tasks_text(every))
        } else {
            format!(
                "{done} of {}, {tasks} of {}",
                points_count(all),
                tasks_text(every)
            )
        };
        let mut lines = vec![("Done", done_text)];
        if let Some(place) = &self.moved {
            let left = tasks_text(every - tasks);
            lines.push(("Moved", format!("{left} to {place}")));
        }
        if let Some(usual) = self.usual {
            let speed = match done.cmp(&usual) {
                Ordering::Equal => "The same as usual".to_owned(),
                Ordering::Greater => format!("{} more than usual", points_count(done - usual)),
                Ordering::Less => format!("{} fewer than usual", points_count(usual - done)),
            };
            lines.push(("Speed", speed));
        }
        lines
    }
}

impl Workspace {
    /// True if the summary was open.
    pub(in crate::views) fn close_finished(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(finished) = self.finished.take() else {
            return false;
        };
        finished.back.focus(window, cx);
        cx.notify();
        true
    }
}

/// The open summary over the whole window.
pub(in crate::views) fn layer(
    this: &Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let finished = this.finished.as_ref()?;
    let page = tokens::page(theme::palette(cx).mode);
    let title = SharedString::from(format!("{} is complete", finished.name));
    let lines = finished.lines().into_iter().map(|(name, text)| {
        div()
            .id(name)
            .role(Role::Label)
            .aria_label(format!("{name}: {text}"))
            .py(px(10.))
            .flex()
            .gap(px(12.))
            .border_t_1()
            .border_color(page.line)
            .text_size(px(13.5))
            .child(div().flex_none().w(px(64.)).text_color(page.mu).child(name))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_features(theme::tabular())
                    .text_color(page.tx)
                    .child(text),
            )
    });
    let head = div()
        .pb(px(14.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .flex_none()
                .size(px(32.))
                .rounded_full()
                .bg(page.ok_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon(Icon::Check, 16., page.ok_fg)),
        )
        .child(
            div()
                .id("finished-title")
                .role(Role::Heading)
                .aria_label(title.clone())
                .flex_1()
                .min_w_0()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.clone()),
        );
    let plan = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.close_finished(window, cx);
        this.open_backlog(window, cx);
    };
    let close = |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.close_finished(window, cx);
    };
    let foot = div()
        .pt(px(16.))
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(
            kit::button("finished-plan", "Plan the next sprint", &page, plan, cx)
                .track_focus(&finished.ends.first)
                .child("Plan the next sprint"),
        )
        .child(
            kit::primary("finished-close", "Done", &page, close, cx)
                .track_focus(&finished.ends.last)
                .child("Done"),
        );
    let shown = kit::Dialog {
        id: "sprint-finished",
        label: title,
        width: 440.,
        top: 0.2,
        stays: false,
    };
    let body = div()
        .p(px(20.))
        .flex()
        .flex_col()
        .child(head)
        .children(lines)
        .child(foot);
    Some(shown.show(&finished.ends, body, &page, window, cx))
}
