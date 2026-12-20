use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, StyledExt as _, TitleBar,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Textarea,
    live_region::LiveRegion,
    message_scroller::MessageScroller,
    text::TextView,
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};

use crate::chat::{Chat, Kind, Line, Stage};

const COLUMN: Pixels = px(680.);
const GUTTER: Pixels = px(32.);
const KNOT: Pixels = px(10.);

impl Render for Chat {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.stage {
            Stage::Ready => self.conversation(cx).into_any_element(),
            _ => self.setup(cx).into_any_element(),
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(TitleBar::new().child(div().font_semibold().child("Numo")))
            .child(body)
    }
}

impl Chat {
    fn setup(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, body) = match self.stage {
            Stage::NoClaudeCode => (
                "Install Claude Code",
                "Numo reaches your Claude plan through the Claude Code app on this Mac.",
            ),
            Stage::SignedOut => (
                "Sign in to Claude Code",
                "Your browser opens Anthropic's own page. Numo never sees your login.",
            ),
            Stage::SigningIn => {
                ("Finish in your browser", "Numo carries on by itself once you're signed in.")
            }
            Stage::PickFolder => (
                "Choose a folder",
                "Numo sees only what's inside it. For now it can look, but not change anything.",
            ),
            Stage::Checking | Stage::Ready => ("One moment", "Checking your Claude Code sign-in."),
        };
        let actions = match self.stage {
            Stage::NoClaudeCode => vec![
                Button::new("install")
                    .primary()
                    .label("Open install guide")
                    .on_click(|_, _, cx| cx.open_url("https://code.claude.com/docs/en/setup")),
                Button::new("recheck")
                    .label("Check again")
                    .on_click(cx.listener(|chat, _, window, cx| chat.check_account(window, cx))),
            ],
            Stage::SignedOut => vec![
                Button::new("sign-in")
                    .primary()
                    .label("Sign in")
                    .on_click(cx.listener(|chat, _, window, cx| chat.sign_in(window, cx))),
            ],
            Stage::PickFolder => vec![
                Button::new("folder")
                    .primary()
                    .label("Choose folder")
                    .on_click(cx.listener(|chat, _, window, cx| chat.pick_folder(window, cx))),
            ],
            _ => vec![],
        };
        let busy = matches!(self.stage, Stage::Checking | Stage::SigningIn);
        let knot = if busy { glow(cx) } else { knot(true, cx).into_any_element() };
        let content = v_flex()
            .h_full()
            .justify_center()
            .gap_2()
            .child(tied(knot, px(13.), div().text_3xl().font_semibold().child(title)))
            .child(div().max_w(px(420.)).text_color(cx.theme().muted_foreground).child(body))
            .child(h_flex().gap_2().pt_4().children(actions))
            .children(self.problem(cx));
        div().relative().flex_1().min_h_0().child(thread(cx)).child(column(content).size_full())
    }

    fn conversation(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lines = self.lines.clone();
        let messages = MessageScroller::new("messages", self.scroller.clone(), move |ix, _, cx| {
            line(&lines[ix], cx)
        });
        let status = if self.working { "Working on it" } else { "" };
        let status = LiveRegion::new("status", status)
            .h(px(28.))
            .text_sm()
            .text_color(cx.theme().muted_foreground);
        let status = match self.working {
            true => tied(glow(cx), px(6.), status).into_any_element(),
            false => status.into_any_element(),
        };
        let messages = messages.with_row_style(StyleRefinement::default().p_0()).size_full();
        let footer = v_flex().gap_2().pb_5().children(self.problem(cx)).child(self.composer(cx));
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(thread(cx))
                    .child(div().flex_1().min_h_0().child(messages))
                    .child(column(status)),
            )
            .child(centered(footer))
    }

    fn composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .items_end()
            .gap_2()
            .p_2()
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().muted)
            .child(div().flex_1().min_w_0().child(
                Textarea::new(&self.composer).appearance(false).aria_label("Message to Numo"),
            ))
            .child(
                Button::new("send")
                    .primary()
                    .rounded(cx.theme().radius_lg)
                    .icon(IconName::ArrowUp)
                    .tooltip("Send")
                    .disabled(self.working)
                    .on_click(cx.listener(|chat, _, window, cx| chat.send(window, cx))),
            )
    }

    fn problem(&self, cx: &App) -> Option<impl IntoElement> {
        let problem = self.problem.clone()?;
        Some(
            LiveRegion::new("problem", problem).assertive().text_sm().text_color(cx.theme().danger),
        )
    }
}

fn line(line: &Line, cx: &App) -> AnyElement {
    let text = line.text.clone();
    let content = match line.kind {
        Kind::Ask => {
            let ask = div().pt_4().pb_2().text_lg().font_semibold().child(text);
            tied(knot(true, cx), px(25.), ask)
        }
        Kind::Step => {
            let step = div().py_1().text_sm().text_color(cx.theme().muted_foreground).child(text);
            tied(knot(false, cx), px(10.), step)
        }
        Kind::Reply => {
            let reply = TextView::markdown(("reply", line.id), text).selectable(true);
            div().py_2().child(reply.on_link_click(|url, _, window, cx| open_link(url, window, cx)))
        }
    };
    column(content).into_any_element()
}

// Replies can repeat links from untrusted files, so the user sees the address first.
fn open_link(url: &SharedString, window: &mut Window, cx: &mut App) {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return;
    }
    let url = url.clone();
    let answer =
        window.prompt(PromptLevel::Info, "Open this link?", Some(&url), &["Open", "Cancel"], cx);
    cx.spawn(async move |cx| {
        if answer.await == Ok(0) {
            cx.update(|cx| cx.open_url(&url));
        }
    })
    .detach();
}

fn centered(content: impl IntoElement) -> Div {
    let content = div().size_full().max_w(COLUMN).min_w_0().child(content);
    h_flex().w_full().justify_center().px_5().child(content)
}

fn column(content: impl IntoElement) -> Div {
    centered(div().size_full().pl(GUTTER).child(content))
}

// One unbroken line behind everything in the job.
fn thread(cx: &App) -> Div {
    let line = div().h_full().ml(px(4.)).w(px(2.)).bg(cx.theme().progress_bar);
    centered(line).absolute().inset_0()
}

// Puts a knot on the thread beside some content.
fn tied(knot: impl IntoElement, top: Pixels, content: impl IntoElement) -> Div {
    div().relative().child(div().absolute().left(-GUTTER).top(top).child(knot)).child(content)
}

fn knot(open: bool, cx: &App) -> Div {
    let color = cx.theme().progress_bar;
    div()
        .size(KNOT)
        .rounded_full()
        .border_2()
        .border_color(color)
        .map(|knot| if open { knot.bg(cx.theme().background) } else { knot.bg(color) })
}

fn glow(cx: &App) -> AnyElement {
    let color = cx.theme().progress_bar;
    let breathe = Animation::new(Duration::from_millis(1600)).repeat();
    knot(false, cx)
        .with_animation("glow", breathe, move |knot, time| {
            let strength = (time * std::f32::consts::PI).sin();
            knot.shadow(vec![BoxShadow {
                color: color.opacity(0.6 * strength),
                offset: point(px(0.), px(0.)),
                blur_radius: px(10.),
                spread_radius: px(4. * strength),
                inset: false,
            }])
        })
        .into_any_element()
}
