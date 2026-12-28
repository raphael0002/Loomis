//! What a project paid for: amount, category, day, note and whether the client pays it.
use domain::{
    Action, Day, EXPENSE_CATEGORY_MAX, EXPENSE_NOTE_MAX, ExpenseId, Money, ProjectId, parse_day,
    parse_spend, spent_on,
};
use gpui_kit::{AnyElement, Div, FontWeight, Role, SharedString, Window, div, prelude::*};
use protocol::{ExpenseRow, Op};
use uuid::Uuid;

use super::{
    super::super::{
        Workspace,
        confirm::{self, Question},
        planning::{field_date, today},
    },
    Form, Frame, Kind, Name, PICK_A_DAY, Wrong, field, fields, frame, hint, kit, label, pair,
    remove_button, typed_amount, unit,
};
use crate::{icons::Icon, scale::px, ui::tokens::PageColors};

/// As many earlier categories as fit in two lines.
const OFFERED: usize = 6;

pub(super) struct Expense {
    project: ProjectId,
    /// The one being changed.
    id: Option<ExpenseId>,
    billable: bool,
}

impl Expense {
    pub(super) fn may(&self, this: &Workspace) -> bool {
        this.may_on(self.project, Action::ManageCosts)
    }
}

impl Workspace {
    /// A new expense of `project`.
    pub(in crate::views) fn open_expense_form(
        &mut self,
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.expense_form_for(project, None, window, cx);
    }

    /// The expense `id`, to change.
    pub(in crate::views) fn open_expense(
        &mut self,
        id: ExpenseId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = self.engine.model().expense(id).cloned();
        if let Some(row) = row {
            self.expense_form_for(row.project, Some(&row), window, cx);
        }
    }

    fn expense_form_for(
        &mut self,
        project: ProjectId,
        row: Option<&ExpenseRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.may_on(project, Action::ManageCosts) {
            let why = "Only admins and project leads with finance access log expenses.";
            return self.show_toast(why, cx);
        }
        let currency = self.engine.model().currency();
        let amount = row
            .zip(currency)
            .map_or_else(String::new, |(row, currency)| {
                typed_amount(Money::new(row.amount_minor, currency))
            });
        let kind = Kind::Expense(Expense {
            project,
            id: row.map(|row| row.id),
            billable: row.is_some_and(|row| row.billable),
        });
        let names = [Name::Amount, Name::Category, Name::Day, Name::Note];
        let mut form = Form::new(kind, &names, window, cx);
        let day = field_date(row.map_or_else(today, |row| row.day));
        form.fill(Name::Amount, amount, window, cx);
        form.fill(Name::Day, day, window, cx);
        if let Some(row) = row {
            form.fill(Name::Category, row.category.clone(), window, cx);
            form.fill(Name::Note, row.note.clone(), window, cx);
        }
        self.show_form(form, Name::Amount, window, cx);
    }

    /// Takes the expense away, with Undo.
    pub(in crate::views) fn remove_expense(
        &mut self,
        id: ExpenseId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.engine.model().expense(id).map(|row| row.project) else {
            return;
        };
        let why = "Only admins and project leads with finance access remove expenses.";
        if !self.may_on(project, Action::ManageCosts) {
            return self.show_toast(why, cx);
        }
        let question = Question {
            title: "Remove this expense?".to_owned(),
            text: "It no longer counts in what the project has spent.".to_owned(),
            verb: "Remove",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            // The right may have gone while the question stood.
            if !this.may_on(project, Action::ManageCosts) {
                return this.show_toast(why, cx);
            }
            this.close_form(window, cx);
            if let Some(step) = this.edit(vec![put_away(id)], cx) {
                this.show_undo("Expense removed.", step, cx);
            }
            this.focus_budget(window, cx);
        };
        confirm::ask(question, yes, window, cx);
    }

