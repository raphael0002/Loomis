//! The Calendar tab: the week's timers on their hours (`Timesheet.dc.html:130-136, 274, 290-293`).
//! Time typed by hand has no start, so it counts in its day's total only.
use client::now_ms;
use domain::{ENTRY_MAX_MINUTES, TimeEntryId, clock_text, total_text};
use gpui_kit::{
    BoxShadow, Div, FontWeight, Rgba, Role, SharedString, Stateful, div, prelude::*, relative,
    transparent_black,
};
use protocol::Op;

use super::{
    Open, Screen, card, drop_menu,
    grid::sum_text,
    sheet::{Block, Sheet, minute_of_day},
    short_weekday, weekday,
};
use crate::{
    icons::Icon,
    motion,
    scale::px,
    theme,
    ui::tokens,
    views::{Workspace, menu, planning::date_text},
};

/// Pixels a minute takes.
const MINUTE: f32 = 0.96;
/// The hours the calendar always shows: 8:30 to 18:30.
const FROM: u16 = 510;
const TO: u16 = 1110;
/// Minutes one press adds to an entry or takes off it.
const STEP: u16 = 15;

/// What the calendar covers, in minutes after midnight.
#[derive(Clone, Copy)]
struct Hours {
    from: u16,
    to: u16,
}

impl Hours {
    /// 8:30 to 18:30, wider when an entry lies outside.
    fn of(blocks: &[Block]) -> Self {
        let first = blocks.iter().map(|block| block.start).min();
        let last = blocks.iter().map(|block| block.start + block.minutes).max();
        Self {
            // Half an hour over the first entry's hour, as 8:30 is over 9:00.
            from: first.map_or(FROM, |at| (at / 60 * 60).saturating_sub(30).min(FROM)),
            to: last.map_or(TO, |at| (at + 20).max(TO)),
        }
    }

    fn y(self, minute: u16) -> f32 {
        (f32::from(minute) - f32::from(self.from)) * MINUTE
    }

    /// The full hours with a line.
    fn lines(self) -> impl Iterator<Item = u16> {
        (self.from.div_ceil(60)..=self.to.saturating_sub(40) / 60).map(|hour| hour * 60)
    }
}

impl Workspace {
    /// Gives a calendar entry `minutes`.
    fn retime_entry(&mut self, id: TimeEntryId, minutes: u16, cx: &mut Context<Self>) {
        let op = Op::UpdateTimeEntry {
            id,
            billable: None,
            minutes: Some(minutes),
            archived: None,
            note: None,
            day: None,
            started_ms: None,
        };
        if self.edit(vec![op], cx).is_some() {
            self.show_toast(format!("Now {}", total_text(minutes.into())), cx);
        }
    }

    fn delete_entry(&mut self, id: TimeEntryId, cx: &mut Context<Self>) {
        let op = Op::UpdateTimeEntry {
            id,
            billable: None,
            minutes: None,
            archived: Some(true),
            note: None,
            day: None,
            started_ms: None,
        };
        if let Some(step) = self.edit(vec![op], cx) {
            self.show_undo("Entry deleted", step, cx);
        }
    }
}

/// The Calendar tab's card: Monday to Friday, and the weekend's days that hold time.
pub(super) fn render(
    sheet: &Sheet,
    screen: &Screen,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let page = tokens::page(p.mode);
    let hours = Hours::of(&sheet.blocks);
    let shown: Vec<usize> = (0..7)
        .filter(|at| *at < 5 || sheet.week.days[*at] > 0)
        .collect();
    let height = px(hours.y(hours.to));
    let heads = shown.iter().map(|at| day_head(*at, sheet, &page));
    let columns: Vec<_> = shown
        .iter()
        .map(|at| day_column(*at, sheet, screen, hours, p, cx).h(height))
        .collect();
    let labels = hours.lines().map(|minute| {
        div()
            .absolute()
            .right(px(9.))
            .top(px(hours.y(minute) - 8.))
            .h(px(16.))
            .flex()
            .items_center()
            .text_size(px(11.5))
            .text_color(page.mu)
            .child(clock_text(minute.into()))
    });
    card("sheet-calendar", "Calendar", &page)
        .overflow_hidden()
        .child(
            div().id("sheet-calendar-scroll").overflow_x_scroll().child(
                div()
                    .min_w(px(760.))
                    .font_features(theme::tabular())
                    .child(
                        div()
                            .flex()
                            .border_b_1()
                            .border_color(page.b1)
                            .child(div().w(px(52.)).flex_none())
                            .children(heads),
                    )
                    .child(
                        div()
                            .flex()
                            .child(
                                div()
                                    .relative()
                                    .w(px(52.))
                                    .h(height)
                                    .flex_none()
                                    .children(labels),
                            )
                            .children(columns),
                    ),
            ),
        )
}

