//! The second step beside the sign-in: six-digit codes from an app on one's phone. Setting it up,
//! passing it when a workspace asks, and the spare codes for a lost phone, which are shown once.
use std::rc::Rc;

use client::AuthError;
use gpui_kit::{
    AnyElement, ClipboardItem, Entity, FocusHandle, SharedString, Window, div, prelude::*,
};
use protocol::{SecondStep, SecondStepSecret, Secret};

use super::{
    Dismiss, Workspace,
    prompt::{Asks, Prompt, Typed},
};
use crate::{
    scale::px,
    theme::{self, Palette},
    ui::{self, qr, tokens},
};

/// What the code that is typed does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Code {
    Passes,
    TurnsOff,
}

impl Workspace {
    /// Sets the second step up, or asks for its code if there is one.
    pub(super) fn open_second_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asked = self.engine.ask(async move |auth, token, _| {
            let now: SecondStep = auth.second_step(&token).await?;
            if now.on || !now.offered {
                return Ok((now, None));
            }
            let made = auth.begin_second_step(&token).await?;
            Ok::<_, AuthError>((now, Some(made)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await.ok().and_then(Result::ok);
            // The window may be gone.
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Some((now, _)) if !now.offered => {
                    this.show_toast("This server does not offer a second step yet.", cx);
                }
                Some((_, made)) => {
                    let asks = made.map_or_else(enter, |made| set_up(&made));
                    this.ask_code(asks, Code::Passes, window, cx);
                }
                None => this.show_toast("The second step did not open. Try again.", cx),
            });
        })
        .detach();
    }

    pub(super) fn turn_second_step_off(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asks = Asks {
            title: "Turn off your second step?",
            lead: "Workspaces that ask for one close until you set it up again.",
            save: "Turn off",
            ..enter()
        };
        self.ask_code(asks, Code::TurnsOff, window, cx);
    }

    fn ask_code(&mut self, asks: Asks, code: Code, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.new(|cx| Prompt::new(asks, "", window, cx));
        cx.subscribe_in(
            &dialog,
            window,
            move |this, dialog, typed: &Typed, window, cx| {
                this.send_code(dialog, code, typed.0.clone(), window, cx);
            },
        )
        .detach();
        self.dialog = Some(dialog.into());
        cx.notify();
    }

    fn send_code(
        &mut self,
        dialog: &Entity<Prompt>,
        code: Code,
        typed: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sent = self.engine.ask(async move |auth, token, _| match code {
            Code::Passes => auth
                .pass_second_step(&token, &typed)
                .await
                .map(|got| got.spare),
            Code::TurnsOff => (auth.end_second_step(&token, &typed).await).map(|()| Vec::new()),
        });
        let dialog = dialog.clone();
        cx.spawn_in(window, async move |this, cx| {
            let answer = sent.await;
            let _ = this.update_in(cx, |this, window, cx| match answer {
                Ok(Ok(spare)) => this.code_was_right(code, &spare, window, cx),
                Ok(Err(error)) => dialog.update(cx, |dialog, cx| dialog.failed(wrong(&error), cx)),
                Err(_) => dialog.update(cx, |dialog, cx| dialog.failed(NO_ANSWER, cx)),
            });
        })
        .detach();
    }

    fn code_was_right(
        &mut self,
        code: Code,
        spare: &[Secret],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dialog = None;
        if !spare.is_empty() {
            let shown = cx.new(|cx| Spare::new(spare, window, cx));
            self.dialog = Some(shown.into());
        } else if code == Code::Passes {
            self.show_toast("Confirmed", cx);
        } else {
            self.show_toast("Your second step is off", cx);
        }
        self.second_step_is(code == Code::Passes, cx);
        // A workspace that waited for it opens now.
        self.engine.retry();
        cx.notify();
    }
}

const NO_ANSWER: &str = "Loomis got no answer. Check your connection and try again.";

fn wrong(error: &AuthError) -> &'static str {
    match error {
        AuthError::Server(403) => {
            "That code is not right. Codes change every 30 seconds: try the next one."
        }
        AuthError::Server(429) => "Too many wrong codes. Wait a while, or use a spare code.",
        _ => NO_ANSWER,
    }
}

