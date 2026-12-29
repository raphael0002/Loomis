//! What may be uploaded and how long the trash is kept, for the whole workspace.
use std::time::Duration;

use domain::{FileKind, FileRules, Quality};
use gpui_kit::{ClickEvent, Context, Div, Window, prelude::*};
use protocol::FileSettings;

use super::{
    super::{
        super::{
            Workspace,
            confirm::{self, Question},
            menu::{self, Side, Text},
        },
        Open, WALK, ask, kit, menu_rows, with_menu,
    },
    Pick, kind_name, room,
};
use crate::{icons::Icon, ui::tokens::PageColors};

const MB: i64 = 1024 * 1024;
const GB: i64 = 1024 * MB;

const QUALITIES: [(Quality, &str, &str); 3] = [
    (
        Quality::Balanced,
        "Balanced",
        "Small previews, good on any line",
    ),
    (
        Quality::High,
        "High",
        "Sharper previews, about twice the size",
    ),
    (
        Quality::Lossless,
        "Lossless",
        "Previews without any loss, the largest",
    ),
];
const LARGEST: [i64; 5] = [5 * MB, 10 * MB, 25 * MB, 50 * MB, 100 * MB];
const TRASH: [i32; 5] = [7, 14, 30, 60, 90];
const SPACE: [i64; 7] = [GB, 5 * GB, 10 * GB, 20 * GB, 50 * GB, 100 * GB, 500 * GB];

/// A row of a settings menu: its name, a line under it, whether it holds, and what it sets.
type Way = (String, Option<String>, bool, FileRules);

impl Workspace {
    fn set_file_rules(&mut self, rules: FileRules, cx: &mut Context<Self>) {
        let Some(settings) = self.storage().and_then(|storage| storage.rules.here_mut()) else {
            return;
        };
        settings.rules = rules.clone();
        self.ask_once(
            "Loomis could not save the settings for files.",
            async move |auth, token, workspace| {
                auth.change_file_rules(&token, workspace, &rules).await
            },
            |this, _: Option<()>, cx| {
                // Also after a refusal: what holds is what the server says.
                this.ask_file_rules(cx);
                this.ask_file_totals(Duration::ZERO, cx);
            },
            cx,
        )
        .detach();
        cx.notify();
    }
}

fn size(bytes: i64) -> String {
    let whole = u64::try_from(bytes).unwrap_or(0);
    room(whole).replace(".0 ", " ")
}

/// The ways of `known` with `now` among them when somebody set another.
fn with<T: Copy + Ord>(known: &[T], now: Option<T>) -> Vec<T> {
    let mut all = known.to_vec();
    all.extend(now.filter(|now| !known.contains(now)));
    all.sort_unstable();
    all
}

fn qualities(rules: &FileRules) -> Vec<Way> {
    let ways = QUALITIES.map(|(quality, name, line)| {
        let new = FileRules {
            quality,
            ..rules.clone()
        };
        let holds = quality == rules.quality;
        (name.to_owned(), Some(line.to_owned()), holds, new)
    });
    ways.to_vec()
}

fn largest(settings: &FileSettings) -> Vec<Way> {
    let rules = &settings.rules;
    let way = |max: Option<i64>, name: String| {
        let new = FileRules {
            max_bytes: max,
            ..rules.clone()
        };
        (name, None, max == rules.max_bytes, new)
    };
    let mut ways = vec![way(None, "As large as the server takes".to_owned())];
    let sizes = with(&LARGEST, rules.max_bytes).into_iter();
    ways.extend(sizes.map(|max| way(Some(max), size(max))));
    ways
}

fn days_text(days: i32) -> String {
    if days == 1 {
        "1 day".to_owned()
    } else {
        format!("{days} days")
    }
}

fn trash(rules: &FileRules) -> Vec<Way> {
    let days = with(&TRASH, Some(rules.trash_days)).into_iter();
    days.map(|days| {
        let new = FileRules {
            trash_days: days,
            ..rules.clone()
        };
        (days_text(days), None, days == rules.trash_days, new)
    })
    .collect()
}

fn space(rules: &FileRules) -> Vec<Way> {
    let way = |space: Option<i64>, name: String| {
        let new = FileRules {
            space_bytes: space,
            ..rules.clone()
        };
        (name, None, space == rules.space_bytes, new)
    };
    let mut ways = vec![way(None, "No limit".to_owned())];
    let sizes = with(&SPACE, rules.space_bytes).into_iter();
    ways.extend(sizes.map(|space| way(Some(space), size(space))));
    ways
}

/// Each kind switched on or off by its row; the last one allowed cannot be switched off.
fn allowed(rules: &FileRules) -> Vec<Way> {
    let holds = |kind: &FileKind| {
        rules
            .kinds
            .as_ref()
            .is_none_or(|kinds| kinds.contains(kind))
    };
    let ways = FileKind::ALL.into_iter().map(|kind| {
        let kinds: Vec<_> = (FileKind::ALL.into_iter())
            .filter(|other| holds(other) != (*other == kind))
            .collect();
        let new = FileRules {
            kinds: match kinds.len() {
                0 => rules.kinds.clone(),
                all if all == FileKind::ALL.len() => None,
                _ => Some(kinds),
            },
            ..rules.clone()
        };
        (kind_name(kind).to_owned(), None, holds(&kind), new)
    });
    ways.collect()
}

