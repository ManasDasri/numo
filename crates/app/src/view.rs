use std::{path::Path, time::Duration};

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, StyledExt as _, TitleBar,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, Textarea},
    live_region::LiveRegion,
    message_scroller::MessageScroller,
    switch::Switch,
    text::TextView,
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use numo_core::{Answer, Batch, Card, Change, Helper, HelperState, JobInfo, Line, Status};

use crate::{
    NewJob, Stop, UseKey,
    chat::{Chat, OpenJob, Stage},
};

const COLUMN: Pixels = px(680.);
const GUTTER: Pixels = px(32.);
const KNOT: Pixels = px(10.);
// How far helpers swing out from the thread before they rejoin it.
const BRANCH: Pixels = px(24.);
const SUGGESTIONS: [&str; 3] = [
    "What's in here, and what needs my attention?",
    "Sort these files into sensible folders",
    "Pull the key facts into one spreadsheet",
];

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        let body = match (self.stage, self.current()) {
            (Stage::Ready, Some(open)) => h_flex()
                .size_full()
                .items_stretch()
                .child(self.conversation(open, cx))
                .when(width >= px(1000.) && has_plan(open), |row| row.child(plan(open, cx)))
                .into_any_element(),
            _ => self.setup(cx).into_any_element(),
        };
        let show_jobs = width >= px(740.) && self.stage == Stage::Ready && !self.jobs.is_empty();
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::new_job))
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::stop))
            .on_action(cx.listener(Self::use_plan))
            .on_action(cx.listener(Self::enter_key))
            .child(TitleBar::new().child(div().font_semibold().child("Numo")))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .when(show_jobs, |row| row.child(self.sidebar(cx)))
                    .child(div().flex_1().min_w_0().child(body)),
            )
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
            Stage::EnterKey => (
                "Paste your API key",
                "It's kept in this Mac's keychain. Numo stops at $5 a run, plus $1 for each helper.",
            ),
            Stage::Ready => (
                "Choose a folder",
                "Numo works only inside it, and asks before it changes anything.",
            ),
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
                Button::new("enter-key").label("Use an API key").on_click(
                    cx.listener(|chat, _, window, cx| chat.enter_key(&UseKey, window, cx)),
                ),
            ],
            Stage::EnterKey => vec![
                Button::new("save-key")
                    .primary()
                    .label("Use this key")
                    .on_click(cx.listener(|chat, _, window, cx| chat.save_key(window, cx))),
                Button::new("no-key")
                    .label("Cancel")
                    .on_click(cx.listener(|chat, _, window, cx| chat.check_account(window, cx))),
            ],
            Stage::Ready => vec![
                Button::new("folder")
                    .primary()
                    .label("Choose folder")
                    .on_click(cx.listener(|chat, _, window, cx| chat.new_job(&NewJob, window, cx))),
            ],
            Stage::SigningIn => vec![],
        };
        let knot = match self.stage {
            Stage::SigningIn => glow("setup", true, cx),
            _ => knot(true, cx).into_any_element(),
        };
        let content = v_flex()
            .h_full()
            .justify_center()
            .gap_2()
            .child(tied(knot, px(13.), div().text_3xl().font_semibold().child(title)))
            .child(div().max_w(px(420.)).text_color(cx.theme().muted_foreground).child(body))
            .when(self.stage == Stage::EnterKey, |content| {
                let key = Input::new(&self.key).aria_label("API key");
                content.child(div().max_w(px(420.)).pt_3().child(key))
            })
            .child(h_flex().gap_2().pt_4().children(actions))
            .children(problem(self.problem.clone(), cx));
        div().relative().size_full().child(thread(cx)).child(column(content).size_full())
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let jobs = self.jobs.iter().map(|job| self.job_row(job, cx)).collect::<Vec<_>>();
        v_flex()
            .w(px(232.))
            .flex_none()
            .px_2()
            .pb_3()
            .gap_2()
            .child(
                h_flex().child(
                    Button::new("new-job").ghost().icon(IconName::Plus).label("New job").on_click(
                        cx.listener(|chat, _, window, cx| chat.new_job(&NewJob, window, cx)),
                    ),
                ),
            )
            .child(
                v_flex().id("jobs").flex_1().min_h_0().gap_1().overflow_y_scroll().children(jobs),
            )
    }

    fn job_row(&self, job: &JobInfo, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = job.id;
        let open = self.open.get(&id);
        let title = if job.title.is_empty() { "New job".into() } else { job.title.clone() };
        let state = match open {
            Some(open) if open.asking().is_some() => "Needs your answer".into(),
            Some(open) if open.working => "Working on it".into(),
            _ => name(&job.folder),
        };
        let group = SharedString::from(format!("job-{id}"));
        let current = self.current == Some(id);
        h_flex()
            .id(("job", id as usize))
            .group(group.clone())
            .role(Role::Button)
            .aria_label(title.clone())
            .tab_index(0)
            .px_3()
            .py_2()
            .gap_2()
            .rounded(cx.theme().radius)
            .cursor_pointer()
            .when(current, |row| row.bg(cx.theme().muted))
            .hover(|row| row.bg(cx.theme().muted))
            .focus_visible(|row| row.border_2().border_color(cx.theme().ring))
            .on_click(cx.listener(move |chat, _, window, cx| chat.open_job(id, window, cx)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().font_medium().truncate().child(title))
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(state),
                    ),
            )
            .map(|row| match open {
                Some(open) if open.working => {
                    row.child(glow(("job-glow", id as usize), open.asking().is_none(), cx))
                }
                _ => row.child(
                    div().invisible().group_hover(group, |button| button.visible()).child(
                        Button::new(("forget", id as usize))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip("Forget this job")
                            .on_click(cx.listener(move |chat, _, window, cx| {
                                cx.stop_propagation();
                                chat.forget(id, window, cx);
                            })),
                    ),
                ),
            })
    }

    fn conversation(&self, open: &OpenJob, cx: &mut Context<Self>) -> impl IntoElement {
        let chat = cx.entity();
        let messages = MessageScroller::new("messages", self.scroller.clone(), move |ix, _, cx| {
            line(&chat, ix, cx)
        })
        .with_row_style(StyleRefinement::default().p_0())
        .size_full();
        let messages = if open.lines.is_empty() {
            self.welcome(&open.info.folder, cx).into_any_element()
        } else {
            messages.into_any_element()
        };
        let footer = v_flex()
            .gap_2()
            .pb_5()
            .children(problem(open.problem.clone().or(self.problem.clone()), cx))
            .child(self.composer(open, cx));
        v_flex()
            .flex_1()
            .min_w_0()
            .child(
                v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(thread(cx))
                    .child(div().flex_1().min_h_0().child(messages))
                    .child(column(status(open, cx))),
            )
            .child(centered(footer))
    }

    fn welcome(&self, folder: &Path, cx: &mut Context<Self>) -> impl IntoElement {
        let title = format!("What should I do in {}?", name(folder));
        let ideas = SUGGESTIONS.map(|idea| {
            Button::new(idea)
                .label(idea)
                .on_click(cx.listener(move |chat, _, _, cx| _ = chat.say(idea, cx)))
        });
        let content = v_flex()
            .h_full()
            .justify_center()
            .items_start()
            .gap_2()
            .child(tied(knot(true, cx), px(11.), div().text_2xl().font_semibold().child(title)))
            .child(
                div()
                    .pb_3()
                    .text_color(cx.theme().muted_foreground)
                    .child("Say it in your own words, or start with one of these."),
            )
            .children(ideas);
        column(content).size_full()
    }

    fn composer(&self, open: &OpenJob, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.composer.read(cx).value().trim().is_empty();
        let button = Button::new("send").primary().rounded(cx.theme().radius_lg);
        let button = if open.working && empty {
            button
                .icon(IconName::Square)
                .tooltip("Stop")
                .on_click(cx.listener(|chat, _, window, cx| chat.stop(&Stop, window, cx)))
        } else {
            button
                .icon(IconName::ArrowUp)
                .tooltip("Send")
                .disabled(empty)
                .on_click(cx.listener(|chat, _, window, cx| chat.send(window, cx)))
        };
        h_flex()
            .items_end()
            .gap_2()
            .p_2()
            .rounded(cx.theme().radius_lg)
            .bg(cx.theme().muted)
            .child(div().flex_1().min_w_0().child(
                Textarea::new(&self.composer).appearance(false).aria_label("Message to Numo"),
            ))
            .child(button)
    }
}

