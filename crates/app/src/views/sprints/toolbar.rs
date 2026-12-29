//! The Sprints page's toolbar: its tabs, and what finds, narrows and fills the running sprint.
use domain::ProjectId;
use gpui_kit::{ClickEvent, Div, Window, div, prelude::*};

use super::{
    Sprint, Sprints, TABS, Tab, change,
    kit::{self, Person},
    menu::{self, Look, Mark, Row},
    tasks,
};
use crate::{
    components::segmented::{self, Size},
    icons::Icon,
    scale::px,
    theme::Palette,
    ui::{self, tokens},
    views::Workspace,
};

/// The tabs, then while a sprint runs the search, whose tasks show, Insights, Edit sprint and Add
/// from backlog.
pub(super) fn bar(
    this: &mut Workspace,
    sprints: &Sprints,
    project: ProjectId,
    window: &Window,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let current = sprints.current.as_ref();
    let may_edit = current.filter(|_| this.may_plan(project).1);
    let edit = may_edit.and_then(|sprint| change::edit_button(this, sprint, p, cx));
    let Some(screen) = &this.sprints else {
        return div();
    };
    let tab = screen.tab;
    let track = segmented::track("sprints-tabs", "Sprints", Size::Large, p.mode)
        .mr_auto()
        .children(
            TABS.iter()
                .zip(&screen.tabs)
                .map(|((each, name, id), handle)| {
                    let each = *each;
                    segmented::tab(
                        (*id).into(),
                        *name,
                        each == tab,
                        handle,
                        Size::Large,
                        p.mode,
                    )
                    .px(px(13.))
                    .on_click(cx.listener(move |this, _, _, cx| this.show_sprint_tab(each, cx)))
                    .child(*name)
                }),
        );
    let bar = div()
        .flex()
        .flex_wrap()
        .justify_end()
        .items_center()
        .gap(px(10.))
        .child(track);
    let Some(current) = current.filter(|_| tab == Tab::Active) else {
        return bar;
    };
    let (search, add) = (screen.search.clone(), screen.add.clone());
    let (shows, focus) = screen.insights.clone();
    let may = this.may_plan(project).0;
    // All of it stays on one row in a narrow page.
    let tight = this.page_width(window) < 900.;
    let insights = ui::outlined("sprints-insights", "Insights", &focus, p)
        .px(px(12.))
        .rounded(px(10.))
        .border_color(page.b2)
        .gap(px(7.))
        .when(shows, |button| button.bg(page.hov))
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(screen) = &mut this.sprints {
                screen.insights.0 = !screen.insights.0;
                cx.notify();
            }
        }))
        .child(ui::icon(Icon::Trend, 15., page.tx))
        .when(!tight, |button| button.child(ui::words("Insights")));
    let everyone = everyone(this, current, p, cx);
    let look = Look {
        title: "Add from the backlog".into(),
        width: 320.,
        right: true,
        under: 36.,
    };
    let rows = |this: &Workspace| tasks::add_rows(this, None);
    let menu = menu::under(this, "sprints-add", &look, rows, p, cx);
    let search = kit::search_field(
        ("sprints-search", "Search this sprint"),
        (&search, if tight { 140. } else { 180. }),
        window,
        &page,
        cx,
    );
    let button = ui::primary("sprints-add", "Add from backlog", &add, p)
        .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
            this.press_menu(&"sprints-add".into(), event, window, cx);
        }))
        .child(ui::icon(Icon::Plus, 14., page.onpri))
        .child(ui::words(if tight {
            "Add tasks"
        } else {
            "Add from backlog"
        }));
    bar.child(search)
        .child(everyone)
        .child(insights)
        .children(edit)
        .when(may, |bar| {
            bar.child(div().relative().child(button).children(menu))
        })
}

/// Whose tasks show: a button naming them, and its menu of everyone with a task here.
fn everyone(
    this: &mut Workspace,
    sprint: &Sprint,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let people: Vec<Person> = sprint.load.iter().map(|row| row.person.clone()).collect();
    let (who, focus) = this.sprints.as_ref().map_or_else(
        || (Vec::new(), cx.focus_handle()),
        |screen| (screen.who.clone(), screen.everyone.clone()),
    );
    let name = match who[..] {
        [] => "Everyone".to_owned(),
        [one] => (people.iter().find(|person| person.user == one))
            .map_or_else(|| "1 person".to_owned(), Person::first_name),
        _ => format!("{} people", who.len()),
    };
    let look = Look {
        title: "Show tasks for".into(),
        width: 210.,
        right: false,
        under: 36.,
    };
    let menu = menu::under(
        this,
        "sprints-everyone",
        &look,
        |_| {
            let everyone = Row::new("Everyone", |this, _, cx| this.show_sprint_person(None, cx))
                .mark(Mark::Icon(Icon::User))
                .on(who.is_empty());
            let people = people.into_iter().map(|person| {
                let user = person.user;
                Row::new(person.name.clone(), move |this, _, cx| {
                    this.show_sprint_person(Some(user), cx);
                })
                .on(who.contains(&user))
                .mark(Mark::Face(person))
            });
            std::iter::once(everyone).chain(people).collect()
        },
        p,
        cx,
    );
    div()
        .relative()
        .child(
            ui::outlined("sprints-everyone", "Show tasks for", &focus, p)
                .px(px(12.))
                .rounded(px(10.))
                .border_color(page.b2)
                .gap(px(7.))
                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                    this.press_menu(&"sprints-everyone".into(), event, window, cx);
                }))
                .child(ui::icon(Icon::Lines, 15., page.tx))
                .child(ui::words(name))
                .child(ui::icon(Icon::ChevronDown, 12., page.tx)),
        )
        .children(menu)
}
