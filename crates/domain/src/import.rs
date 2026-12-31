//! Reading issue exports from Jira, Linear and spreadsheets: a small CSV reader and the
//! column mapping each format needs; and writing a cell of one. No I/O, so an export is tested
//! as text.
use std::{iter::Peekable, str::Chars, sync::Arc};

use crate::{
    DomainError, ESTIMATE_MAX, LABEL_NAME_MAX, LABELS_PER_ISSUE_MAX, Priority, StatusCategory,
    TITLE_MAX,
};

/// Whose export is being read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFormat {
    Jira,
    Linear,
    /// A plain spreadsheet: title, and whatever of the optional columns it has.
    Csv,
}

impl ImportFormat {
    pub const ALL: [Self; 3] = [Self::Jira, Self::Linear, Self::Csv];

    /// What the API and the table of imported keys call it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Jira => "jira",
            Self::Linear => "linear",
            Self::Csv => "csv",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.name() == name)
    }
}

/// Most rows one export may have. More are split over several files: a row that is already there is
/// not made twice.
pub const EXPORT_ROWS_MAX: usize = 10_000;
const COLUMNS_MAX: usize = 1_000;

/// One CSV row, to be read by the header's names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    /// Which row of a spreadsheet it is; the header is row 1.
    row: usize,
    /// The same one for every row: a long header times many rows would fill the memory.
    header: Arc<[String]>,
    values: Vec<String>,
}

impl Record {
    /// A column's value, by its header, ignoring case and surrounding space.
    pub fn get(&self, name: &str) -> Option<&str> {
        let name = name.trim();
        (self.header.iter().zip(&self.values))
            .find(|(key, _)| key.trim().eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// The rows of a CSV text with the line each starts on, read as they are asked for. Fields past
/// the most columns are left out.
struct Rows<'a> {
    chars: Peekable<Chars<'a>>,
    comma: char,
    at: usize,
    /// Within quotes: after the last row, whether the text was cut off.
    quoted: bool,
}

impl<'a> Rows<'a> {
    fn new(text: &'a str, comma: char) -> Self {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        Self {
            chars: text.chars().peekable(),
            comma,
            at: 1,
            quoted: false,
        }
    }
}

impl Iterator for Rows<'_> {
    type Item = (usize, Vec<String>);

    fn next(&mut self) -> Option<Self::Item> {
        let mut row: Vec<String> = Vec::new();
        let mut field = String::new();
        let mut seen = false;
        while let Some(c) = self.chars.next() {
            match c {
                '"' if self.quoted && self.chars.peek() == Some(&'"') => {
                    field.push('"');
                    self.chars.next();
                }
                '"' => {
                    self.quoted = !self.quoted;
                    seen = true;
                }
                c if c == self.comma && !self.quoted => {
                    let field = std::mem::take(&mut field);
                    if row.len() <= COLUMNS_MAX {
                        row.push(field);
                    }
                    seen = true;
                }
                '\r' | '\n' if !self.quoted => {
                    if c == '\r' && self.chars.peek() == Some(&'\n') {
                        self.chars.next();
                    }
                    let at = self.at;
                    self.at += 1;
                    if seen {
                        row.push(field);
                        return Some((at, row));
                    }
                }
                c => {
                    field.push(c);
                    seen = true;
                }
            }
        }
        seen.then(|| {
            row.push(field);
            (self.at, row)
        })
    }
}

/// The rows of a CSV text, to look at: what it separates its fields by is taken from its first
/// line, and a text cut off anywhere is read as far as it goes.
pub fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let first = text.lines().next().unwrap_or_default();
    let count = |comma: &char| first.matches(*comma).count();
    // The last of equals wins: the comma, when nothing else is clear.
    let comma = [';', '\t', ',']
        .into_iter()
        .max_by_key(count)
        .unwrap_or(',');
    Rows::new(text, comma).map(|(_, row)| row).collect()
}

/// The records of an export, read as they are asked for.
struct Records<'a> {
    rows: Rows<'a>,
    header: Arc<[String]>,
    read: usize,
}

