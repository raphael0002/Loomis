//! Exports of a profitability report: CSV for spreadsheets, PDF for sending on. Pure functions
//! over plain rows, so they are tested without a window; `save` writes the files.
use std::{ffi::OsStr, fmt::Write as _, fs, io, path::Path};

use domain::{Currency, Day};

/// One project's line in the report, amounts in minor units.
pub(super) struct Line {
    pub(super) project: String,
    pub(super) minutes: i64,
    pub(super) cost: i64,
    pub(super) expenses: i64,
    pub(super) revenue: i64,
    pub(super) profit: i64,
    pub(super) margin: Option<i32>,
    pub(super) forecast_cost: i64,
    pub(super) forecast_revenue: i64,
}

/// An amount as a spreadsheet reads it: "1250.50" for USD, "1250" for JPY, no grouping.
pub(super) fn amount_text(minor: i64, currency: Currency) -> String {
    let exponent = currency.exponent();
    let scale = 10_u64.pow(exponent);
    let sign = if minor < 0 { "-" } else { "" };
    let magnitude = minor.unsigned_abs();
    if exponent == 0 {
        return format!("{sign}{magnitude}");
    }
    format!(
        "{sign}{}.{:0width$}",
        magnitude / scale,
        magnitude % scale,
        width = exponent as usize
    )
}

/// Hours as a decimal: 90 minutes is "1.50".
pub(super) fn hours_text(minutes: i64) -> String {
    format!("{}.{:02}", minutes / 60, (minutes % 60) * 100 / 60)
}

/// One field, quoted when it holds a comma, quote or newline; inner quotes double.
fn field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// The report as CSV: a header naming the currency, then one row per project.
pub(super) fn csv(lines: &[Line], currency: Currency) -> String {
    let mut out = format!(
        "project,hours,cost_{currency},expenses_{currency},revenue_{currency},\
         profit_{currency},margin_percent,forecast_cost_{currency},forecast_revenue_{currency}\r\n"
    );
    for line in lines {
        let amount = |minor: i64| amount_text(minor, currency);
        let margin = line.margin.map_or_else(String::new, |m| m.to_string());
        let row = [
            field(&line.project),
            hours_text(line.minutes),
            amount(line.cost),
            amount(line.expenses),
            amount(line.revenue),
            amount(line.profit),
            margin,
            amount(line.forecast_cost),
            amount(line.forecast_revenue),
        ];
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out
}

/// The Insights measures as CSV: one row per week, by its first day, in tasks and days.
pub(super) fn insights_csv(rows: &[[String; 4]]) -> String {
    let mut out = "week_of,tasks_finished,days_to_finish_median,tasks_in_progress\r\n".to_owned();
    for row in rows {
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out
}

/// Time per project as CSV: project, hours, and how much of its budget is used, if it has one.
pub(super) fn time_csv(rows: &[(String, i64, Option<u32>)]) -> String {
    let mut out = "project,hours,budget_used_percent\r\n".to_owned();
    for (project, minutes, used) in rows {
        let used = used.map_or_else(String::new, |used| used.to_string());
        let _ = write!(
            out,
            "{},{},{used}\r\n",
            field(project),
            hours_text(*minutes)
        );
    }
    out
}

/// Escapes a string for a PDF literal: `\`, `(` and `)`.
fn pdf_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(c);
            }
            // The base font is WinAnsi; keep to what it draws.
            c if c.is_ascii() => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

/// A one-page PDF of the report: a title, the date, a column header and one line per project.
pub(super) fn pdf(title: &str, on: Day, lines: &[Line], currency: Currency) -> Vec<u8> {
    let amount = |minor: i64| amount_text(minor, currency);
    let mut texts = vec![
        title.to_owned(),
        format!("{on} · amounts in {currency}"),
        String::new(),
        format!(
            "{:<28} {:>8} {:>12} {:>12} {:>12} {:>12} {:>8}",
            "Project", "Hours", "Cost", "Revenue", "Profit", "Forecast", "Margin"
        ),
    ];
    for line in lines {
        let margin = line
            .margin
            .map_or_else(|| "-".to_owned(), |m| format!("{m}%"));
        texts.push(format!(
            "{:<28} {:>8} {:>12} {:>12} {:>12} {:>12} {:>8}",
            truncate(&line.project, 28),
            hours_text(line.minutes),
            amount(line.cost + line.expenses),
            amount(line.revenue),
            amount(line.profit),
            amount(line.forecast_cost),
            margin
        ));
    }
    if lines.is_empty() {
        texts.push("No projects yet.".to_owned());
    }
    let mut content = String::from("BT\n/F1 9 Tf\n13 TL\n50 790 Td\n");
    for text in &texts {
        let _ = write!(content, "({}) Tj\nT*\n", pdf_escape(text));
    }
    content.push_str("ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] \
         /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>"
            .to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        let _ = write!(out, "{} 0 obj\n{object}\nendobj\n", at + 1);
    }
    let xref = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        let _ = writeln!(out, "{offset:010} 00000 n ");
    }
    let _ = write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    );
    out.into_bytes()
}