fn status(open: &OpenJob, cx: &App) -> AnyElement {
    let doing = open.info.plan.steps.iter().find(|step| step.status == Status::Doing);
    let text: SharedString = match (open.working, open.asking(), doing) {
        (false, ..) => "".into(),
        (_, Some(_), _) => "Waiting for you".into(),
        (_, _, Some(step)) => step.title.clone().into(),
        _ => "Working on it".into(),
    };
    let status = LiveRegion::new("status", text)
        .h(px(28.))
        .text_sm()
        .text_color(cx.theme().muted_foreground);
    if open.working && open.asking().is_none() {
        tied(glow("working", true, cx), px(6.), status).into_any_element()
    } else {
        status.into_any_element()
    }
}

fn has_plan(open: &OpenJob) -> bool {
    !open.info.plan.steps.is_empty() || !open.info.plan.facts.is_empty()
}

fn plan(open: &OpenJob, cx: &mut Context<Chat>) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let moving = open.asking().is_none();
    let steps = open.info.plan.steps.iter().enumerate().map(|(index, step)| {
        let mark = match step.status {
            Status::Doing => glow(("step", index), moving, cx),
            Status::Done => knot(false, cx).into_any_element(),
            Status::Todo | Status::Dropped => {
                knot(true, cx).border_color(cx.theme().border).into_any_element()
            }
        };
        let title =
            div().min_w_0().text_sm().child(step.title.clone()).map(|title| match step.status {
                Status::Doing => title.font_semibold(),
                Status::Done => title,
                Status::Todo => title.text_color(muted),
                Status::Dropped => title.text_color(muted).line_through(),
            });
        h_flex().items_start().gap_3().child(div().pt(px(6.)).child(mark)).child(title)
    });
    let facts = open.info.plan.facts.iter().map(|fact| div().text_sm().child(fact.clone()));
    let folder = open.info.folder.clone();
    v_flex()
        .id("plan")
        .w(px(264.))
        .flex_none()
        .px_5()
        .pb_5()
        .gap_3()
        .overflow_y_scroll()
        .child(div().font_semibold().child(open.info.plan.goal.clone()))
        .children(steps)
        .when(!open.info.plan.facts.is_empty(), |panel| {
            panel.child(div().pt_4().text_sm().text_color(muted).child("Keeping in mind"))
        })
        .children(facts)
        .child(div().flex_1())
        .child(
            h_flex().child(
                Button::new("show-folder")
                    .ghost()
                    .small()
                    .icon(IconName::Folder)
                    .label(name(&folder))
                    .tooltip("Show in Finder")
                    .on_click(move |_, _, cx| cx.reveal_path(&folder)),
            ),
        )
        .child(
            Switch::new("ask-first")
                .checked(open.info.ask_first)
                .label("Ask before changing files")
                .on_click(cx.listener(|chat, ask, _, _| chat.set_ask_first(*ask))),
        )
}

