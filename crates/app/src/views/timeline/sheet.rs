//! "Linked tasks" in a task's sheet while the Timeline is open (`sheetExtra`, `Timeline.dc.html`).
use domain::{IssueId, Link, PlanItem};
use gpui_kit::{
    ClickEvent, Div, FontWeight, Role, SharedString, Stateful, component::tooltip::Tooltip, div,
    prelude::*,
};

use super::{super::Workspace, chart, menus::BEFORE, plan, settings::button};
use crate::{
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// The tasks `issue` waits on and those that wait on it; `None` away from the Timeline.
pub(in crate::views) fn linked_tasks(
    this: &mut Workspace,
    issue: IssueId,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    this.timeline.as_ref()?;
    let page = tokens::page(p.mode);
    let item = PlanItem::Issue(issue);
    let mut links = this.page_schedule()?.links;
    links.retain(|link| link.before == item || link.after == item);
    let rows: Vec<_> = links
        .into_iter()
        .filter_map(|link| row(this, item, link, &page, cx))
        .collect();
    let add = this.may_plan_timeline().then(|| {
        button(this, "sheet-add-link", "Add link", cx)
            .h(px(28.))
            .px(px(9.))
            .rounded(px(8.))
            .text_size(px(12.5))
            .text_color(page.tx3)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if let Some(screen) = &mut this.timeline {
                    screen.aim = Some((item, event.position()));
                }
                this.open_page_menu(&BEFORE.into(), window, cx);
            }))
            .child("Add link")
    });
    let title = div()
        .id("sheet-links-title")
        .role(Role::Heading)
        .aria_label("Linked tasks")
        .flex_1()
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(page.tx)
        .child("Linked tasks");
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().flex().items_center().child(title).children(add))
            .children(rows),
    )
}

/// The task at the link's other end, what the link says, and the button that removes it.
fn row(
    this: &mut Workspace,
    item: PlanItem,
    link: Link<PlanItem>,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let waits = link.after == item;
    let other = if waits { link.before } else { link.after };
    let schedule = this.page_schedule()?;
    let (title, dot, broken) = {
        let model = this.engine.model();
        let dot = match other {
            PlanItem::Issue(id) => {
                let issue = model.issue(id)?;
                chart::colour(issue.color.as_deref(), issue.number)
            }
            PlanItem::Milestone(_) => page.tx,
        };
        let broken = plan::conflict(&model, &schedule, link).is_some();
        (plan::title(&model, other)?, dot, broken)
    };
    let mut says = if waits {
        plan::sentence(link.rule, "it", "This task")
    } else {
        plan::sentence(link.rule, "this task", "It")
    };
    if broken {
        says.push_str(" · dates conflict");
    }
    let ends = (link.before, link.after);
    let remove = this.may_plan_timeline().then(|| {
        let id = SharedString::from(format!("sheet-remove-{title}"));
        button(this, id, format!("Remove link with {title}"), cx)
            .size(px(28.))
            .rounded(px(8.))
            .tooltip(|window, cx| Tooltip::new("Remove link").build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| this.unlink(ends, cx)))
            .child(ui::icon(Icon::Remove, 14., page.mu))
    });
    let name = SharedString::from(format!("{title}. {says}"));
    let text = div()
        .flex_1()
        .min_w_0()
        .py(px(5.))
        .flex()
        .flex_col()
        .child(div().truncate().child(title))
        .child(
            div()
                .text_size(px(12.))
                .text_color(if broken { page.bad_fg } else { page.mu })
                .child(says),
        );
    Some(
        div()
            .id(name.clone())
            .role(Role::ListItem)
            .aria_label(name)
            .min_h(px(40.))
            .pl(px(12.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_1()
            .border_color(page.b1)
            .rounded(px(10.))
            .text_size(px(13.))
            .text_color(page.tx)
            .child(div().size(px(7.)).flex_none().rounded_full().bg(dot))
            .child(text)
            .children(remove),
    )
}
