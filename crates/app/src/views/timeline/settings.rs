//! One link's settings: which end waits for which, the gap between them, and the way out when its
//! dates break it (`lk`, `Timeline.dc.html:195-201`).
use crate::ui::Clickable as _;
use domain::{LINK_GAP_MAX, LINK_OVERLAP_MAX, Link, LinkRule, PlanItem};
use gpui_kit::{
    AnyElement, BoxShadow, Div, FocusHandle, FontWeight, Pixels, Point, Rgba, Role, SharedString,
    Stateful, Window, anchored, deferred, div, point, prelude::*, transparent_black,
};
use protocol::Op;

use super::{
    super::Workspace,
    links,
    plan::{self, Conflict, Show},
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme::{self, Palette},
    ui::{
        self,
        tokens::{self, FOCUS_RING, PageColors},
    },
};

/// A rule, its name, and its picture: where the two bars start and how long they are.
type Rule = (LinkRule, &'static str, [(f32, f32); 2]);

const RULES: [Rule; 4] = [
    (
        LinkRule::FinishStart,
        "Starts after it finishes",
        [(3., 10.), (17., 10.)],
    ),
    (
        LinkRule::StartStart,
        "Starts after it starts",
        [(3., 14.), (3., 20.)],
    ),
    (
        LinkRule::FinishFinish,
        "Finishes after it finishes",
        [(13., 14.), (5., 22.)],
    ),
    (
        LinkRule::StartFinish,
        "Finishes after it starts",
        [(17., 10.), (3., 10.)],
    ),
];

/// The link whose settings are open, and where.
pub(super) struct Settings {
    pub(super) link: (PlanItem, PlanItem),
    at: Point<Pixels>,
    focus: FocusHandle,
}

impl Workspace {
    /// Lights the link under the pointer.
    pub(super) fn over_link(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(screen) = self
            .timeline
            .as_mut()
            .filter(|screen| screen.held.is_none())
        else {
            return;
        };
        let dot = screen.on_chart(at);
        // The last one drawn is on top.
        let over = screen
            .links
            .iter()
            .rev()
            .find(|link| links::on_line(&link.corners, dot))
            .map(|link| link.link);
        if screen.over != over {
            screen.over = over;
            cx.notify();
        }
    }

    pub(super) fn open_link_settings(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.over_link(at, cx);
        if !self.may_plan_timeline() {
            return;
        }
        if let Some(screen) = &mut self.timeline
            && let Some(link) = screen.over
        {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            screen.settings = Some(Settings {
                link,
                at: point(at.x - px(40.), at.y + px(10.)),
                focus,
            });
            cx.notify();
        }
    }

    pub(super) fn close_link_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(screen) = &mut self.timeline else {
            return false;
        };
        if screen.settings.take().is_none() {
            return false;
        }
        screen.over = None;
        screen.focus.focus(window, cx);
        cx.notify();
        true
    }

    fn change_link(&mut self, link: Link<PlanItem>, cx: &mut Context<Self>) {
        let skip_days_off = self.shows(Show::SkipDaysOff);
        let op = Op::LinkTasks {
            link,
            skip_days_off,
        };
        self.edit(vec![op], cx);
    }

    pub(super) fn unlink(&mut self, (before, after): (PlanItem, PlanItem), cx: &mut Context<Self>) {
        self.plan_edit(
            Op::UnlinkTasks { before, after },
            "Link removed".to_owned(),
            cx,
        );
    }
}

pub(super) fn render(
    this: &mut Workspace,
    p: &Palette,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let settings = this.timeline.as_ref()?.settings.as_ref()?;
    let (ends, at, focus) = (settings.link, settings.at, settings.focus.clone());
    let schedule = this.page_schedule()?;
    // Someone else may have removed it meanwhile.
    let link = *schedule
        .links
        .iter()
        .find(|link| (link.before, link.after) == ends)?;
    let page = tokens::page(p.mode);
    let (first, then, conflict) = {
        let model = this.engine.model();
        (
            plan::title(&model, link.before)?,
            plan::title(&model, link.after)?,
            plan::conflict(&model, &schedule, link),
        )
    };
    let rule = plan::sentence(link.rule, &first, "");
    let rule = rule.trim_start();
    let summary = format!("{}{}", rule[..1].to_uppercase(), &rule[1..]);
    let rules = RULES.map(|rule| rule_row(this, link, rule, &page, cx));
    let gap = gap_row(this, link, &page, cx);
    let conflict = conflict.map(|conflict| conflict_box(this, link, conflict, &page, cx));
    let foot = foot(this, ends, &page, cx);
    let shadow = BoxShadow::new(px(0.), px(16.), page.pop_sh.into()).blur_radius(px(40.));
    let panel = div()
        .id("link-settings")
        .debug_selector(|| "link-settings".to_owned())
        .role(Role::Dialog)
        .aria_label("Link settings")
        .track_focus(&focus)
        .occlude()
        .w(px(316.))
        .rounded(px(14.))
        .bg(page.menu)
        .border_1()
        .border_color(page.b2)
        .shadow(vec![shadow])
        .overflow_hidden()
        .text_size(px(13.))
        .text_color(page.tx)
        .on_mouse_down_out(cx.listener(|this, _, window, cx| {
            this.close_link_settings(window, cx);
        }))
        .child(
            div()
                .px(px(14.))
                .pt(px(13.))
                .pb(px(10.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(then),
                )
                .child(div().text_size(px(12.5)).text_color(page.mu).child(summary)),
        )
        .child(
            div()
                .id("link-rules")
                .role(Role::RadioGroup)
                .aria_label("Rule")
                .px(px(6.))
                .children(rules),
        )
        .child(gap)
        .children(conflict)
        .child(foot);
    let popup = anchored()
        .position(at)
        .snap_to_window_with_margin(px(8.))
        .child(motion::pop_in("link-settings-in", panel));
    Some(deferred(popup).into_any_element())
}

/// What the dates break, and the move that puts it right.
fn conflict_box(
    this: &mut Workspace,
    link: Link<PlanItem>,
    conflict: Conflict,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let fix = button(this, "link-fix", conflict.fix.clone(), cx)
        .h(px(28.))
        .px(px(10.))
        .rounded(px(8.))
        .bg(page.bad)
        .text_color(page.card)
        .font_weight(FontWeight::MEDIUM)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.close_link_settings(window, cx);
            this.fix_link(&link, cx);
        }))
        .child(conflict.fix);
    div()
        .mx(px(10.))
        .mb(px(10.))
        .px(px(12.))
        .py(px(10.))
        .rounded(px(10.))
        .bg(page.bad_bg)
        .text_color(page.bad_fg)
        .text_size(px(12.5))
        .line_height(px(18.))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(8.))
        .child(conflict.why)
        .child(fix)
}

