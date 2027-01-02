use super::*;

#[test]
fn records_pair_headers_and_values_through_quotes_and_line_ends() {
    let text = "\u{feff}Key,Summary,Note\r\nWEB-1,\"Fix, login\",\"says \"\"hi\"\"\r\nthen leaves\"\r\nWEB-2,Plain,\r\n";
    let records = parse_records(text).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[0].get("key"), Some("WEB-1"));
    assert_eq!(records[0].get(" SUMMARY "), Some("Fix, login"));
    assert_eq!(records[0].get("note"), Some("says \"hi\"\r\nthen leaves"));
    assert_eq!(records[1].get("Note"), Some(""));
}

#[test]
fn an_empty_export_has_no_records() {
    assert_eq!(parse_records(""), Ok(Vec::new()));
    assert_eq!(parse_records("\r\n"), Ok(Vec::new()));
}

#[test]
fn an_unclosed_quote_is_refused() {
    assert_eq!(
        parse_records("a,b\n\"open,2"),
        Err(DomainError::InvalidExport)
    );
}

#[test]
fn jira_columns_map_to_an_issue() {
    let text = "Issue key,Summary,Issue Type,Status,Priority,Assignee Email,Labels,Story Points,Description\n\
                WEB-12,Login fails,Bug,In Progress,Highest,Ada@Example.com,\"auth, urgent\",3,Steps here\n\
                WEB-13,No title,Bug,To Do,Low,,,,\n\
                WEB-14,,Bug,To Do,Low,,,,\n";
    let issues = import(ImportFormat::Jira, text).unwrap();
    assert_eq!(issues.len(), 2, "a row with no summary is skipped");
    let first = &issues[0];
    assert_eq!(first.external, "WEB-12");
    assert_eq!(first.title, "Login fails");
    assert_eq!(first.status, "In Progress");
    assert_eq!(first.priority, Priority::Urgent);
    assert_eq!(first.assignee.as_deref(), Some("Ada@Example.com"));
    assert_eq!(first.labels, vec!["auth".to_owned(), "urgent".to_owned()]);
    assert_eq!(first.estimate, Some(3));
    assert_eq!(first.description_md, "Steps here");
    assert_eq!(issues[1].external, "WEB-13");
}

#[test]
fn linear_columns_map_to_an_issue() {
    let text = "ID,Title,Description,Status,Priority,Assignee,Labels,Estimate\n\
                LIN-7,Crash on save,It closes,Done,High,ben,\"bug\",5\n";
    let issue = &import(ImportFormat::Linear, text).unwrap()[0];
    assert_eq!(
        (
            issue.external.as_str(),
            issue.priority,
            issue.assignee.as_deref(),
            issue.estimate
        ),
        ("LIN-7", Priority::High, Some("ben"), Some(5))
    );
    assert_eq!(status_category(&issue.status), StatusCategory::Done);
}

#[test]
fn a_plain_spreadsheet_needs_only_a_title() {
    let text = "title,status\nFirst,In review\nSecond,\n";
    let issues = import(ImportFormat::Csv, text).unwrap();
    assert_eq!(issues.len(), 2);
    assert_eq!(issues[0].external, "First");
    assert_eq!(
        status_category(&issues[0].status),
        StatusCategory::InProgress
    );
    assert_eq!(issues[1].priority, Priority::None);
}

#[test]
fn statuses_and_priorities_map_by_their_words() {
    let cases = [
        ("To Do", StatusCategory::Todo),
        ("In Progress", StatusCategory::InProgress),
        ("In Review", StatusCategory::InProgress),
        ("Done", StatusCategory::Done),
        ("Closed", StatusCategory::Done),
        ("Won't Do", StatusCategory::Canceled),
        ("Duplicate", StatusCategory::Canceled),
        ("Backlog", StatusCategory::Backlog),
        ("Triage", StatusCategory::Backlog),
        ("Something else", StatusCategory::Todo),
    ];
    for (text, expected) in cases {
        assert_eq!(status_category(text), expected, "{text}");
    }
    assert_eq!(import_priority("Highest"), Priority::Urgent);
    assert_eq!(import_priority("No priority"), Priority::None);
    assert_eq!(import_priority("urgent"), Priority::Urgent);
    assert_eq!(import_priority("2"), Priority::High);
    assert_eq!(import_priority(""), Priority::None);
}