/// Writes `files`, each an ending and its bytes, to `folder` under one name: `stem`, or
/// "stem (2)" and so on while a file has it, so an earlier export is never written over. All of
/// them or none; returns their names, such as "stem.csv and stem.pdf".
pub(super) fn save(folder: &Path, stem: &str, files: &[(&str, Vec<u8>)]) -> io::Result<String> {
    fs::create_dir_all(folder)?;
    let mut name = stem.to_owned();
    let mut copy = 1;
    while files
        .iter()
        .any(|(ending, _)| folder.join(format!("{name}.{ending}")).exists())
    {
        copy += 1;
        name = format!("{stem} ({copy})");
    }
    let names: Vec<String> = files
        .iter()
        .map(|(ending, _)| format!("{name}.{ending}"))
        .collect();
    let mut made = Vec::new();
    for (name, (_, bytes)) in names.iter().zip(files) {
        let path = folder.join(name);
        let written = fs::File::create_new(&path).and_then(|mut file| {
            made.push(path);
            io::Write::write_all(&mut file, bytes)
        });
        if let Err(error) = written {
            for path in &made {
                // The reason to show is why it could not be written.
                let _ = fs::remove_file(path);
            }
            return Err(error);
        }
    }
    Ok(names.join(" and "))
}

/// Writes `files` where the person chose. The one with `chosen`'s ending is `chosen` itself,
/// replacing what is there, as the dialog has asked them. The others were not asked about, so they
/// are never written over (`save`).
pub(super) fn save_as(chosen: &Path, files: &[(&str, Vec<u8>)]) -> io::Result<String> {
    let folder = chosen.parent().unwrap_or(Path::new(""));
    let text = |part: Option<&OsStr>| {
        part.map_or_else(String::new, |part| part.to_string_lossy().into_owned())
    };
    let name = text(chosen.file_name());
    let ending = text(chosen.extension());
    let (asked, others): (Vec<_>, Vec<_>) = files
        .iter()
        .cloned()
        .partition(|file| file.0.eq_ignore_ascii_case(&ending));
    let Some((_, bytes)) = asked.first() else {
        return save(folder, &name, files);
    };
    fs::write(chosen, bytes)?;
    if others.is_empty() {
        return Ok(name);
    }
    let others = save(folder, &text(chosen.file_stem()), &others).map_err(|error| {
        let text = format!("{name} was written, but not the rest: {error}");
        io::Error::new(error.kind(), text)
    })?;
    Ok(format!("{name} and {others}"))
}

/// `text` cut to `width` characters, two dots when it was longer.
fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(width.saturating_sub(2)).collect();
    cut.push_str("..");
    cut
}

#[cfg(test)]
mod tests;
