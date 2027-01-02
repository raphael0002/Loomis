use gpui::{Context, IntoElement, Render, TestAppContext, Window};

use super::*;

struct Sheet(SharedString);

impl Render for Sheet {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        gpui::div()
            .size_full()
            .child(markdown("text", self.0.clone()))
    }
}

/// Draws `text` as a window would.
fn drawn(text: String, cx: &mut TestAppContext) -> &mut gpui::VisualTestContext {
    cx.update(crate::theme::init);
    let (_, cx) = cx.add_window_view(|_, _| Sheet(text.into()));
    cx.run_until_parked();
    cx
}

/// Text whose parts lie `depth` deep in one another, a kind for each way to do that.
fn nested(kind: &str, depth: usize) -> String {
    match kind {
        "quote" => ">".repeat(depth) + " deep",
        "list" => "- ".repeat(depth) + "deep",
        "number" => "1. ".repeat(depth) + "deep",
        "steps" => (0..depth)
            .map(|step| " ".repeat(step * 2) + "- a\n")
            .collect(),
        "note" => "[^a]: ".repeat(depth) + "deep",
        "words" => "*a _b ".repeat(depth / 2) + "deep" + &" b_ a*".repeat(depth / 2),
        "single" => "*".repeat(depth) + "deep" + &" a*".repeat(depth),
        "comment" => "<!-- -->\n<pre>".to_owned() + &"<b>\n\n".repeat(depth),
        "both" => {
            "- ".repeat(depth / 4)
                + "a "
                + &"*a _b ".repeat(depth / 3)
                + "deep"
                + &" b_ a*".repeat(depth / 3)
        }
        "strong" => "*".repeat(depth * 2) + "deep" + &"*".repeat(depth * 2),
        "mixed" => "*_".repeat(depth) + "deep" + &"_*".repeat(depth),
        "tag" => "a ".to_owned() + &"<b>".repeat(depth) + "deep" + &"</b>".repeat(depth),
        "block" => "<div>".repeat(depth) + "deep" + &"</div>".repeat(depth),
        "link" => "[".repeat(depth) + "deep" + &"](https://a.example)".repeat(depth),
        "picture" => "![".repeat(depth) + "deep" + &"](https://a.example)".repeat(depth),
        other => panic!("{other}"),
    }
}

/// How deep a kind of text may go, run by hand: a stack that runs out ends the whole program.
#[gpui::test]
#[ignore = "run with KIND and DEPTH"]
fn probe(cx: &mut TestAppContext) {
    let kind = std::env::var("KIND").unwrap();
    let depth = std::env::var("DEPTH").unwrap().parse().unwrap();
    let started = std::time::Instant::now();
    drawn(nested(&kind, depth), cx);
    println!("PROBE {kind} {depth} drawn in {:?}", started.elapsed());
}

#[gpui::test]
fn text_nested_without_end_is_shown_as_it_was_written(cx: &mut TestAppContext) {
    for kind in [
        "quote", "list", "number", "steps", "note", "strong", "mixed", "words", "single", "tag",
        "block", "comment", "both",
    ] {
        assert!(!too_deep(&nested(kind, 6)), "{kind}");
        assert!(too_deep(&nested(kind, 400)), "{kind}");
    }
    // As deep as it still draws, each kind alone and two together.
    for (kind, depth) in [
        ("list", 21),
        ("quote", 32),
        ("steps", 21),
        ("single", 290),
        ("block", 290),
        ("both", 80),
    ] {
        assert!(!too_deep(&nested(kind, depth)), "{kind}");
        drawn(nested(kind, depth), cx);
    }
    let ordinary = "# Plan\n\n> Quoted **once** and _again_\n\n1. One\n   - Two\n     - Three\n\n\
                    ```c\nint *a = *b;\n```\n\n---\n\n- [ ] [a link](https://a.example)\n\n<b>bold</b><br>";
    assert!(!too_deep(&ordinary.repeat(200)));
    let changes = "- **Fixed** a `thing` in snake_case_names, _at last_\n".repeat(500);
    assert!(!too_deep(&changes));
    let windows = "> one\r\n>\r\n> **two**\r\n\r\n".repeat(300);
    assert!(!too_deep(&windows));
    for kind in ["quote", "steps", "single", "tag", "block"] {
        drawn(nested(kind, 800), cx);
    }
    assert_eq!(&*as_written("~~~\n> a"), "~~~~\n~~~\n> a\n~~~~");
}

/// Words can say another address than the one a link has.
#[gpui::test]
fn a_link_shows_its_address_under_the_pointer(cx: &mut TestAppContext) {
    let cx = drawn("[https://bank.example](https://other.example/a)".into(), cx);
    assert!(cx.debug_bounds("link-address").is_none());
    let over = gpui::point(gpui::px(12.), gpui::px(8.));
    cx.simulate_mouse_move(over, None, gpui::Modifiers::default());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert!(cx.debug_bounds("link-address").is_some());
}