    /// Sends the expense, or only what changed in it. True when the form is done.
    pub(super) fn save_expense(&mut self, cx: &mut Context<Self>) -> Result<bool, Wrong> {
        let Some(form) = &self.form else {
            return Ok(true);
        };
        let Kind::Expense(expense) = &form.kind else {
            return Ok(true);
        };
        let (project, id, billable) = (expense.project, expense.id, expense.billable);
        let text = |name| form.text(name, cx);
        let (mut category, mut note) = (text(Name::Category), text(Name::Note));
        let Some(currency) = self.engine.model().currency() else {
            return Ok(false);
        };
        let amount = parse_spend(&text(Name::Amount), currency);
        let day = parse_day(&text(Name::Day), today()).and_then(Day::checked);
        // One from before may be of a later day, and stays on it.
        let stood = id.and_then(|id| self.engine.model().expense(id).map(|row| row.day));
        let mut wrong = Wrong::new();
        if amount.is_err() {
            wrong.push((Name::Amount, "Type what it cost, like 125.50."));
        }
        if category.is_empty() {
            wrong.push((Name::Category, "Say what it was for, like Software."));
        } else if category.chars().count() > EXPENSE_CATEGORY_MAX {
            wrong.push((Name::Category, "Use 40 letters or fewer."));
        }
        if day.is_err() {
            wrong.push((Name::Day, PICK_A_DAY));
        } else if day.is_ok_and(|day| Some(day) != stood && !spent_on(day, today())) {
            wrong.push((Name::Day, "Pick today or an earlier day."));
        }
        if note.chars().count() > EXPENSE_NOTE_MAX {
            wrong.push((Name::Note, "Use 200 letters or fewer."));
        }
        let (true, Ok(mut amount), Ok(day)) = (wrong.is_empty(), amount, day) else {
            return Err(wrong);
        };
        let was = id.and_then(|id| self.engine.model().expense(id).cloned());
        if let Some(row) = &was {
            // What was left alone stays as others have made it since.
            if !form.typed(Name::Amount, cx) {
                amount = Money::new(row.amount_minor, currency);
            }
            if !form.typed(Name::Category, cx) {
                category.clone_from(&row.category);
            }
            if !form.typed(Name::Note, cx) {
                note.clone_from(&row.note);
            }
        }
        let same = was.as_ref().is_some_and(|row| {
            (row.amount_minor, row.day, row.billable) == (amount.minor(), day, billable)
                && (&row.category, &row.note) == (&category, &note)
        });
        if same {
            return Ok(true);
        }
        let said = format!("{} for {category}", amount.exact());
        let ops = match &was {
            Some(row) if row.day == day => vec![Op::UpdateExpense {
                id: row.id,
                amount_minor: (row.amount_minor != amount.minor()).then_some(amount.minor()),
                category: (row.category != category).then_some(category),
                note: (row.note != note).then_some(note),
                billable: (row.billable != billable).then_some(billable),
                archived: None,
            }],
            _ => {
                let add = Op::AddExpense {
                    id: ExpenseId::from_uuid(Uuid::now_v7()),
                    project,
                    day,
                    amount_minor: amount.minor(),
                    category,
                    note,
                    billable,
                };
                // An expense keeps its day for good, so another day is another expense.
                let old = was.as_ref().map(|row| put_away(row.id));
                old.into_iter().chain([add]).collect()
            }
        };
        let Some(step) = self.edit(ops, cx) else {
            return Ok(false);
        };
        let said = if was.is_some() {
            format!("Expense saved: {said}.")
        } else {
            format!("Expense added: {said}.")
        };
        self.show_undo(said, step, cx);
        Ok(true)
    }

