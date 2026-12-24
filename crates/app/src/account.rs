use std::{process::Command, sync::Arc};

use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _,
    avatar::Avatar,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use numo_core::claude_code::Account;

use crate::{
    NewBot, UseKey, UsePlan,
    chat::Chat,
    view::{PILL, count, problem, usage},
};

// Whoever's Mac this is. Numo has no accounts of its own, so this never leaves the Mac.
#[derive(Clone, Default)]
pub struct Me {
    pub name: SharedString,
    pub picture: Option<Arc<Image>>,
}

impl Me {
    pub fn from_mac() -> Self {
        let said = |program: &str, args: &[&str]| {
            let output = Command::new(program).args(args).output().ok()?;
            output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
        };
        let name = said("/usr/bin/id", &["-F"]).unwrap_or_default().trim().to_owned();
        let user = said("/usr/bin/id", &["-un"]).unwrap_or_default();
        let picture =
            said("/usr/bin/dscl", &[".", "-read", &format!("/Users/{}", user.trim()), "JPEGPhoto"])
                .and_then(|hex| jpeg(&hex))
                .map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes)));
        Me { name: name.into(), picture }
    }

    fn name(&self) -> SharedString {
        if self.name.is_empty() { "You".into() } else { self.name.clone() }
    }

    fn avatar(&self) -> Avatar {
        let avatar = Avatar::new().name(self.name());
        match &self.picture {
            Some(picture) => avatar.src(picture.clone()),
            None => avatar,
        }
    }
}

// The picture as dscl prints it: a label, then the bytes in hex.
fn jpeg(hex: &str) -> Option<Vec<u8>> {
    let hex: Vec<u8> =
        hex.split_once(':')?.1.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let bytes = hex
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    bytes.starts_with(&[0xff, 0xd8, 0xff]).then_some(bytes)
}

fn section(title: &'static str, content: impl IntoElement, cx: &App) -> Div {
    v_flex().gap_2().child(div().text_sm().font_medium().child(title)).child(
        v_flex()
            .px_4()
            .py_1()
            .rounded(px(18.))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .child(content),
    )
}

fn row(name: &'static str, about: impl Into<SharedString>, cx: &App) -> Div {
    h_flex().gap_3().py_3().child(
        v_flex()
            .flex_1()
            .min_w_0()
            .child(div().text_sm().font_medium().child(name))
            .child(div().text_sm().text_color(cx.theme().muted_foreground).child(about.into())),
    )
}

impl Chat {
    pub fn open_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The page hides the call, so the call ends rather than listening unseen.
        self.end_call(cx);
        self.close_form(window, cx);
        self.account = true;
        cx.notify();
    }

    // The foot of the sidebar: who you are, and the library of bots.
    pub fn account_row(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let accent = cx.theme().sidebar_accent;
        h_flex()
            .flex_none()
            .gap_1()
            .p_2()
            .child(
                h_flex()
                    .id("account")
                    .test_support()
                    .role(Role::Button)
                    .aria_label("Your account")
                    .tab_index(0)
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .p_1p5()
                    .rounded(PILL)
                    .cursor_pointer()
                    .when(self.account, |row| row.bg(accent))
                    .hover(|row| row.bg(accent))
                    .focus_visible(|row| row.border_2().border_color(cx.theme().ring))
                    .on_click(cx.listener(|chat, _, window, cx| chat.open_account(window, cx)))
                    .child(self.me.avatar().with_size(px(30.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_medium()
                            .child(self.me.name()),
                    ),
            )
            .child(
                Button::new("bot-library")
                    .ghost()
                    .size(px(34.))
                    .rounded(PILL)
                    .icon(IconName::LayoutDashboard)
                    .tooltip("Ready-made bots")
                    .on_click(cx.listener(|chat, _, window, cx| chat.new_bot(&NewBot, window, cx))),
            )
    }

    pub fn account_view(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let small = |id: &'static str, label: &'static str| {
            Button::new(id).outline().small().rounded(PILL).label(label)
        };
        let key = self.uses_key();
        let claude = row(
            "Claude",
            if key { "Uses your API key" } else { "Signed in through Claude Code" },
            cx,
        )
        .child(if key {
            small("use-plan", "Use your Claude plan")
                .on_click(cx.listener(|chat, _, window, cx| chat.use_plan(&UsePlan, window, cx)))
        } else {
            small("use-key", "Use an API key")
                .on_click(cx.listener(|chat, _, window, cx| chat.enter_key(&UseKey, window, cx)))
        });
        let (about, action) =
            match self.chatgpt {
                Account::SignedIn => ("Signed in through Codex", None),
                Account::NotInstalled => (
                    "Needs OpenAI's Codex",
                    Some(small("account-codex", "Get Codex").on_click(|_, _, cx| {
                        cx.open_url("https://developers.openai.com/codex/cli")
                    })),
                ),
                Account::SignedOut if self.chatgpt_signing_in() => {
                    (
                        "Finish sign-in in your browser",
                        Some(small("account-cancel", "Cancel").on_click(
                            cx.listener(|chat, _, _, cx| chat.cancel_chatgpt_sign_in(cx)),
                        )),
                    )
                }
                Account::SignedOut => (
                    "Not signed in",
                    Some(small("account-chatgpt", "Sign in").on_click(
                        cx.listener(|chat, _, window, cx| chat.sign_in_chatgpt(window, cx)),
                    )),
                ),
            };
        let chatgpt =
            row("ChatGPT", about, cx).border_t_1().border_color(cx.theme().border).children(action);
        let voice = row(
            "Reply voice",
            if self.voice_key.is_some() { "ElevenLabs" } else { "Your Mac's voice" },
            cx,
        )
        .child(self.voice(cx));
        let memory = row("Memory", format!("{} kept", count(self.memories.len(), "thing")), cx)
            .border_t_1()
            .border_color(cx.theme().border)
            .child(small("see-memory", "Look through").on_click(cx.listener(
                |chat, _, window, cx| {
                    chat.open_bot(chat.lead, window, cx);
                    chat.details = true;
                    cx.notify();
                },
            )));
        let you = h_flex().gap_4().child(self.me.avatar().with_size(px(64.))).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_size(px(26.)).font_semibold().child(self.me.name()))
                .child(div().text_sm().text_color(muted).child(
                    "Your name and picture come from this Mac. Numo has no account to make.",
                )),
        );
        let limits = (!self.usage.is_empty())
            .then(|| section("Usage", div().py_3().child(usage(self.usage.clone(), cx)), cx));
        v_flex().id("account-page").size_full().overflow_y_scroll().items_center().child(
            v_flex()
                .w_full()
                .max_w(px(600.))
                .px_6()
                .pt(px(68.))
                .pb_10()
                .gap_6()
                .child(you)
                .children(problem(self.problem.clone(), cx))
                .child(section("Your AIs", v_flex().child(claude).child(chatgpt), cx))
                .children(limits)
                .child(section("Calls and memory", v_flex().child(voice).child(memory), cx))
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(concat!("Numo ", env!("CARGO_PKG_VERSION"))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::jpeg;

    #[test]
    fn a_mac_picture_is_read_only_when_it_is_a_jpeg() {
        assert_eq!(
            jpeg("JPEGPhoto:\n ffd8ffe0 0010\n"),
            Some(vec![0xff, 0xd8, 0xff, 0xe0, 0, 0x10])
        );
        assert_eq!(jpeg("JPEGPhoto:\n 89504e47\n"), None);
        assert_eq!(jpeg("JPEGPhoto:\n ffd8ffzz\n"), None);
        assert_eq!(jpeg("No such key: JPEGPhoto"), None);
    }
}