fn enter() -> Asks {
    Asks {
        title: "Enter your code",
        lead: "Open the code app on your phone and type the six digits it shows for Loomis. Lost \
               your phone? One of your spare codes works too.",
        label: "Code",
        placeholder: "123 456",
        save: "Confirm",
        empty: false,
        above: None,
    }
}

fn set_up(made: &SecondStepSecret) -> Asks {
    let link = made.link.clone();
    let typed = grouped(made.secret.expose());
    Asks {
        title: "Set up your second step",
        lead: "Scan this with a code app on your phone, such as Google Authenticator, Microsoft \
               Authenticator or 1Password. Then type the six digits it shows.",
        above: Some(Rc::new(move |p| scan(&link, &typed, p))),
        ..enter()
    }
}

/// Four letters at a time, to type into a phone that cannot scan.
fn grouped(secret: &str) -> SharedString {
    let letters: Vec<char> = secret.chars().collect();
    let groups: Vec<String> = letters
        .chunks(4)
        .map(|four| four.iter().collect())
        .collect();
    groups.join(" ").into()
}

fn scan(link: &Secret, typed: &SharedString, p: &Palette) -> AnyElement {
    let page = tokens::page(p.mode);
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .children(qr::picture(link.expose(), 208.))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(page.mu)
                .child("Cannot scan? Type this into the app:"),
        )
        .child(
            div()
                .id("second-step-key")
                .role(gpui_kit::Role::Label)
                .aria_label(typed.clone())
                .font_family(theme::MONO)
                .text_size(px(12.5))
                .text_center()
                .child(typed.clone()),
        )
        .into_any_element()
}

/// The spare codes, right after the first code: nobody can show them again.
struct Spare {
    codes: Vec<SharedString>,
    copied: bool,
    /// Whether it was said that they are not shown again.
    warned: bool,
    copy: FocusHandle,
    done: FocusHandle,
}

impl Spare {
    fn new(codes: &[Secret], window: &mut Window, cx: &mut Context<Self>) -> Self {
        let copy = cx.focus_handle().tab_stop(true);
        copy.focus(window, cx);
        let codes = codes.iter().map(|code| code.expose().to_owned().into());
        Self {
            codes: codes.collect(),
            copied: false,
            warned: false,
            copy,
            done: cx.focus_handle().tab_stop(true),
        }
    }
}

impl Render for Spare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::palette(cx);
        let page = tokens::page(p.mode);
        let codes = self.codes.iter().map(|code| {
            div()
                .w(px(170.))
                .py(px(4.))
                .text_center()
                .font_family(theme::MONO)
                .text_size(px(14.))
                .child(code.clone())
        });
        let copy = if self.copied { "Copied" } else { "Copy" };
        let copy = ui::text_button("copy-spare", copy)
            .outline()
            .track_focus(&self.copy)
            .on_click(cx.listener(|this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(this.codes.join("\n")));
                this.copied = true;
                cx.notify();
            }));
        let done = ui::main_button("keep-spare", "I have kept them", &self.done).on_click(
            cx.listener(|this, _, window, cx| {
                this.warned = true;
                window.dispatch_action(Box::new(Dismiss), cx);
            }),
        );
        let hint = if self.copied {
            Some("Once you have kept them, delete them from the clipboard history too.")
        } else {
            (self.warned).then_some("Without them a lost phone can keep you out. Close anyway?")
        };
        ui::scrim(
            ui::dialog("spare-codes", "Your second step is on", 420., &p)
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .text_color(page.mu)
                        .child(
                            "Keep these ten codes somewhere safe, away from your phone. Each gets \
                             you in once if you lose it. They are not shown again.",
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_center()
                        .gap_x(px(12.))
                        .p(px(12.))
                        .rounded(px(10.))
                        .bg(page.hov)
                        .children(codes),
                )
                .children(hint.map(|hint| {
                    div()
                        .id("spare-hint")
                        .role(gpui_kit::Role::Status)
                        .aria_label(hint)
                        .text_size(px(12.5))
                        .text_color(page.mu)
                        .child(hint)
                }))
                .child(ui::dialog_footer(None, copy, done)),
        )
        // A key pressed too early must not take them away.
        .on_action(cx.listener(|this, _: &Dismiss, _, cx| {
            if this.warned || this.copied {
                cx.propagate();
            } else {
                this.warned = true;
                cx.notify();
            }
        }))
    }
}