fn line(chat: &Entity<Chat>, index: usize, cx: &mut App) -> AnyElement {
    let Some(open) = chat.read(cx).current() else { return Empty.into_any_element() };
    let Some(line) = open.lines.get(index).cloned() else { return Empty.into_any_element() };
    let (job, folder) = (open.info.id, open.info.folder.clone());
    let moving = open.asking().is_none();
    let muted = cx.theme().muted_foreground;
    let content = match line {
        Line::Ask(text) => {
            let ask = div().pt_5().pb_2().text_lg().font_semibold().child(text);
            tied(knot(true, cx), px(29.), ask)
        }
        Line::Note(text) => {
            let note = div().py_1().text_sm().text_color(muted).child(text);
            tied(knot(false, cx), px(10.), note)
        }
        Line::Reply(text) => {
            let id = SharedString::from(format!("reply-{job}-{index}"));
            let reply = TextView::markdown(id, text).selectable(true);
            div().py_2().child(reply.on_link_click(|url, _, window, cx| open_link(url, window, cx)))
        }
        Line::Helpers(helpers) => branch(index, &helpers, moving, cx),
        // The line after an approved card already says what was done.
        Line::Card { card: Card::Changes { .. }, answer: Some(answer) } if answer == "Yes" => {
            return Empty.into_any_element();
        }
        Line::Card { card, answer: Some(answer) } => {
            let asked = match card {
                Card::Question { text, .. } => text,
                Card::Changes { summary, .. } => summary,
            };
            let card = v_flex()
                .py_1()
                .child(div().text_sm().text_color(muted).child(asked))
                .child(div().font_medium().child(answer));
            tied(knot(true, cx), px(10.), card)
        }
        Line::Card { card, answer: None } => open_card(chat, index, card, &folder, cx),
        Line::Changed(batch) => changed(chat, index, batch, cx),
    };
    column(content).into_any_element()
}

