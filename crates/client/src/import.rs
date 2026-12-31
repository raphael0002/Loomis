//! What an import of tasks says, the same on the desktop and on the phone: why a file cannot be
//! read, what is left out of it, and what came of it.
use std::path::Path;

use domain::{DomainError, EXPORT_ROWS_MAX, Export, ImportFormat};
use protocol::ImportDone;

use crate::{AuthError, insights::tasks_text};

/// The largest file read. An export of thousands of tasks is well under it.
const FILE_MAX: u64 = 5 * 1024 * 1024;
/// How many rows without a title are named.
const NAMED: usize = 5;

/// The file's text, or why it cannot be read.
pub fn read_export_file(path: &Path) -> Result<String, &'static str> {
    const UNREADABLE: &str = "This file could not be read. Choose another.";
    let size = std::fs::metadata(path).map_err(|_| UNREADABLE)?.len();
    if size > FILE_MAX {
        return Err("This file is over 5 MB. Split it and import the parts one by one.");
    }
    let bytes = std::fs::read(path).map_err(|_| UNREADABLE)?;
    String::from_utf8(bytes)
        .map_err(|_| "This is not a CSV text file. In a spreadsheet, save it as “CSV UTF-8”.")
}

/// Why an export holds nothing to import.
pub fn import_problem(format: ImportFormat, read: &Result<Export, DomainError>) -> Option<String> {
    match read {
        Err(DomainError::ExportTooLarge) => Some(format!(
            "This file has over {EXPORT_ROWS_MAX} rows. Split it and import the parts one by one."
        )),
        Err(_) => Some("This is not a complete CSV file: a quoted text never ends.".to_owned()),
        Ok(export) if export.issues.is_empty() => {
            let title = match format {
                ImportFormat::Jira => "Summary",
                ImportFormat::Linear | ImportFormat::Csv => "Title",
            };
            Some(format!(
                "No tasks found. The first row names the columns, and one has to be “{title}”."
            ))
        }
        Ok(_) => None,
    }
}

/// "Rows 3, 6 and 2 more have no title and will be left out."
pub fn rows_left_out(rows: &[usize]) -> String {
    let shown = &rows[..rows.len().min(NAMED)];
    let more = rows.len() - shown.len();
    let mut names: Vec<String> = shown.iter().map(ToString::to_string).collect();
    if more > 0 {
        names.push(format!("{more} more"));
    }
    match names.as_slice() {
        [] => String::new(),
        [one] => format!("Row {one} has no title and will be left out."),
        [first @ .., last] => format!(
            "Rows {} and {last} have no title and will be left out.",
            first.join(", ")
        ),
    }
}

/// What the import did.
pub fn import_outcome(done: ImportDone, project: &str) -> String {
    let kept = match done.kept {
        0 => return format!("Imported {} into {project}", tasks_text(done.made)),
        1 => "1 was already here".to_owned(),
        kept => format!("{kept} were already here"),
    };
    match (done.made, done.kept) {
        (0, 1) => "That task was already here, so nothing changed".to_owned(),
        (0, kept) => format!(
            "All {} were already here, so nothing changed",
            tasks_text(kept)
        ),
        (made, _) => format!("Imported {} into {project}; {kept}", tasks_text(made)),
    }
}

pub fn import_refusal(error: &AuthError, project: &str) -> String {
    match error {
        AuthError::Http(_) => "Loomis did not hear back from the server. Import the file again: \
                               no task is made twice."
            .to_owned(),
        AuthError::Server(401) => "Your session is being renewed. Try again.".to_owned(),
        AuthError::Server(400 | 403 | 404) => {
            format!("The server refused it. Check that you may still add tasks to {project}.")
        }
        other => format!("Nothing was imported: {other}."),
    }
}
