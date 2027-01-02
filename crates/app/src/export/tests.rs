use super::*;

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn line(project: &str) -> Line {
    Line {
        project: project.to_owned(),
        minutes: 90,
        cost: 10_000,
        expenses: 2_500,
        revenue: 18_000,
        profit: 5_500,
        margin: Some(31),
        forecast_cost: 20_000,
        forecast_revenue: 30_000,
    }
}

#[test]
fn a_pdf_is_well_formed() {
    let bytes = pdf(
        "Profitability",
        Day::from_days(20_000),
        &[line("Web")],
        usd(),
    );
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.starts_with("%PDF-1.4\n"));
    assert!(text.trim_end().ends_with("%%EOF"));
    assert!(text.contains("(Profitability) Tj"));
    assert!(text.contains("(Web)") || text.contains("Web"));
    let xref = text.find("\nxref\n").unwrap() + 1;
    let startxref: usize = text
        .rsplit_once("startxref\n")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(startxref, xref);
    let entries: Vec<&str> = text[xref..].lines().skip(3).take(5).collect();
    for (at, entry) in entries.iter().enumerate() {
        let offset: usize = entry.split_whitespace().next().unwrap().parse().unwrap();
        assert!(
            text[offset..].starts_with(&format!("{} 0 obj", at + 1)),
            "object {} at {offset}",
            at + 1
        );
    }
}

#[test]
fn an_export_never_writes_over_an_earlier_one() {
    let folder = std::env::temp_dir().join(format!("loomis-export-{}", uuid::Uuid::now_v7()));
    let both = |text: &str| {
        let files = [("csv", text.into()), ("pdf", text.into())];
        save(&folder, "report", &files).unwrap()
    };
    assert_eq!(both("one"), "report.csv and report.pdf", "makes the folder");
    assert_eq!(both("two"), "report (2).csv and report (2).pdf");
    // One of the pair is enough to take a name: the two stay together.
    fs::write(folder.join("report (3).pdf"), "mine").unwrap();
    assert_eq!(both("three"), "report (4).csv and report (4).pdf");
    let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
    assert_eq!(read("report.csv"), "one");
    assert_eq!(read("report (2).pdf"), "two");
    assert_eq!(read("report (3).pdf"), "mine");
    // One that cannot be written takes the other with it.
    let files = [("csv", "half".into()), ("no/such", "half".into())];
    assert!(save(&folder, "failed", &files).is_err());
    assert!(!folder.join("failed.csv").exists());
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_chosen_name_is_used_and_only_the_chosen_file_is_replaced() {
    let folder = std::env::temp_dir().join(format!("loomis-export-{}", uuid::Uuid::now_v7()));
    fs::create_dir_all(&folder).unwrap();
    let both = |name: &str, text: &str| {
        let files = [("csv", text.into()), ("pdf", text.into())];
        save_as(&folder.join(name), &files).unwrap()
    };
    let read = |name: &str| fs::read_to_string(folder.join(name)).unwrap();
    assert_eq!(both("June.CSV", "one"), "June.CSV and June.pdf");
    // Windows asked before replacing the file that was picked, not the one beside it.
    assert_eq!(both("June.CSV", "two"), "June.CSV and June (2).pdf");
    assert_eq!(
        (read("June.CSV"), read("June.pdf")),
        ("two".into(), "one".into())
    );
    // Without the ending nothing was asked, so nothing is replaced.
    assert_eq!(both("v1.2", "three"), "v1.2.csv and v1.2.pdf");
    assert_eq!(both("v1.2", "four"), "v1.2 (2).csv and v1.2 (2).pdf");
    assert_eq!(read("v1.2.csv"), "three");
    // The other ending picks the other file.
    assert_eq!(both("May.pdf", "five"), "May.pdf and May.csv");
    // The rest failing says the picked one is there.
    let files = [("csv", "six".into()), ("no/such", "six".into())];
    let error = save_as(&folder.join("July.csv"), &files).unwrap_err();
    let text = error.to_string();
    assert!(
        text.starts_with("July.csv was written, but not the rest: "),
        "{text}"
    );
    assert_eq!(read("July.csv"), "six");
    fs::remove_dir_all(&folder).unwrap();
}
