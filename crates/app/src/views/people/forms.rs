//! The forms of money: a person's rate, a project's budget and how it bills, an expense and a
//! subscription; and
//! the one that keeps a person out. They open over every page, one at a time.
mod about;
mod budget;
mod expense;
mod moderate;
mod rate;
mod subscription;

use std::rc::Rc;

use domain::{ChannelId, Currency, ProjectId, spent_on};
use gpui_kit::{
    AnyElement, App, Div, Entity, FocusHandle, Focusable as _, FontWeight, MouseDownEvent, Rgba,
    Role, SharedString, Stateful, Subscription, Window,
    component::input::{Input, InputEvent, InputState},
    div,
    prelude::*,
    transparent_black,
};

pub(in crate::views) use budget::Start;
pub(in crate::views) use client::report::{rates_of, typed_amount};
pub(in crate::views) use moderate::Step;

use super::{
    super::{
        Workspace,
        menu::{self, Menu, Side},
        picker::{
            field::{DayEvent, DayField},
            month::Allowed,
        },
        planning::today,
    },
    kit,
};
use crate::{
    components::scroller::Scroller,
    icons::Icon,
    scale::px,
    theme,
    ui::{
        self,
        tokens::{self, PageColors},
    },
};

/// What happens to hours when their rate goes.
pub(in crate::views) const RATE_GONE: &str =
    "The hours it covered count at the rate before it, or at none.";

/// Why a rate stays.
pub(in crate::views) const RATES_WHY: &str = "Only admins with finance access remove rates.";

/// What a date field says about text that is no day.
const PICK_A_DAY: &str = "Pick a day, or type one such as Dec 31.";

/// What can be typed in a form.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Name {
    Cost,
    Bill,
    From,
    Hours,
    Money,
    Fee,
    Amount,
    Category,
    Day,
    Note,
    Product,
    Provider,
    Every,
    Started,
    Renews,
    Site,
    Account,
    Reason,
    About,
}

impl Name {
    /// Its test selector, label and placeholder.
    const fn look(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Cost => ("form-cost", "Cost an hour", "60"),
            Self::Bill => ("form-bill", "Billed an hour", "Optional"),
            Self::From => ("form-from", "Starts on", "Pick a day"),
            Self::Hours => ("form-hours", "Hours budget", "No hours budget"),
            Self::Money => ("form-money", "Money budget", "No money budget"),
            Self::Fee => ("form-fee", "Fee", "12,000"),
            Self::Amount => ("form-amount", "Amount", "125.50"),
            Self::Category => ("form-category", "Category", "Software, travel, printing"),
            Self::Day => ("form-day", "Day", "Pick a day"),
            Self::Note => ("form-note", "Note", "Optional"),
            Self::Product => ("form-product", "Name", "example.com"),
            Self::Provider => ("form-provider", "Paid to", "Optional"),
            Self::Every => ("form-every", "Paid every", "1"),
            Self::Started => ("form-started", "Started on", "Optional"),
            Self::Renews => ("form-renews", "Next renewal", "Pick a day"),
            Self::Site => ("form-site", "Web address", "Optional"),
            Self::Account => ("form-account", "Account note", "Optional"),
            Self::Reason => ("form-reason", "Reason", "Optional"),
            Self::About => (
                "form-about",
                "What\u{2019}s this call about?",
                "Sprint review",
            ),
        }
    }

    /// Which days it takes, if it is a date.
    fn days(self) -> Option<Allowed> {
        match self {
            Self::From | Self::Started | Self::Renews => Some(Rc::new(|_| true)),
            Self::Day => Some(Rc::new(|day| spent_on(day, today()))),
            _ => None,
        }
    }
}

/// The date field around a form's input, and what listens to it.
struct Dated {
    field: Entity<DayField>,
    _picked: Subscription,
}

struct Field {
    name: Name,
    input: Entity<InputState>,
    /// The month under it, for a date.
    dated: Option<Dated>,
    /// What stood in it when it was filled.
    was: String,
    /// Why it cannot be saved, and the text that is about.
    error: Option<(SharedString, SharedString)>,
    _typed: Subscription,
}