// Helpers leave the thread together and come back to it.
fn branch(index: usize, helpers: &[Helper], moving: bool, cx: &App) -> Div {
    let rows = helpers.iter().enumerate().map(|(number, helper)| {
        let color = cx.theme().muted_foreground;
        let (mark, state, color) = match &helper.state {
            HelperState::Waiting => {
                (knot(true, cx).into_any_element(), "Waiting for a turn".into(), color)
            }
            HelperState::Working => {
                (glow(("helper", index * 100 + number), moving, cx), "Reading".into(), color)
            }
            HelperState::Done { quotes: 0 } => {
                (knot(false, cx).into_any_element(), "Done".into(), color)
            }
            HelperState::Done { quotes } => {
                let text = format!("Done, {} checked", count(*quotes, "quote"));
                (knot(false, cx).into_any_element(), text, color)
            }
            HelperState::Failed(reason) => {
                (knot(true, cx).into_any_element(), reason.clone(), cx.theme().danger)
            }
        };
        let text = h_flex()
            .gap_2()
            .text_sm()
            .child(div().flex_none().font_medium().child(helper.name.clone()))
            .child(div().min_w_0().truncate().text_color(color).child(state));
        div()
            .relative()
            .py_1()
            .pl(BRANCH)
            .child(div().absolute().left(BRANCH - GUTTER).top(px(10.)).child(mark))
            .child(text)
    });
    let edge = div()
        .absolute()
        .left(px(4.) - GUTTER)
        .top(px(8.))
        .bottom(px(8.))
        .w(BRANCH + px(2.))
        .border_t_2()
        .border_r_2()
        .border_b_2()
        .rounded_r(px(12.))
        .border_color(cx.theme().progress_bar);
    div().relative().py_4().child(edge).children(rows)
}

fn open_card(chat: &Entity<Chat>, index: usize, card: Card, folder: &Path, cx: &App) -> Div {
    let button = |id: &'static str, answer: Answer| {
        let chat = chat.clone();
        Button::new((id, index))
            .on_click(move |_, _, cx| chat.update(cx, |chat, _| chat.answer(index, answer.clone())))
    };
    let body = v_flex().my_3().p_4().gap_3().rounded(cx.theme().radius_lg).bg(cx.theme().muted);
    let body = match card {
        Card::Question { text, choices } => {
            let choices = choices.into_iter().enumerate().map(|(number, choice)| {
                let chat = chat.clone();
                Button::new(SharedString::from(format!("choice-{index}-{number}")))
                    .outline()
                    .label(choice.clone())
                    .on_click(move |_, _, cx| {
                        let answer = Answer::Text(choice.clone());
                        chat.update(cx, |chat, _| chat.answer(index, answer));
                    })
            });
            body.child(div().font_semibold().child(text))
                .child(h_flex().flex_wrap().gap_2().children(choices))
        }
        Card::Changes { summary, changes } => {
            let rows = changes.iter().enumerate().map(|(row, change)| {
                change_row(SharedString::from(format!("change-{index}-{row}")), change, folder, cx)
            });
            body.child(div().font_semibold().child(summary))
                .child(v_flex().gap_2().children(rows))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            button("yes", Answer::Yes)
                                .primary()
                                .label(format!("Make {}", count(changes.len(), "change"))),
                        )
                        .child(button("no", Answer::No).outline().label("Don't")),
                )
        }
    };
    let hint = div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child("Or type what you'd rather have.");
    tied(glow(("card", index), false, cx), px(32.), body.child(hint))
}

