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
fn amounts_keep_their_currency_decimals() {
    assert_eq!(amount_text(125_050, usd()), "1250.50");
    assert_eq!(amount_text(-5, usd()), "-0.05");
    assert_eq!(amount_text(7, "JPY".parse().unwrap()), "7");
    assert_eq!(amount_text(1_234, "KWD".parse().unwrap()), "1.234");
}

#[test]
fn hours_read_as_decimals() {
    assert_eq!(hours_text(90), "1.50");
    assert_eq!(hours_text(0), "0.00");
    assert_eq!(hours_text(59), "0.98");
}

#[test]
fn csv_names_the_currency_and_quotes_what_needs_it() {
    let text = csv(&[line("Web, \"internal\""), line("App")], usd());
    let mut rows = text.lines();
    assert_eq!(
        rows.next(),
        Some(
            "project,hours,cost_USD,expenses_USD,revenue_USD,profit_USD,margin_percent,forecast_cost_USD,forecast_revenue_USD"
        )
    );
    assert_eq!(
        rows.next(),
        Some("\"Web, \"\"internal\"\"\",1.50,100.00,25.00,180.00,55.00,31,200.00,300.00")
    );
    assert_eq!(
        rows.next(),
        Some("\"App\",1.50,100.00,25.00,180.00,55.00,31,200.00,300.00")
    );
    assert_eq!(rows.next(), None);
}

#[test]
fn a_project_named_like_a_formula_stays_text() {
    let name = "=HYPERLINK(\"http://bad\")";
    let text = csv(&[line(name)], usd());
    let row = text.lines().nth(1).unwrap();
    assert!(row.starts_with("\"'=HYPERLINK("), "{row}");
}

#[test]
fn time_per_project_reads_in_a_spreadsheet() {
    let csv = time_csv(&[
        ("WEB Website, v2".to_owned(), 90, Some(45)),
        ("APP Mobile".to_owned(), 0, None),
    ]);
    assert_eq!(
        csv,
        "project,hours,budget_used_percent\r\n\"WEB Website, v2\",1.50,45\r\n\"APP Mobile\",0.00,\r\n"
    );
}