impl Field {
    fn typed(&self, cx: &App) -> bool {
        self.input.read(cx).value().as_ref() != self.was.as_str()
    }
}

enum Kind {
    Rate(rate::Rate),
    Budget(budget::Budget),
    Expense(expense::Expense),
    Subscription(subscription::Subscription),
    Moderate(moderate::Moderate),
    About(ChannelId),
}

/// The choices a form lists under a button.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pop {
    Person,
    Scope,
    Length,
    Wipe,
    Kind,
    Unit,
}

pub(in crate::views) struct Form {
    kind: Kind,
    fields: Vec<Field>,
    ends: kit::Ends,
    menu: Menu<Pop>,
    /// The button whose menu is open, for when it closes.
    opener: Option<FocusHandle>,
    /// What had the keyboard before the form.
    back: Option<FocusHandle>,
    /// A choice differs from what the form opened with, or something was already changed in it.
    changed: bool,
}

/// What is wrong, field by field.
type Wrong = Vec<(Name, &'static str)>;

impl Dated {
    fn new(
        name: Name,
        input: Entity<InputState>,
        days: Allowed,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let (id, label, _) = name.look();
        let field = cx.new(|cx| DayField::new((id, label), input, days, window, cx));
        let picked = cx.subscribe_in(
            &field,
            window,
            move |this: &mut Workspace, _, event: &DayEvent, window, cx| match event {
                DayEvent::Picked => {
                    if let Some(field) = this.form.as_mut().and_then(|form| form.field(name)) {
                        field.error = None;
                    }
                    cx.notify();
                }
                DayEvent::Enter => this.save_form(window, cx),
            },
        );
        Self {
            field,
            _picked: picked,
        }
    }
}

impl Form {
    fn new(kind: Kind, names: &[Name], window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let mut fields = Vec::with_capacity(names.len());
        for &name in names {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(name.look().2));
            let typed = cx.subscribe_in(
                &input,
                window,
                move |this: &mut Workspace, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        // Enter says Change too, with the text as it was.
                        let text = input.read(cx).value();
                        if let Some(field) = this.form.as_mut().and_then(|form| form.field(name)) {
                            field.error.take_if(|(_, about)| *about != text);
                        }
                        cx.notify();
                    }
                    // A date field says itself what Enter means.
                    InputEvent::PressEnter { .. } if name.days().is_none() => {
                        this.save_form(window, cx);
                    }
                    InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => {
                        cx.notify();
                    }
                },
            );
            let dated = name
                .days()
                .map(|days| Dated::new(name, input.clone(), days, window, cx));
            fields.push(Field {
                name,
                input,
                dated,
                was: String::new(),
                error: None,
                _typed: typed,
            });
        }
        Self {
            kind,
            fields,
            ends: kit::Ends::new(cx),
            menu: Menu::new(),
            opener: None,
            back: window.focused(cx),
            changed: false,
        }
    }

    fn field(&mut self, name: Name) -> Option<&mut Field> {
        self.fields.iter_mut().find(|field| field.name == name)
    }

    fn text(&self, name: Name, cx: &App) -> String {
        let field = self.fields.iter().find(|field| field.name == name);
        field.map_or_else(String::new, |field| {
            field.input.read(cx).value().trim().to_owned()
        })
    }

    /// Puts `text` in a field as what it says from now on: that is not a change to lose.
    fn fill(&mut self, name: Name, text: String, window: &mut Window, cx: &mut Context<Workspace>) {
        if let Some(field) = self.field(name) {
            field.was.clone_from(&text);
        }
        self.put(name, text, window, cx);
    }

    /// Puts `text` in a field as if it was typed.
    fn put(&mut self, name: Name, text: String, window: &mut Window, cx: &mut Context<Workspace>) {
        if let Some(field) = self.field(name) {
            field.error = None;
            if let Some(dated) = &field.dated {
                dated.field.update(cx, |day, cx| day.mark_wrong(false, cx));
            }
            let input = field.input.clone();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    /// Whether a field says something else than it was filled with.
    fn typed(&self, name: Name, cx: &App) -> bool {
        let mut fields = self.fields.iter();
        fields.any(|field| field.name == name && field.typed(cx))
    }

    fn typed_in(&self, cx: &App) -> bool {
        self.fields.iter().any(|field| field.typed(cx))
    }

    /// Whether a date field shows its month.
    fn month_open(&self, cx: &App) -> bool {
        let mut dates = self.fields.iter().filter_map(|field| field.dated.as_ref());
        dates.any(|dated| dated.field.read(cx).is_open())
    }

    /// Whether closing it would lose something.
    fn touched(&self, cx: &App) -> bool {
        self.changed || self.typed_in(cx)
    }

    /// What closing it now would lose. An open menu of it closes first.
    pub(in crate::views) fn unsaved(&self, cx: &App) -> Option<&'static str> {
        let lost = self.touched(cx) && self.menu.kind().is_none();
        lost.then_some(match self.kind {
            Kind::Rate(_) => "this rate",
            Kind::Budget(_) => "this budget",
            Kind::Expense(_) => "this expense",
            Kind::Subscription(_) => "this subscription",
            Kind::Moderate(_) | Kind::About(_) => "what you wrote",
        })
    }

    fn focus(&self, name: Name, window: &mut Window, cx: &mut Context<Workspace>) {
        if let Some(field) = self.fields.iter().find(|field| field.name == name) {
            field.input.update(cx, |input, cx| input.focus(window, cx));
        }
    }
}

