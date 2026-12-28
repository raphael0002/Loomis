//! Reading issue exports from Jira, Linear and spreadsheets: a small CSV reader and the
//! column mapping each format needs; and writing a cell of one. No I/O, so an export is tested
//! as text.
use crate::{DomainError, ESTIMATE_MAX, LABEL_NAME_MAX, Priority, StatusCategory, TITLE_MAX};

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

/// One CSV row, header names paired with their values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    /// Which row of a spreadsheet it is; the header is row 1.
    row: usize,
    fields: Vec<(String, String)>,
}

impl Record {
    /// A column's value, by its header, ignoring case and surrounding space.
    pub fn get(&self, name: &str) -> Option<&str> {
        let name = name.trim();
        self.fields
            .iter()
            .find(|(key, _)| key.trim().eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// The rows of a CSV text with the line each starts on, and whether it ended within quotes.
fn read_rows(text: &str, comma: char) -> (Vec<(usize, Vec<String>)>, bool) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows: Vec<(usize, Vec<String>)> = Vec::new();
    let mut at = 1;
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut seen = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            '"' => {
                quoted = !quoted;
                seen = true;
            }
            c if c == comma && !quoted => {
                row.push(std::mem::take(&mut field));
                seen = true;
            }
            '\r' | '\n' if !quoted => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                if seen || !field.is_empty() || !row.is_empty() {
                    row.push(std::mem::take(&mut field));
                    rows.push((at, std::mem::take(&mut row)));
                    seen = false;
                }
                at += 1;
            }
            c => {
                field.push(c);
                seen = true;
            }
        }
    }
    if seen || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push((at, row));
    }
    (rows, quoted)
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
    let (rows, _) = read_rows(text, comma);
    rows.into_iter().map(|(_, row)| row).collect()
}

/// A CSV text as records: the first row names the columns, quoted fields may hold commas,
/// doubled quotes and newlines, and a byte-order mark is skipped.
pub fn parse_records(text: &str) -> Result<Vec<Record>, DomainError> {
    let (rows, open) = read_rows(text, ',');
    if open {
        return Err(DomainError::InvalidExport);
    }
    let mut rows = rows.into_iter();
    let Some((_, header)) = rows.next() else {
        return Ok(Vec::new());
    };
    Ok(rows
        .map(|(row, values)| Record {
            row,
            fields: header.iter().cloned().zip(values).collect(),
        })
        .collect())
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
    for record in parse_records(text)? {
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
    let records = parse_records(text)?;
    let has = |names: &[&str]| {
        let mut records = records.iter();
        records.any(|record| names.iter().all(|name| record.get(name).is_some()))
    };
    Ok(if has(&["Issue key", "Summary"]) {
        ImportFormat::Jira
    } else if has(&["ID", "Team", "Title"]) {
        ImportFormat::Linear
    } else {
        ImportFormat::Csv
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
/// gets a leading `'`, which makes it text.
pub fn csv_cell(text: &str) -> String {
    let guard = if text.starts_with(['=', '+', '-', '@', '\t', '\r', '\n']) {
        "'"
    } else {
        ""
    };
    format!("\"{guard}{}\"", text.replace('"', "\"\""))
}

#[cfg(test)]
mod tests;