#[test]
fn a_written_cell_reads_back_and_never_runs_as_a_formula() {
    for text in ["plain", "a, b", "says \"hi\"\r\nleaves", "one\n\ntwo", ""] {
        let sheet = format!("What,Note\r\n{},x\r\n", csv_cell(text));
        let read = parse_records(&sheet).unwrap();
        assert_eq!(read[0].get("What"), Some(text), "{text:?}");
    }
    for start in ["=", "+", "-", "@", "\t", "\r", "\n"] {
        let cell = csv_cell(&format!("{start}cmd()"));
        assert!(cell.starts_with(&format!("\"'{start}")), "{cell}");
    }
    // Some spreadsheets begin a new cell at these.
    for text in [
        "a;=cmd()",
        "a\t=cmd()",
        "a\n=cmd()",
        "a; =cmd()",
        "a\r\n\t=cmd()",
    ] {
        let cell = csv_cell(text);
        assert!(cell.contains("'=cmd()"), "{cell}");
    }
    assert_eq!(csv_cell("3 = 4-1"), "\"3 = 4-1\"");
}

#[test]
fn rows_without_a_title_are_named_by_their_spreadsheet_row() {
    let text = "title,status\nLogin,Done\n,Open\n\n\"Two\nlines\",Open\n  ,Open";
    let export = read_export(ImportFormat::Csv, text).unwrap();
    let titles: Vec<&str> = export.issues.iter().map(|at| at.title.as_str()).collect();
    assert_eq!(titles, ["Login", "Two\nlines"]);
    // Row 4 is blank, and the title over two lines is one row.
    assert_eq!(export.untitled, [3, 6]);
}

#[test]
fn an_export_is_known_by_its_columns() {
    let of = |text| import_format(text).unwrap();
    assert_eq!(
        of("Summary,Issue key,Status\nLogin,WEB-1,Done"),
        ImportFormat::Jira
    );
    assert_eq!(
        of("ID,Team,Title,Status\nENG-1,Eng,Login,Done"),
        ImportFormat::Linear
    );
    assert_eq!(of("id,title\n1,Login"), ImportFormat::Csv);
    assert_eq!(of(""), ImportFormat::Csv);
    assert_eq!(import_format("a\n\"open"), Err(DomainError::InvalidExport));
}

#[test]
fn a_format_is_found_by_its_name() {
    for format in ImportFormat::ALL {
        assert_eq!(ImportFormat::named(format.name()), Some(format));
    }
    assert_eq!(ImportFormat::named("trello"), None);
}

#[test]
fn a_task_lands_in_the_first_column_of_its_kind_else_the_first() {
    let columns = [
        ("Backlog", StatusCategory::Backlog),
        ("Doing", StatusCategory::InProgress),
        ("Review", StatusCategory::InProgress),
    ];
    let lands = |status| landing_state(status, &columns, |to| Some(to.1)).map(|to| to.0);
    assert_eq!(lands("In Progress"), Some("Doing"));
    assert_eq!(lands("Done"), Some("Backlog"));
    assert_eq!(landing_state::<()>("Done", &[], |()| None), None);
}

#[test]
fn a_table_is_read_whatever_separates_it() {
    let row = |fields: &[&str]| fields.iter().map(|f| (*f).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        csv_rows("a,b\n\"1,5\",2\n"),
        [row(&["a", "b"]), row(&["1,5", "2"])]
    );
    assert_eq!(
        csv_rows("a;b\n1,5;2"),
        [row(&["a", "b"]), row(&["1,5", "2"])]
    );
    assert_eq!(csv_rows("a\tb"), [row(&["a", "b"])]);
    assert_eq!(
        csv_rows("a,b\n\"cut o"),
        [row(&["a", "b"]), row(&["cut o"])]
    );
    assert_eq!(csv_rows("one"), [row(&["one"])]);
    assert_eq!(csv_rows(""), [[""; 0]; 0]);
}

#[test]
fn too_many_rows_or_columns_are_refused() {
    let rows = format!("title\n{}", "a\n".repeat(10_001));
    assert_eq!(parse_records(&rows), Err(DomainError::ExportTooLarge));
    let columns = format!("title{}\na\n", ",".repeat(1_000));
    assert_eq!(parse_records(&columns), Err(DomainError::ExportTooLarge));
}

#[test]
fn a_long_header_is_kept_once_however_many_rows_follow() {
    let text = format!(
        "title,{}\n{}",
        "h".repeat(100_000),
        "a,b\n".repeat(EXPORT_ROWS_MAX)
    );
    let read: Vec<Record> = parse_records(&text).unwrap();
    assert_eq!(read.len(), EXPORT_ROWS_MAX);
    let once = |record: &Record| Arc::ptr_eq(&record.header, &read[0].header);
    assert!(read.iter().all(once));
}