impl Workspace {
    fn show_form(&mut self, form: Form, first: Name, window: &mut Window, cx: &mut Context<Self>) {
        self.close_picker(window, cx);
        form.focus(first, window, cx);
        self.form = Some(form);
        cx.notify();
    }

    /// True if a form was open. Its menu closes first; then the keyboard goes back to where it was.
    pub(in crate::views) fn close_form(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(form) = &mut self.form else {
            return false;
        };
        cx.notify();
        if form.menu.close().is_some() {
            if let Some(opener) = form.opener.take() {
                opener.focus(window, cx);
            }
            return true;
        }
        let back = form.back.take();
        self.form = None;
        back.unwrap_or_else(|| self.page_focus().clone())
            .focus(window, cx);
        true
    }

    /// Enter in a field, or the main button: saves, or says under each field what is wrong and
    /// goes to the first of them.
    fn save_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.form else {
            return;
        };
        let saved = match &form.kind {
            Kind::Rate(_) => self.save_rate(cx),
            Kind::Budget(_) => self.save_budget(window, cx),
            Kind::Expense(_) => self.save_expense(cx),
            Kind::Subscription(_) => self.save_subscription(cx),
            Kind::Moderate(_) => self.save_moderation(cx),
            Kind::About(channel) => {
                let channel = *channel;
                self.save_about(channel, cx)
            }
        };
        match saved {
            Ok(true) => {
                self.close_form(window, cx);
            }
            Ok(false) => {}
            Err(wrong) => self.refuse(&wrong, window, cx),
        }
    }

    fn refuse(&mut self, wrong: &Wrong, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.form else {
            return;
        };
        for (name, why) in wrong {
            if let Some(field) = form.field(*name) {
                field.error = Some(((*why).into(), field.input.read(cx).value()));
                if let Some(dated) = &field.dated {
                    dated.field.update(cx, |day, cx| day.mark_wrong(true, cx));
                }
            }
        }
        if let Some((first, _)) = wrong.first() {
            form.focus(*first, window, cx);
        }
        cx.notify();
    }

    /// The projects a form offers, by name, each with its colour.
    fn form_projects(&self) -> Vec<(ProjectId, String, String)> {
        let model = self.engine.model();
        let mut projects: Vec<_> = model
            .projects()
            .filter(|project| !project.archived)
            .map(|project| (project.id, project.name.clone(), project.color.clone()))
            .collect();
        projects.sort_by_cached_key(|(_, name, _)| name.to_lowercase());
        projects
    }

    /// Opens the choices of `pop`, the one at `at` focused.
    fn open_form_menu(
        &mut self,
        pop: Pop,
        (count, at): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opener = window.focused(cx);
        if let Some(form) = &mut self.form {
            form.opener = opener;
            form.menu.open(pop, count, at, window, cx);
        }
        cx.notify();
    }
}

