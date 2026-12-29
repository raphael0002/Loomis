//! What a workspace keeps, and the rules for it, put into words.
use domain::{Day, FileKind, FileRules, MembershipStatus, Quality};
use protocol::{FileEntry, FileSettings, FileShare, FileTotals, ListedFiles};

use super::{View, project_ref};
use crate::message::{
    Month, Part, Person, RuleChoice, Storage, StorageRules, StoredFile, StoredFiles, Sum,
};

/// How many projects and people are named.
const TOP: usize = 6;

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

impl View<'_> {
    pub(crate) fn storage(&self, totals: &FileTotals) -> Storage {
        let kinds = totals.kinds.iter().map(|&(kind, share)| Part {
            kind: Some(kind),
            ..part(kind_name(kind).to_owned(), share, most(&totals.kinds))
        });
        let projects = totals.projects.iter().filter_map(|&(id, share)| {
            Some(Part {
                project: Some(id),
                ..part(
                    self.model.project(id)?.name.clone(),
                    share,
                    most(&totals.projects),
                )
            })
        });
        let people = totals.people.iter().map(|&(id, share)| {
            let member = self.model.member(id);
            let name = member.map_or("Former member", |member| &member.name);
            Part {
                person: Some(id),
                ..part(name.to_owned(), share, most(&totals.people))
            }
        });
        Storage {
            used: room(totals.space),
            limit: totals.limit.map(room),
            percent: totals.limit.map(|limit| percent(totals.space, limit)),
            warning: totals
                .limit
                .and_then(|limit| warning(totals.space, limit))
                .map(str::to_owned),
            files: sum(totals.files),
            trash: sum(totals.trash),
            hidden: (totals.hidden.files > 0).then(|| sum(totals.hidden)),
            kinds: kinds.collect(),
            projects: projects.take(TOP).collect(),
            people: people.take(TOP).collect(),
            months: last_months(&totals.months, self.today),
            health: health(totals),
        }
    }

    /// Those who left come last: their files are still there.
    fn uploaders(&self) -> Vec<Person> {
        let mut members: Vec<_> = self.model.members().collect();
        members.sort_by_key(|one| (one.status != MembershipStatus::Active, &one.name, one.user));
        let users = members.into_iter().map(|one| one.user);
        users.filter_map(|user| self.person(user)).collect()
    }

    pub(crate) fn stored_files(&self, listed: ListedFiles) -> StoredFiles {
        // What was moved since the server listed it is on another list by now.
        let stays = |entry: &FileEntry| {
            let row = self.model.attachment(entry.id);
            row.is_none_or(|row| self.model.file_trashed(row) == entry.archived_ms.is_some())
        };
        let files = listed.files.into_iter().filter(stays);
        // One that is in the trash with its folder comes back, or is erased, only with it.
        let with_folder = |entry: &FileEntry| {
            let row = self.model.attachment(entry.id);
            entry.archived_ms.is_some() && row.is_some_and(|row| !row.archived)
        };
        let files = files.map(|entry| StoredFile {
            file: self.listed_file(&entry),
            place: self.file_place(&entry),
            task: entry.issue,
            project: entry.project,
            channel: entry.channel,
            message: entry.message,
            archived_ms: entry.archived_ms,
            alone: entry.project.is_some() && !with_folder(&entry),
        });
        StoredFiles {
            files: files.collect(),
            more: listed.more,
            everyone: self.uploaders(),
            everywhere: self.live().into_iter().map(project_ref).collect(),
        }
    }
}

fn sum(share: FileShare) -> Sum {
    Sum {
        files: share.files,
        room: room(share.bytes),
    }
}

fn most<T>(shares: &[(T, FileShare)]) -> u64 {
    let bytes = shares.iter().map(|(_, share)| share.bytes);
    bytes.max().unwrap_or(0)
}

/// `most` is what the largest of its kind takes.
fn part(name: String, share: FileShare, most: u64) -> Part {
    Part {
        name,
        sum: sum(share),
        percent: percent(share.bytes, most),
        kind: None,
        project: None,
        person: None,
    }
}

fn percent(of: u64, whole: u64) -> u8 {
    let percent = of.min(whole).saturating_mul(100).checked_div(whole);
    percent.map_or(0, |percent| u8::try_from(percent).unwrap_or(100))
}

fn warning(used: u64, limit: u64) -> Option<&'static str> {
    if used >= limit {
        return Some(
            "There is no room left: nothing more can be uploaded. Empty the trash, erase large \
             files, or raise the limit below.",
        );
    }
    match percent(used, limit) {
        95.. => Some("Almost no room is left. Soon nothing more can be uploaded."),
        80.. => Some("More than 80 % of the room is used."),
        _ => None,
    }
}

/// The last twelve months, whatever months had files.
fn last_months(months: &[(String, u64)], today: Day) -> Vec<Month> {
    let (year, month, _) = today.ymd();
    let last = year * 12 + i32::try_from(month).unwrap_or(1) - 1;
    let all = (last - 11..=last).map(|at| {
        let (year, month) = (at.div_euclid(12), at.rem_euclid(12) + 1);
        let name = format!("{year:04}-{month:02}");
        let bytes = months.iter().find(|(month, _)| *month == name);
        (year, month, bytes.map_or(0, |&(_, bytes)| bytes))
    });
    let all: Vec<_> = all.collect();
    let most = all.iter().map(|&(.., bytes)| bytes).max().unwrap_or(0);
    all.into_iter()
        .map(|(year, month, bytes)| Month {
            year,
            month: month.unsigned_abs(),
            room: room(bytes),
            percent: percent(bytes, most),
        })
        .collect()
}