    /// The categories used before, the most used first, that fit what is typed.
    fn offered_categories(&self, typed: &str) -> Vec<String> {
        let model = self.engine.model();
        let mut found: Vec<(usize, String)> = Vec::new();
        for project in model.projects() {
            for row in model.expenses(project.id) {
                match found.iter_mut().find(|(_, name)| *name == row.category) {
                    Some((count, _)) => *count += 1,
                    None => found.push((1, row.category.clone())),
                }
            }
        }
        found.sort_by(|(a, x), (b, y)| b.cmp(a).then_with(|| x.cmp(y)));
        let typed = typed.to_lowercase();
        // A category taken whole leaves the others on offer, to change one's mind.
        let whole = found.iter().any(|(_, name)| name.to_lowercase() == typed);
        found
            .into_iter()
            .map(|(_, name)| name)
            .filter(|name| whole || name.to_lowercase().contains(&typed))
            .take(OFFERED)
            .collect()
    }
}

fn put_away(id: ExpenseId) -> Op {
    Op::UpdateExpense {
        id,
        amount_minor: None,
        category: None,
        note: None,
        billable: None,
        archived: Some(true),
    }
}

/// The categories used before, each a press away.
fn offered(
    this: &Workspace,
    form: &Form,
    page: &PageColors,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let typed = form.text(Name::Category, cx);
    let names = this.offered_categories(&typed);
    if names.is_empty() {
        return None;
    }
    let mut chips = Vec::with_capacity(names.len());
    for (at, name) in names.into_iter().enumerate() {
        let on = name == typed;
        let label = SharedString::from(name.clone());
        let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            if let Some(form) = &mut this.form {
                form.put(Name::Category, name.clone(), window, cx);
                form.focus(Name::Day, window, cx);
            }
            cx.notify();
        };
        let id = format!("form-category-{at}");
        chips.push(
            kit::button(id, format!("Category {label}"), page, press, cx)
                .h(px(28.))
                .px(px(10.))
                .rounded_full()
                .text_size(px(12.5))
                .font_weight(FontWeight::NORMAL)
                .text_color(if on { page.info_fg } else { page.tx2 })
                .when(on, |chip| chip.bg(page.info_bg).border_color(page.info_bg))
                .child(label),
        );
    }
    Some(
        div().child(
            div()
                .id("form-categories")
                .role(Role::Group)
                .aria_label("Used before")
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(chips),
        ),
    )
}

pub(super) fn render(
    this: &Workspace,
    (form, expense): (&Form, &Expense),
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let (name, currency) = {
        let model = this.engine.model();
        let project = model.project(expense.project);
        (
            project.map_or_else(String::new, |project| project.name.clone()),
            model.currency(),
        )
    };
    let on = expense.billable;
    let flip = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        if let Some(form) = &mut this.form {
            form.changed = true;
            if let Kind::Expense(expense) = &mut form.kind {
                expense.billable = !expense.billable;
            }
        }
        cx.notify();
    };
    let billable = div()
        .flex()
        .items_center()
        .gap(px(14.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(label("Billable"))
                .child(hint(
                    "The client pays this back, so it counts as revenue.",
                    page.mu,
                )),
        )
        .child(kit::switch("form-billable", "Billable", on, page, flip, cx));
    let group = div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(pair([field(
            form,
            Name::Category,
            None,
            None,
            page,
            window,
            cx,
        )]))
        .children(offered(this, form, page, cx));
    let body = fields(page)
        .child(pair([
            field(form, Name::Amount, unit(currency), None, page, window, cx),
            field(form, Name::Day, None, None, page, window, cx),
        ]))
        .child(group)
        .child(pair([field(
            form,
            Name::Note,
            None,
            None,
            page,
            window,
            cx,
        )]))
        .child(billable);
    let remove = expense.id.map(|id| {
        let press = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
            this.remove_expense(id, window, cx);
        };
        remove_button("form-remove", "Remove expense", page, press, cx)
            .child("Remove")
            .into_any_element()
    });
    let (title, save) = if expense.id.is_none() {
        ("Add an expense", "Add expense")
    } else {
        ("Edit expense", "Save expense")
    };
    let about = Frame {
        id: "expense-form",
        title: title.to_owned(),
        line: format!("Something {name} paid for."),
        save,
    };
    frame(form, about, body, remove, page, window, cx)
}