fn tint(at: usize, sheet: &Sheet, page: &tokens::PageColors) -> Rgba {
    if sheet.day(at) == sheet.today {
        page.row_sel
    } else {
        page.card
    }
}

/// A day's name, date and total.
fn day_head(at: usize, sheet: &Sheet, page: &tokens::PageColors) -> Div {
    let day = sheet.day(at);
    let ink = if day == sheet.today {
        page.info_fg
    } else {
        page.tx
    };
    div()
        .flex_1()
        .min_w_0()
        .h(px(46.))
        .pt(px(14.))
        .px(px(10.))
        .border_l_1()
        .border_color(page.line)
        .bg(tint(at, sheet, page))
        .flex()
        .items_baseline()
        .gap(px(6.))
        .text_size(px(13.))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink)
                .child(short_weekday(at)),
        )
        .child(
            div()
                .flex_1()
                .text_size(px(12.))
                .text_color(page.mu)
                .child(date_text(day, day)),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(page.tx3)
                .child(sum_text(sheet.week.days[at])),
        )
}

/// A day's hour lines and entries, and the time now on today's.
fn day_column(
    at: usize,
    sheet: &Sheet,
    screen: &Screen,
    hours: Hours,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let lines = hours.lines().map(|minute| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(hours.y(minute)))
            .h(px(1.))
            .bg(page.line)
    });
    let entries: Vec<_> = sheet
        .blocks
        .iter()
        .filter(|block| block.day == at)
        .map(|block| entry(block, sheet, screen, hours, p, cx))
        .collect();
    let now = (sheet.day(at) == sheet.today)
        .then(|| minute_of_day(now_ms()))
        .flatten()
        .filter(|minute| (hours.from..hours.to).contains(minute));
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .border_l_1()
        .border_color(page.line)
        .bg(tint(at, sheet, &page))
        .children(lines)
        .children(entries)
        .children(now.map(|minute| {
            div()
                .absolute()
                .left(px(-4.))
                .right_0()
                .top(px(hours.y(minute)))
                .h(px(2.))
                .bg(tokens::MARK_LATE)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(-3.))
                        .size(px(8.))
                        .rounded_full()
                        .bg(tokens::MARK_LATE),
                )
        }))
}