fn health(totals: &FileTotals) -> Vec<String> {
    let mut lines = Vec::new();
    if totals.waiting > 0 {
        let files = files_text(totals.waiting);
        lines.push(format!("Previews of {files} are being made."));
    }
    if totals.failed > 0 {
        let files = files_text(totals.failed);
        lines.push(format!(
            "No preview could be made of {files}; they open and download as usual."
        ));
    }
    if totals.unmoved > 0 {
        let files = files_text(totals.unmoved);
        lines.push(format!(
            "{files} still to move from the database to the files folder."
        ));
    }
    lines
}

fn files_text(files: u32) -> String {
    match files {
        1 => "1 file".to_owned(),
        _ => format!("{files} files"),
    }
}

/// "840 KB", "3.1 MB", "4.2 GB".
fn room(bytes: u64) -> String {
    for (unit, name) in [(1 << 30, "GB"), (1 << 20, "MB")] {
        if bytes >= unit {
            let tenths = (bytes.saturating_mul(10) + unit / 2) / unit;
            return match tenths {
                0..1000 => format!("{}.{} {name}", tenths / 10, tenths % 10),
                _ => format!("{} {name}", tenths / 10),
            };
        }
    }
    match bytes {
        0..1024 => format!("{bytes} B"),
        _ => format!("{} KB", bytes.div_ceil(1024)),
    }
}

/// The same without a ".0", for a size somebody chose.
fn size(bytes: i64) -> String {
    room(u64::try_from(bytes).unwrap_or(0)).replace(".0 ", " ")
}

const fn kind_name(kind: FileKind) -> &'static str {
    match kind {
        FileKind::Picture => "Pictures",
        FileKind::Pdf => "PDF",
        FileKind::Text => "Text and code",
        FileKind::Word => "Word",
        FileKind::Excel => "Excel",
        FileKind::PowerPoint => "PowerPoint",
        FileKind::Video => "Videos",
        FileKind::Sound => "Sounds",
        FileKind::Other => "Other",
    }
}

pub(crate) fn storage_rules(settings: &FileSettings) -> StorageRules {
    let rules = &settings.rules;
    let choice = |name: String, new: FileRules| RuleChoice {
        name,
        detail: None,
        on: new == *rules,
        rules: new,
    };
    let quality = QUALITIES.map(|(quality, name, detail)| RuleChoice {
        detail: Some(detail.to_owned()),
        ..choice(
            name.to_owned(),
            FileRules {
                quality,
                ..rules.clone()
            },
        )
    });
    let largest = |max_bytes: Option<i64>| FileRules {
        max_bytes,
        ..rules.clone()
    };
    let space = |space_bytes: Option<i64>| FileRules {
        space_bytes,
        ..rules.clone()
    };
    let trash = with(&TRASH, Some(rules.trash_days))
        .into_iter()
        .map(|days| {
            let name = match days {
                1 => "1 day".to_owned(),
                _ => format!("{days} days"),
            };
            let trash_days = days;
            choice(
                name,
                FileRules {
                    trash_days,
                    ..rules.clone()
                },
            )
        });
    let sizes = with(&LARGEST, rules.max_bytes).into_iter();
    let sizes = sizes.map(|max| choice(size(max), largest(Some(max))));
    let spaces = with(&SPACE, rules.space_bytes).into_iter();
    let spaces = spaces.map(|limit| choice(size(limit), space(Some(limit))));
    let any_size = choice("As large as the server takes".to_owned(), largest(None));
    let no_limit = choice("No limit".to_owned(), space(None));
    let kinds = kinds(rules);
    let on: Vec<_> = kinds.iter().filter(|kind| kind.on).collect();
    StorageRules {
        quality: settings.copies.then(|| quality.to_vec()),
        largest: std::iter::once(any_size).chain(sizes).collect(),
        trash: trash.collect(),
        space: std::iter::once(no_limit).chain(spaces).collect(),
        largest_now: size(settings.largest),
        kinds_now: match on.as_slice() {
            all if all.len() == kinds.len() => "Every kind".to_owned(),
            [one] => one.name.clone(),
            [one, two] => format!("{}, {}", one.name, two.name),
            some => format!("{} of {} kinds", some.len(), kinds.len()),
        },
        kinds,
    }
}

/// The sizes or days people choose from, with `now` among them when somebody set another.
fn with<T: Copy + Ord>(known: &[T], now: Option<T>) -> Vec<T> {
    let mut all = known.to_vec();
    all.extend(now.filter(|now| !known.contains(now)));
    all.sort_unstable();
    all
}

/// Each kind switched on or off by itself; the last one allowed stays.
fn kinds(rules: &FileRules) -> Vec<RuleChoice> {
    let on = |kind: &FileKind| match &rules.kinds {
        None => true,
        Some(kinds) => kinds.contains(kind),
    };
    let all = FileKind::ALL.into_iter().map(|kind| {
        let turned = FileKind::ALL.into_iter();
        let turned: Vec<_> = turned
            .filter(|other| on(other) != (*other == kind))
            .collect();
        RuleChoice {
            name: kind_name(kind).to_owned(),
            detail: None,
            on: on(&kind),
            rules: FileRules {
                kinds: match turned.len() {
                    0 => rules.kinds.clone(),
                    all if all == FileKind::ALL.len() => None,
                    _ => Some(turned),
                },
                ..rules.clone()
            },
        }
    });
    all.collect()
}

#[cfg(test)]
mod tests;