fn records(text: &str) -> Result<Records<'_>, DomainError> {
    let mut rows = Rows::new(text, ',');
    let header: Arc<[String]> = rows.next().map_or_else(Arc::default, |(_, row)| row.into());
    if header.len() > COLUMNS_MAX {
        return Err(DomainError::ExportTooLarge);
    }
    Ok(Records {
        rows,
        header,
        read: 0,
    })
}

impl Iterator for Records<'_> {
    type Item = Result<Record, DomainError>;

    fn next(&mut self) -> Option<Self::Item> {
        let next = self.rows.next();
        if self.rows.quoted {
            return Some(Err(DomainError::InvalidExport));
        }
        let (row, values) = next?;
        self.read += 1;
        Some(if self.read > EXPORT_ROWS_MAX {
            Err(DomainError::ExportTooLarge)
        } else {
            Ok(Record {
                row,
                header: Arc::clone(&self.header),
                values,
            })
        })
    }
}

/// A CSV text as records: the first row names the columns, quoted fields may hold commas,
/// doubled quotes and newlines, and a byte-order mark is skipped.
pub fn parse_records(text: &str) -> Result<Vec<Record>, DomainError> {
    records(text)?.collect()
}

/// One issue from an export, before it is made in a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedIssue {
    /// The source's key: the same row imports once however often the file is read.
    pub external: String,
    pub title: String,
    pub description_md: String,
    pub status: String,
    pub priority: Priority,
    /// As the export gives it: an email, or a name.
    pub assignee: Option<String>,
    pub labels: Vec<String>,
    pub estimate: Option<u16>,
}

/// A column's value: the first of `names` that is there and not blank.
fn first<'a>(record: &'a Record, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|name| record.get(name))
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// An export as read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Export {
    pub issues: Vec<ImportedIssue>,
    /// The spreadsheet rows left out, as they have no title.
    pub untitled: Vec<usize>,
}

/// Reads an export of `format`. A row with no key of its own takes its title as the key, so the
/// same file still imports once.
pub fn read_export(format: ImportFormat, text: &str) -> Result<Export, DomainError> {
    let mut export = Export::default();
    for record in records(text)? {
        let record = record?;
        match imported(format, &record) {
            Some(issue) => export.issues.push(issue),
            None => export.untitled.push(record.row),
        }
    }
    Ok(export)
}

/// The issues in an export of `format`, without the rows that have no title.
pub fn import(format: ImportFormat, text: &str) -> Result<Vec<ImportedIssue>, DomainError> {
    read_export(format, text).map(|export| export.issues)
}

/// Whose export `text` looks like, by the columns only that tracker has.
pub fn import_format(text: &str) -> Result<ImportFormat, DomainError> {
    let (mut jira, mut linear) = (false, false);
    for record in records(text)? {
        let record = record?;
        let has = |names: &[&str]| names.iter().all(|name| record.get(name).is_some());
        jira |= has(&["Issue key", "Summary"]);
        linear |= has(&["ID", "Team", "Title"]);
    }
    Ok(match (jira, linear) {
        (true, _) => ImportFormat::Jira,
        (false, true) => ImportFormat::Linear,
        (false, false) => ImportFormat::Csv,
    })
}

/// The columns each field is read from, first match wins.
struct Columns {
    key: &'static [&'static str],
    title: &'static [&'static str],
    description: &'static [&'static str],
    status: &'static [&'static str],
    priority: &'static [&'static str],
    assignee: &'static [&'static str],
    labels: &'static [&'static str],
    points: &'static [&'static str],
}

fn columns(format: ImportFormat) -> Columns {
    match format {
        ImportFormat::Jira => Columns {
            key: &["Issue key"],
            title: &["Summary"],
            description: &["Description"],
            status: &["Status"],
            priority: &["Priority"],
            assignee: &["Assignee Email", "Assignee"],
            labels: &["Labels"],
            points: &["Story Points", "Custom field (Story Points)"],
        },
        ImportFormat::Linear => Columns {
            key: &["ID"],
            title: &["Title"],
            description: &["Description"],
            status: &["Status"],
            priority: &["Priority"],
            assignee: &["Assignee"],
            labels: &["Labels"],
            points: &["Estimate"],
        },
        ImportFormat::Csv => Columns {
            key: &["key", "id"],
            title: &["title", "summary", "name"],
            description: &["description", "body"],
            status: &["status", "state"],
            priority: &["priority"],
            assignee: &["assignee", "owner", "email"],
            labels: &["labels", "tags"],
            points: &["estimate", "points", "story points"],
        },
    }
}