/// A plain control: its name, its tab stop and its focus ring.
pub(super) fn button(
    this: &mut Workspace,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = id.into();
    let focus = this.sidebar.keyed(&id, cx);
    div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(label)
        .track_focus(&focus)
        .flex()
        .items_center()
        .clickable()
        .border_1()
        .border_color(transparent_black())
        .focus_visible(|button| button.border_color(FOCUS_RING))
}

fn rule_row(
    this: &mut Workspace,
    link: Link<PlanItem>,
    (rule, name, bars): Rule,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let on = link.rule == rule;
    let (hov, inks) = (page.hov, [page.b4, page.acc]);
    // 4 px strokes with round ends: each bar reaches 2 px past its line.
    let bar = |(x, long): (f32, f32), y: f32, ink: Rgba| {
        div()
            .absolute()
            .left(px(x - 2.))
            .top(px(y - 2.))
            .w(px(long + 4.))
            .h(px(4.))
            .rounded(px(2.))
            .bg(ink)
    };
    button(this, name, name, cx)
        .role(Role::RadioButton)
        .aria_selected(on)
        .w_full()
        .h(px(36.))
        .gap(px(10.))
        .px(px(8.))
        .rounded(px(9.))
        .when(on, |row| row.bg(hov))
        .hover(move |row| row.bg(hov))
        .on_click(cx.listener(move |this, _, _, cx| {
            if !on {
                this.change_link(Link { rule, ..link }, cx);
            }
        }))
        .child(
            div()
                .relative()
                .flex_none()
                .w(px(30.))
                .h(px(16.))
                .child(bar(bars[0], 4., inks[0]))
                .child(bar(bars[1], 12., inks[1])),
        )
        .child(div().flex_1().child(name))
        .when(on, |row| row.child(ui::icon(Icon::Check, 14., page.tx)))
}

fn gap_row(
    this: &mut Workspace,
    link: Link<PlanItem>,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let says = match link.gap {
        1.. => "Waits before it can go ahead",
        0 => "Goes ahead straight away",
        _ => "Overlaps by this much",
    };
    let hov = page.hov;
    let mut step = |id: &'static str, label: &'static str, icon: Icon, by: i16| {
        let gap = (link.gap + by).clamp(-LINK_OVERLAP_MAX, LINK_GAP_MAX);
        button(this, id, label, cx)
            .size(px(30.))
            .justify_center()
            .rounded(px(8.))
            .border_color(page.b2)
            .hover(move |button| button.bg(hov))
            .on_click(cx.listener(move |this, _, _, cx| {
                if gap != link.gap {
                    this.change_link(Link { gap, ..link }, cx);
                }
            }))
            .child(ui::icon(icon, 13., page.tx))
    };
    let less = step("gap-less", "One day less", Icon::Minus, -1);
    let more = step("gap-more", "One day more", Icon::Plus, 1);
    div()
        .mt(px(6.))
        .px(px(14.))
        .py(px(10.))
        .border_t_1()
        .border_color(page.b1)
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child("Gap")
                .child(div().text_size(px(12.)).text_color(page.mu).child(says)),
        )
        .child(less)
        .child(
            div()
                .min_w(px(58.))
                .text_center()
                .font_features(theme::tabular())
                .child(plan::count(link.gap.abs().into(), "day")),
        )
        .child(more)
}

fn foot(
    this: &mut Workspace,
    ends: (PlanItem, PlanItem),
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Div {
    let hov = page.hov;
    let remove = button(this, "link-remove", "Remove link", cx)
        .h(px(32.))
        .px(px(9.))
        .gap(px(7.))
        .rounded(px(8.))
        .text_color(page.bad_fg)
        .hover(move |button| button.bg(hov))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.close_link_settings(window, cx);
            this.unlink(ends, cx);
        }))
        .child(ui::icon(Icon::Trash, 14., page.bad_fg))
        .child("Remove link");
    let done = button(this, "link-done", "Done", cx)
        .h(px(32.))
        .px(px(14.))
        .rounded(px(8.))
        .bg(page.pri)
        .text_color(page.onpri)
        .font_weight(FontWeight::MEDIUM)
        .on_click(cx.listener(|this, _, window, cx| {
            this.close_link_settings(window, cx);
        }))
        .child("Done");
    div()
        .flex()
        .justify_between()
        .py(px(8.))
        .pl(px(6.))
        .pr(px(8.))
        .border_t_1()
        .border_color(page.b1)
        .child(remove)
        .child(done)
}