fn allowed_text(rules: &FileRules) -> String {
    match &rules.kinds {
        None => "Every kind".to_owned(),
        Some(kinds) if kinds.len() <= 2 => {
            let names: Vec<_> = kinds.iter().map(|&kind| kind_name(kind)).collect();
            names.join(", ")
        }
        Some(kinds) => format!("{} of {} kinds", kinds.len(), FileKind::ALL.len()),
    }
}

impl Workspace {
    /// Takes the rules, after a question when that erases files at the next clean-up.
    fn choose_file_rules(&mut self, new: FileRules, window: &mut Window, cx: &mut Context<Self>) {
        let now = self
            .people
            .as_ref()
            .and_then(|people| people.storage.rules.here());
        if now.is_none_or(|now| new.trash_days >= now.rules.trash_days) {
            return self.set_file_rules(new, cx);
        }
        let days = days_text(new.trash_days);
        let question = Question {
            title: format!("Keep deleted files for {days}?"),
            text: format!(
                "Files that were deleted more than {days} ago are erased for good, and nobody can \
                 bring them back."
            ),
            verb: "Shorten the time",
            icon: Icon::Trash,
        };
        let yes = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            this.set_file_rules(new, cx);
        };
        confirm::ask(question, yes, window, cx);
    }
}

/// `shown` in a button that opens `ways`.
fn choice(
    this: &Workspace,
    (pick, id, name): (Pick, &'static str, &'static str),
    (shown, ways): (String, Vec<Way>),
    (page, window): (&PageColors, &Window),
    cx: &mut Context<Workspace>,
) -> Div {
    let kind = Open::Files(pick);
    let at = ways.iter().position(|(_, _, holds, _)| *holds).unwrap_or(0);
    let count = ways.len();
    let open = move |this: &mut Workspace, window: &mut Window, cx: &mut Context<_>| {
        this.open_people_menu(kind, (count, at), window, cx);
    };
    let button = kit::select(id, name, shown, page, open, cx);
    with_menu(this, (kind, Side::Right), button, window, cx, |rows, cx| {
        let items = ways.into_iter().zip(rows).enumerate();
        let items = items.map(|(at, ((name, sub, holds, new), focus))| {
            let text = Text {
                name,
                sub,
                ..Text::default()
            };
            let pick = cx.listener(move |this, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                // Several kinds are often switched one after the other.
                if pick != Pick::Allowed {
                    this.close_people_popup(window, cx);
                }
                this.choose_file_rules(new.clone(), window, cx);
            });
            menu::item(format!("{id}-{at}"), Some(focus), text, holds, page).on_click(pick)
        });
        let items: Vec<_> = items.collect();
        menu::panel(name, 290., page, WALK, cx).child(menu_rows(id, name, items, page))
    })
}

pub(super) fn render(
    this: &Workspace,
    page: &PageColors,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let asked = &this.people.as_ref()?.storage.rules;
    let retry = |this: &mut Workspace, _: &mut Window, cx: &mut Context<_>| {
        this.ask_file_rules(cx);
    };
    let about = ("files-rules-waiting", "the settings");
    let title = "Settings for files";
    if let Some(waiting) = ask::waiting(asked, about, page, retry, cx) {
        return Some(kit::part(title, kit::card(page).child(waiting)));
    }
    let settings = asked.here()?.clone();
    let rules = &settings.rules;
    let at = (page, window);
    let quality = QUALITIES.iter().find(|(is, ..)| *is == rules.quality);
    let quality = quality.map_or(String::new(), |(_, name, _)| (*name).to_owned());
    let limit = rules
        .space_bytes
        .map_or_else(|| "No limit".to_owned(), size);
    let mut card = kit::card(page);
    if settings.copies {
        let pick = (Pick::Quality, "files-quality", "Quality of previews");
        card = card.child(
            kit::setting(
                "Quality of previews",
                "The file itself is always kept as it was uploaded.",
                true,
                page,
            )
            .child(choice(this, pick, (quality, qualities(rules)), at, cx)),
        );
    }
    let shown = size(settings.largest);
    let pick = (Pick::Largest, "files-max", "Largest file");
    let card = card
        .child(
            kit::setting(
                "Largest file",
                "Larger files are refused, with a word why.",
                !settings.copies,
                page,
            )
            .child(choice(this, pick, (shown, largest(&settings)), at, cx)),
        )
        .child(
            kit::setting(
                "Kinds that may be uploaded",
                "Programs never are, whatever is chosen here.",
                false,
                page,
            )
            .child(choice(
                this,
                (Pick::Allowed, "files-kinds", "Kinds that may be uploaded"),
                (allowed_text(rules), allowed(rules)),
                at,
                cx,
            )),
        )
        .child(
            kit::setting(
                "Deleted files stay in the trash",
                "After that they are erased for good.",
                false,
                page,
            )
            .child(choice(
                this,
                (Pick::Trash, "files-trash-days", "Days in the trash"),
                (days_text(rules.trash_days), trash(rules)),
                at,
                cx,
            )),
        )
        .child(
            kit::setting(
                "Room for all files",
                "When it is used up, nothing more can be uploaded.",
                false,
                page,
            )
            .child(choice(
                this,
                (Pick::Space, "files-space", "Room for all files"),
                (limit, space(rules)),
                at,
                cx,
            )),
        );
    Some(kit::part(title, card))
}

#[cfg(test)]
mod tests;