fn imported(format: ImportFormat, record: &Record) -> Option<ImportedIssue> {
    let columns = columns(format);
    let title = first(record, columns.title)?;
    let external = first(record, columns.key).unwrap_or(title).to_owned();
    let labels = first(record, columns.labels).map_or_else(Vec::new, |text| {
        text.split(',')
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .take(LABELS_PER_ISSUE_MAX)
            .map(|label| label.chars().take(LABEL_NAME_MAX).collect())
            .collect()
    });
    Some(ImportedIssue {
        external,
        title: title.chars().take(TITLE_MAX).collect(),
        description_md: first(record, columns.description)
            .unwrap_or_default()
            .to_owned(),
        status: first(record, columns.status).unwrap_or_default().to_owned(),
        priority: import_priority(first(record, columns.priority).unwrap_or_default()),
        assignee: first(record, columns.assignee).map(str::to_owned),
        labels,
        estimate: first(record, columns.points)
            .and_then(|text| text.split('.').next())
            .and_then(|whole| whole.trim().parse::<u16>().ok())
            .filter(|points| *points <= ESTIMATE_MAX),
    })
}
/// The category a source status belongs to, by its words; anything unknown is Todo.
pub fn status_category(status: &str) -> StatusCategory {
    let text = status.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if has(&["cancel", "won't", "wont", "duplicate", "declined"]) {
        StatusCategory::Canceled
    } else if has(&[
        "done", "closed", "resolved", "complete", "merged", "shipped",
    ]) {
        StatusCategory::Done
    } else if has(&["progress", "review", "doing", "started", "active", "dev"]) {
        StatusCategory::InProgress
    } else if has(&["backlog", "icebox", "later", "triage"]) {
        StatusCategory::Backlog
    } else {
        StatusCategory::Todo
    }
}

/// Which of a project's `columns`, in their order, a task with `status` lands in: the first of the
/// same category, else the first of all.
pub fn landing_state<'a, T>(
    status: &str,
    columns: &'a [T],
    category: impl Fn(&T) -> Option<StatusCategory>,
) -> Option<&'a T> {
    let wanted = Some(status_category(status));
    let found = columns.iter().find(|column| category(column) == wanted);
    found.or_else(|| columns.first())
}

/// A source priority by its name, or number (Jira P0…P4, Linear 1…4); unknown is None.
pub fn import_priority(text: &str) -> Priority {
    match text.trim().to_ascii_lowercase().as_str() {
        "highest" | "urgent" | "critical" | "blocker" | "p0" | "0" | "1" | "p1" => Priority::Urgent,
        "high" | "p2" | "2" => Priority::High,
        "medium" | "normal" | "3" | "p3" => Priority::Medium,
        "low" | "4" | "p4" => Priority::Low,
        _ => Priority::None,
    }
}

/// `text` as one CSV cell. A spreadsheet runs a cell that starts like a formula, so such a cell
/// gets a leading `'`, which makes it text; and so does a formula after a sign that some
/// spreadsheets begin a new cell at. Line breaks inside the text stay as they are.
pub fn csv_cell(text: &str) -> String {
    let mut cell = String::with_capacity(text.len() + 2);
    cell.push('"');
    let mut begins = true;
    for letter in text.chars() {
        let splits = matches!(letter, '\t' | '\r' | '\n');
        let first = cell.len() == 1;
        if (first && splits) || (begins && matches!(letter, '=' | '+' | '-' | '@')) {
            cell.push('\'');
        }
        if letter == '"' {
            cell.push('"');
        }
        cell.push(letter);
        begins = splits || letter == ';' || (begins && matches!(letter, ' ' | '"'));
    }
    cell.push('"');
    cell
}

#[cfg(test)]
mod tests;