/// The open form, over whichever page it was opened from.
pub(in crate::views) fn layer(
    this: &Workspace,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let form = this.form.as_ref()?;
    // A form leaves with the right that opened it, as the amounts in it must.
    let may = match &form.kind {
        Kind::Rate(_) => this.may_rates(),
        Kind::Budget(budget) => budget.may(this),
        Kind::Expense(expense) => expense.may(this),
        Kind::Subscription(subscription) => subscription.may(this),
        Kind::Moderate(moderate) => moderate.may(this),
        Kind::About(channel) => this.may_speak(*channel),
    };
    if !may {
        return None;
    }
    let page = tokens::page(theme::palette(cx).mode);
    Some(match &form.kind {
        Kind::Rate(rate) => rate::render(this, (form, rate), &page, window, cx),
        Kind::Budget(budget) => budget::render(this, (form, budget), &page, window, cx),
        Kind::Expense(expense) => expense::render(this, (form, expense), &page, window, cx),
        Kind::Subscription(it) => subscription::render(this, (form, it), &page, window, cx),
        Kind::Moderate(it) => moderate::render(this, (form, it), &page, window, cx),
        Kind::About(_) => about::render(form, &page, window, cx),
    })
}

/// What a form says about itself.
struct Frame {
    id: &'static str,
    title: String,
    /// What it is for, under the title.
    line: String,
    save: &'static str,
}

/// A form's fields, under one another, for [`frame`].
fn fields(page: &PageColors) -> Scroller {
    Scroller::new("form-fields", Role::Group, "Fields", page.menu)
        .px(px(20.))
        .pt(px(16.))
        .pb(px(20.))
        .flex()
        .flex_col()
        .gap(px(16.))
}

/// The dialog of a form: its title, `body`, then `extra`, Cancel and the main button.
fn frame(
    form: &Form,
    about: Frame,
    fields: Scroller,
    extra: Option<AnyElement>,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let title = div()
        .flex()
        .items_start()
        .pt(px(16.))
        .pl(px(20.))
        .pr(px(12.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(17.))
                        .line_height(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(about.title.clone()),
                )
                .child(hint(about.line, page.mu)),
        )
        .child(
            kit::button("form-close", "Close", page, kit::close, cx)
                .track_focus(&form.ends.first)
                .size(px(32.))
                .px_0()
                .border_color(transparent_black())
                .bg(transparent_black())
                .child(ui::icon(Icon::Cancel, 15., page.mu)),
        );
    let foot = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .py(px(12.))
        .px(px(16.))
        .border_t_1()
        .border_color(page.b1)
        .child(div().flex_1().flex().children(extra))
        .child(kit::button("form-cancel", "Cancel", page, kit::close, cx).child("Cancel"))
        .child(
            kit::primary("form-save", about.save, page, Workspace::save_form, cx)
                .track_focus(&form.ends.last)
                .child(about.save),
        );
    let body = div()
        .min_h_0()
        .flex()
        .flex_col()
        .child(title)
        .child(fields)
        .child(foot);
    let dialog = kit::Dialog {
        id: about.id,
        label: about.title.into(),
        width: 520.,
        top: 0.08,
        // A menu may reach past the dialog; a press on it is not a press beside the dialog.
        stays: form.touched(cx) || form.menu.kind().is_some() || form.month_open(cx),
    };
    dialog.show(&form.ends, body, page, window, cx)
}

fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into())
}

/// The quiet line under a control.
fn hint(text: impl Into<SharedString>, ink: Rgba) -> Div {
    div()
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(ink)
        .child(text.into())
}