fn change_row(id: SharedString, change: &Change, folder: &Path, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let row = |what: String, how: String| {
        h_flex()
            .flex_wrap()
            .gap_x_2()
            .text_sm()
            .child(div().font_medium().child(what))
            .child(div().text_color(muted).child(how))
    };
    match change {
        Change::Move { from, to } => {
            let (old, new) = (Path::new(from), Path::new(to));
            let how = match new.parent() {
                Some(parent) if new.file_name() == old.file_name() => {
                    match parent.display().to_string() {
                        top if top.is_empty() => "moves to the top folder".into(),
                        parent => format!("moves to {parent}"),
                    }
                }
                _ => format!("becomes {to}"),
            };
            row(from.clone(), how)
        }
        Change::Write { path, content } => {
            let lines = count(content.lines().count(), "line");
            let how = match folder.join(path).exists() {
                true => format!("replaces the file that's there, {lines}"),
                false => format!("is a new file, {lines}"),
            };
            v_flex().gap_1().child(row(path.clone(), how)).child(
                div()
                    .id(id)
                    .max_h(px(140.))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().background)
                    .text_xs()
                    .font_family("Menlo")
                    .child(content.clone()),
            )
        }
    }
}

fn changed(chat: &Entity<Chat>, index: usize, batch: Batch, cx: &App) -> Div {
    let chat = chat.clone();
    let muted = cx.theme().muted_foreground;
    let text = div().min_w_0().flex_1().text_sm().child(batch.summary.clone());
    let end = if batch.undone {
        div().text_sm().text_color(muted).child("Undone").into_any_element()
    } else {
        Button::new(("undo", index))
            .outline()
            .small()
            .label(format!("Undo {}", count(batch.changes.len(), "change")))
            .on_click(move |_, _, cx| chat.update(cx, |chat, cx| chat.undo(index, cx)))
            .into_any_element()
    };
    let text = if batch.undone { text.text_color(muted).line_through() } else { text };
    tied(knot(false, cx), px(14.), h_flex().py_2().gap_3().items_start().child(text).child(end))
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

fn problem(problem: Option<SharedString>, cx: &App) -> Option<impl IntoElement> {
    let color = cx.theme().danger;
    Some(LiveRegion::new("problem", problem?).assertive().text_sm().text_color(color))
}

fn name(folder: &Path) -> String {
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
}

fn count(number: usize, thing: &str) -> String {
    format!("{number} {thing}{}", if number == 1 { "" } else { "s" })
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

// Keeps still while it's the user's turn, because moving costs battery.
fn glow(id: impl Into<ElementId>, moving: bool, cx: &App) -> AnyElement {
    let color = cx.theme().progress_bar;
    let lit = move |knot: Div, strength: f32| {
        knot.shadow(vec![BoxShadow {
            color: color.opacity(0.6 * strength),
            offset: point(px(0.), px(0.)),
            blur_radius: px(10.),
            spread_radius: px(4. * strength),
            inset: false,
        }])
    };
    let knot = knot(false, cx);
    if !moving {
        return lit(knot, 0.8).into_any_element();
    }
    let breathe = Animation::new(Duration::from_millis(1600)).repeat();
    knot.with_animation(id, breathe, move |knot, time| {
        lit(knot, (time * std::f32::consts::PI).sin())
    })
    .into_any_element()
}