/// One entry on its hours; it opens a menu, unless the week is locked.
fn entry(
    block: &Block,
    sheet: &Sheet,
    screen: &Screen,
    hours: Hours,
    p: &theme::Palette,
    cx: &mut Context<Workspace>,
) -> Div {
    let page = tokens::page(p.mode);
    let id = block.id;
    let colour = theme::hex(&block.colour, page.acc);
    let fill = colour.opacity(match p.mode {
        theme::Mode::Light => 0.122,
        theme::Mode::Dark => 0.2,
    });
    // The project's colour, taken most of the way to the text's so it reads on its own tint.
    let ink = motion::lerp_color(colour, page.tx, 0.6);
    let (from, to) = (
        clock_text(block.start.into()),
        clock_text(u32::from(block.start) + u32::from(block.minutes)),
    );
    let tall = f32::from(block.minutes) * MINUTE - 3.;
    let height = tall.max(18.);
    let open = screen.menu.is_open(Open::Entry(id));
    let menu = open.then(|| {
        let panel = entry_menu(block, screen, &page, cx);
        menu::under(height, menu::Side::Left, panel)
    });
    let ring = BoxShadow::new(px(0.), px(0.), page.card.into()).spread_radius(px(1.));
    let lifted = BoxShadow::new(px(0.), px(2.), page.sh_h.into()).blur_radius(px(8.));
    let edge = ring.clone();
    let button = div()
        .id(SharedString::from(format!("sheet-entry-{id}")))
        .role(Role::Button)
        .aria_label(SharedString::from(format!(
            "{}, {} {from} to {to}",
            block.title,
            weekday(block.day)
        )))
        .size_full()
        .px(px(9.))
        .pt(px(if tall > 44. {
            6.
        } else if tall > 28. {
            7.
        } else {
            1.
        }))
        .rounded(px(9.))
        .overflow_hidden()
        .border_1()
        .border_color(transparent_black())
        .bg(fill)
        .shadow(vec![ring])
        .flex()
        .flex_col()
        .gap(px(2.))
        .text_color(ink)
        .child(
            div()
                .w_full()
                .truncate()
                .text_size(px(12.5))
                .line_height(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .child(block.title.clone()),
        )
        .when(tall > 44., |button| {
            button.child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(12.))
                    .line_height(px(15.))
                    .opacity(0.85)
                    .child(format!("{from} – {to}")),
            )
        })
        .when_some(
            screen.entries.get(&id).filter(|_| !sheet.locked()),
            |button, focus| {
                button
                    .track_focus(focus)
                    .aria_expanded(open)
                    .cursor_pointer()
                    .hover(move |button| button.shadow(vec![edge, lifted]))
                    .focus_visible(|button| button.border_color(tokens::FOCUS_RING))
                    .on_click(cx.listener(move |this, event, window, cx| {
                        this.press_sheet_menu(Open::Entry(id), event, window, cx);
                    }))
            },
        );
    let selector = format!("sheet-entry-{}-{}", block.day, block.start);
    div()
        .debug_selector(move || selector.clone())
        .absolute()
        .left(px(5.))
        .right(px(5.))
        .top(px(hours.y(block.start) + 1.))
        .h(px(height))
        .child(button)
        .children(menu)
}

/// Fifteen minutes more or less, billable or not, and Delete (`Timesheet.dc.html:275`).
fn entry_menu(
    block: &Block,
    screen: &Screen,
    page: &tokens::PageColors,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let id = block.id;
    let retimed = [
        (
            "sheet-entry-more",
            "Add 15 minutes",
            Icon::PlusSmall,
            (block.minutes + STEP).min(ENTRY_MAX_MINUTES),
        ),
        (
            "sheet-entry-less",
            "Remove 15 minutes",
            Icon::Minus,
            block
                .minutes
                .saturating_sub(STEP)
                .max(STEP.min(block.minutes)),
        ),
    ];
    let rows: Vec<_> = retimed
        .into_iter()
        .zip(screen.menu.rows())
        .map(|((name_id, name, icon, minutes), focus)| {
            menu::item(
                name_id,
                Some(focus),
                menu::Text {
                    name: name.to_owned(),
                    mark: menu::Mark::Icon(icon),
                    ..menu::Text::default()
                },
                false,
                page,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_timesheet_menu(window, cx);
                this.retime_entry(id, minutes, cx);
            }))
        })
        .collect();
    let billable = block.billable;
    let bill = menu::item(
        "sheet-entry-billable",
        screen.menu.rows().get(2),
        menu::Text {
            name: if billable {
                "Mark as not billable"
            } else {
                "Mark as billable"
            }
            .to_owned(),
            mark: menu::Mark::Icon(Icon::Dollar),
            ..menu::Text::default()
        },
        false,
        page,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        this.close_timesheet_menu(window, cx);
        this.bill_entries([id], !billable, cx);
    }));
    let delete = menu::item(
        "sheet-entry-delete",
        screen.menu.rows().get(3),
        menu::Text {
            name: "Delete entry".to_owned(),
            mark: menu::Mark::Icon(Icon::Bin),
            danger: true,
            ..menu::Text::default()
        },
        false,
        page,
    )
    .border_t_1()
    .border_color(page.b1)
    .on_click(cx.listener(move |this, _, window, cx| {
        this.close_timesheet_menu(window, cx);
        this.delete_entry(id, cx);
    }));
    let title = format!("{} · {}", block.title, total_text(block.minutes.into()));
    drop_menu(title, 230., page, cx)
        .children(rows)
        .child(bill)
        .child(div().w(relative(1.)).child(delete))
}