/// A field with its name over it and, under it, what is wrong or else `help`; `unit` stands at
/// its end.
fn field(
    form: &Form,
    name: Name,
    unit: Option<SharedString>,
    help: Option<SharedString>,
    page: &PageColors,
    window: &Window,
    cx: &Context<Workspace>,
) -> Div {
    let (selector, title, _) = name.look();
    let Some(field) = form.fields.iter().find(|field| field.name == name) else {
        return div();
    };
    let edge = if field.error.is_some() {
        page.bad_fg
    } else if field.input.focus_handle(cx).is_focused(window) {
        tokens::FOCUS_RING
    } else {
        page.b2
    };
    let shown = if let Some(dated) = &field.dated {
        dated.field.clone().into_any_element()
    } else {
        let input = Input::new(&field.input)
            .aria_label(title)
            .appearance(false)
            .px_0()
            .py_0()
            .text_size(px(13.5));
        let unit = unit.map(|unit| {
            div()
                .flex_none()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child(unit)
        });
        kit::field_box(page)
            .debug_selector(move || selector.to_owned())
            .border_color(edge)
            .child(div().flex_1().min_w_0().child(input))
            .children(unit)
            .into_any_element()
    };
    let under = match (&field.error, help) {
        (Some((error, _)), _) => Some((error.clone(), page.bad_fg, Role::Alert)),
        (None, Some(help)) => Some((help, page.mu, Role::Label)),
        (None, None) => None,
    };
    div()
        .flex_1()
        .min_w(px(170.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(label(title))
        .child(shown)
        .children(under.map(|(text, ink, role)| {
            hint(text.clone(), ink)
                .id(selector)
                .role(role)
                .aria_label(text)
        }))
}

/// Fields side by side, one under the other when there is no room.
fn pair(cells: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_start()
        .gap_x(px(14.))
        .gap_y(px(16.))
        .children(cells)
}

/// One value out of several, listed under its button.
struct Choice {
    pop: Pop,
    id: &'static str,
    title: &'static str,
    value: String,
    /// The rows, each with whether it is the one chosen.
    items: Vec<(menu::Text, bool)>,
}

/// A choice with its name over it; `pick` gets the place of the row pressed.
fn choice(
    form: &Form,
    choice: Choice,
    pick: impl Fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>) + Copy + 'static,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Div {
    let Choice {
        pop,
        id,
        title,
        value,
        items,
    } = choice;
    let count = items.len();
    let at = items.iter().position(|(_, on)| *on).unwrap_or(0);
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| {
        this.open_form_menu(pop, (count, at), window, cx);
    };
    let button = kit::select(id, title, value, page, open, cx)
        .h(px(36.))
        .w_full()
        .font_weight(FontWeight::NORMAL);
    let menu = form.menu.is_open(pop).then(|| {
        let mut rows = Vec::with_capacity(count);
        for (at, (text, on)) in items.into_iter().enumerate() {
            let focus = form.menu.rows().get(at);
            let row = menu::item(format!("{id}-{at}"), focus, text, on, page);
            rows.push(row.on_click(cx.listener(move |this, _, window, cx| {
                this.close_form(window, cx);
                pick(this, at, window, cx);
                cx.notify();
            })));
        }
        let walk: menu::Step = |this, forward, window, cx| {
            if let Some(form) = &this.form {
                form.menu.step(forward, window, cx);
            }
        };
        let list = Scroller::new(format!("{id}-rows"), Role::Group, title, page.menu)
            .most(px(300.))
            .children(rows);
        let panel = menu::panel(title, 240., page, walk, cx).child(list);
        let close = cx.listener(|this, _: &MouseDownEvent, window, cx| {
            this.close_form(window, cx);
        });
        menu::place(panel, Side::Left, false, 4., window, close)
    });
    div()
        .flex_1()
        .min_w(px(170.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(label(title))
        .child(div().relative().child(button).children(menu))
}

/// The currency an amount is in, at the end of its field.
fn unit(currency: Option<Currency>) -> Option<SharedString> {
    currency.map(|currency| currency.to_string().into())
}

/// A quiet red button that takes something away; the caller adds its text or icon.
fn remove_button(
    id: impl Into<SharedString>,
    name: impl Into<SharedString>,
    page: &PageColors,
    press: impl kit::Press,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    kit::button(id, name, page, press, cx)
        .border_color(transparent_black())
        .bg(transparent_black())
        .text_color(page.bad_fg)
}
