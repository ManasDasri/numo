use std::{path::Path, time::Duration};

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, TitleBar,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    clipboard::Clipboard,
    h_flex,
    input::{Input, InputState, Textarea},
    live_region::LiveRegion,
    message_scroller::MessageScroller,
    popover::Popover,
    progress::ProgressCircle,
    select::Select,
    switch::Switch,
    text::{TextView, TextViewStyle},
    v_flex,
};
use gpui_kit::{prelude::FluentBuilder as _, *};
use numo_core::{
    About, Answer, Batch, Bot, CHATGPT, Card, Change, EFFORTS, Helper, HelperState, KINDS, Limit,
    Line, Look, MODELS, Memory, PROVIDERS, SKILLS, Status, claude_code::Account, now,
};

use crate::{
    AddFolder, NewBot, Stop, UseKey,
    call::{Call, Phase, ROW},
    call_orb,
    chat::{Chat, Editing, OpenBot, Stage},
    face::{COLORS, SHAPES, color_name, face, ink, shape_name},
};

const COLUMN: Pixels = px(760.);
const HEADER: Pixels = px(52.);
// The height the call takes at the top of the chat when it's shown large.
const STAGE: Pixels = px(452.);
pub const PILL: Pixels = px(999.);
const IDEAS: [&str; 3] = [
    "What's in here, and what needs my attention?",
    "Sort these files into sensible folders",
    "Pull the key facts into one spreadsheet",
];
const CODE_IDEAS: [&str; 3] = [
    "Explain how this project fits together",
    "Find a bug and show me the fix",
    "What's missing from the README?",
];
// The team that lights up along the bottom of the welcome screen, after Numo.
const TEAM: [Look; 8] = [
    Look { shape: 1, color: 4 },
    Look { shape: 2, color: 2 },
    Look { shape: 3, color: 7 },
    Look { shape: 4, color: 1 },
    Look { shape: 5, color: 6 },
    Look { shape: 8, color: 5 },
    Look { shape: 7, color: 8 },
    Look { shape: 6, color: 3 },
];

// Where the large call sits, under the header.
fn on_stage() -> Div {
    v_flex().absolute().top(HEADER + px(8.)).left_0().right_0().px_4().gap_3().items_center()
}

fn ended_call(open: &OpenBot, seconds: u64) -> impl IntoElement {
    let orb = ("call-orb", open.bot.id as usize);
    on_stage()
        .child(call_orb::call_orb(orb, open.bot.look, call_orb::Phase::Ended, 0.).seconds(seconds))
}

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = window.viewport_size().width;
        let tall = window.viewport_size().height >= px(720.);
        let ready = self.stage == Stage::Ready || self.stage == Stage::Checking;
        let body = if !self.started || !ready {
            self.welcome(cx).into_any_element()
        } else {
            let jobs = self.open.values().filter(|open| open.working);
            let helpers = active_helpers(jobs.map(|open| (&open.bot, open.lines.as_slice())));
            let making = self.editing.as_ref().filter(|editing| editing.id.is_none());
            let main = match (making, self.current()) {
                _ if self.account => self.account_view(cx).into_any_element(),
                _ if self.library.is_some() => self
                    .library_view(self.library.unwrap_or(0), window.viewport_size(), cx)
                    .into_any_element(),
                (Some(editing), _) => {
                    self.form(editing, window.viewport_size(), cx).into_any_element()
                }
                (None, Some(open)) => {
                    self.conversation(open, &helpers, tall, cx).into_any_element()
                }
                (None, None) => {
                    centered(v_flex().pt(HEADER).children(problem(self.problem.clone(), cx)))
                        .into_any_element()
                }
            };
            let side = match (self.settings(), self.current()) {
                _ if self.account => None,
                (Some(editing), Some(open)) => Some(self.settings_panel(editing, open, cx)),
                (None, Some(open)) if self.details => {
                    let editing = self.memory_edit.as_ref();
                    Some(details_panel(open, open.bot.id == self.lead, &self.memories, editing, cx))
                }
                _ => None,
            };
            h_flex()
                .size_full()
                .items_stretch()
                // In a narrow window the list of bots steps aside for the form or a panel.
                .when(
                    width >= px(980.)
                        || (making.is_none() && side.is_none() && self.library.is_none()),
                    |row| row.child(self.sidebar(&helpers, cx)),
                )
                .child(div().flex_1().min_w_0().child(main))
                .children(side)
                .into_any_element()
        };
        div()
            .relative()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::new_bot))
            .on_action(cx.listener(Self::add_folder))
            .on_action(cx.listener(Self::stop))
            .on_action(cx.listener(Self::use_plan))
            .on_action(cx.listener(Self::enter_key))
            // Moves the window. The panes are drawn over it.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .child(TitleBar::new().h(HEADER).bg(transparent_black())),
            )
            .child(div().relative().size_full().child(body))
    }
}

impl Chat {
    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.stage {
            Stage::NoClaudeCode => {
                "Numo runs on Claude Code. Install it, then come back here and Numo will notice."
            }
            Stage::SigningIn => "Finish in your browser. Numo carries on by itself.",
            Stage::EnterKey => {
                "It's kept in this Mac's keychain. Numo stops at $5 a run, plus $1 for each helper."
            }
            _ => "Your own team of bots, working on your Mac.",
        };
        let wide =
            |id, label| Button::new(id).label(label).large().h(px(42.)).w(px(300.)).rounded(PILL);
        let back = |chat: &mut Self,
                    _: &ClickEvent,
                    window: &mut Window,
                    cx: &mut Context<Self>| { chat.cancel_sign_in(window, cx) };
        let actions = match self.stage {
            Stage::Checking => vec![],
            Stage::NoClaudeCode => vec![
                wide("install", "Get Claude Code")
                    .primary()
                    .on_click(|_, _, cx| cx.open_url("https://code.claude.com/docs/en/setup")),
            ],
            Stage::SignedOut => vec![
                wide("sign-in", "Sign in with Claude Code")
                    .primary()
                    .on_click(cx.listener(|chat, _, window, cx| chat.sign_in(window, cx))),
                wide("enter-key", "Use an API key").on_click(
                    cx.listener(|chat, _, window, cx| chat.enter_key(&UseKey, window, cx)),
                ),
            ],
            Stage::SigningIn => vec![wide("cancel", "Cancel").on_click(cx.listener(back))],
            Stage::EnterKey => vec![
                wide("save-key", "Use this key")
                    .primary()
                    .on_click(cx.listener(|chat, _, window, cx| chat.save_key(window, cx))),
                wide("no-key", "Cancel").on_click(cx.listener(back)),
            ],
            Stage::Ready => vec![
                wide("start", "Get started")
                    .primary()
                    .on_click(cx.listener(|chat, _, window, cx| chat.get_started(window, cx))),
            ],
        };
        let note = match self.stage {
            Stage::SignedOut => {
                "Sign-in is on Anthropic's own page. Your chats are kept on this Mac, encrypted. What a bot reads goes to Claude."
            }
            Stage::Ready => "You're already signed in.",
            _ => "",
        };
        // Numo's core lights up, then its team's do, one after another. While Numo checks the
        // sign-in its core breathes instead.
        let still = cx.reduce_motion();
        let numo = face(Look::default(), px(96.)).follow_mouse();
        let numo = match self.stage {
            _ if still => numo.into_any_element(),
            Stage::Checking => numo.thinking("numo-checking"),
            _ => numo.lighting("numo-lights", 0),
        };
        let team = TEAM.iter().enumerate().map(|(index, &look)| {
            let bot = face(look, px(38.)).follow_mouse();
            if still {
                bot.into_any_element()
            } else {
                bot.lighting(("team", index), 650 + 110 * index as u64)
            }
        });
        let team = h_flex()
            .absolute()
            .bottom(px(56.))
            .w_full()
            .justify_center()
            .gap(px(22.))
            .when(self.stage != Stage::Checking, |row| row.children(team));
        // A soft light behind Numo, from its own glow.
        let light = div().absolute().size(px(200.)).rounded_full().shadow(vec![BoxShadow {
            color: cx.theme().foreground.opacity(0.07),
            offset: point(px(0.), px(0.)),
            blur_radius: px(120.),
            spread_radius: px(40.),
            inset: false,
        }]);
        let muted = cx.theme().muted_foreground;
        let card = v_flex()
            .w(px(360.))
            .items_center()
            .text_center()
            .child(
                div()
                    .size(px(120.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(light)
                    .child(numo),
            )
            .child(div().pt_5().text_size(px(34.)).font_semibold().child("Numo"))
            .child(div().pt_1().pb_6().text_color(muted).child(body))
            .when(self.stage == Stage::EnterKey, |card| {
                card.child(
                    div().w(px(300.)).pb_3().child(Input::new(&self.key).aria_label("API key")),
                )
            })
            .child(v_flex().gap_2().children(actions))
            .child(div().pt_4().h(px(40.)).text_xs().text_color(muted).child(note))
            .children(problem(self.problem.clone(), cx));
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_move(cx.listener(|_, _, _, cx| cx.notify()))
            .child(v_flex().size_full().items_center().justify_center().child(card))
            .child(team)
    }

    fn sidebar(&self, helpers: &[Assignment], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let helper =
            |id| helpers.iter().find(|a| a.helper.bot_id == Some(id)).map(|a| &a.helper.state);
        let busy = |id| self.open.get(&id).is_some_and(|open| open.working) || helper(id).is_some();
        // Up top: the lead, then whoever is working. Three at most.
        let mut stage: Vec<i64> =
            self.bots.iter().map(|bot| bot.id).filter(|id| *id == self.lead).collect();
        stage.extend(self.bots.iter().map(|bot| bot.id).filter(|id| *id != self.lead && busy(*id)));
        stage.truncate(3);
        let tiles = stage
            .iter()
            .filter_map(|id| self.bots.iter().find(|bot| bot.id == *id))
            .map(|bot| self.bot_tile(bot, busy(bot.id), cx))
            .collect::<Vec<_>>();
        let rows = self
            .bots
            .iter()
            .filter(|bot| !stage.contains(&bot.id))
            .map(|bot| self.bot_row(bot, helper(bot.id), cx))
            .collect::<Vec<_>>();
        let alone = self.bots.len() < 2 && self.editing.is_none();
        v_flex()
            .w(px(272.))
            .flex_none()
            .bg(cx.theme().sidebar)
            .child(
                h_flex()
                    .h(HEADER)
                    .flex_none()
                    .px_3()
                    .justify_end()
                    .gap_1()
                    // On the right, since the window's own buttons take the left.
                    .when(!self.usage.is_empty(), |header| header.child(self.usage_meter(cx)))
                    .child(
                        Button::new("new-bot")
                            .ghost()
                            .icon(IconName::Plus)
                            .rounded(PILL)
                            .tooltip("New bot")
                            .on_click(
                                cx.listener(|chat, _, window, cx| {
                                    chat.new_bot(&NewBot, window, cx)
                                }),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id("bots")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .pb_3()
                    .gap(px(2.))
                    .overflow_y_scroll()
                    .when(!tiles.is_empty(), |list| {
                        list.child(h_flex().gap_1().pb_2().children(tiles))
                    })
                    .children(rows)
                    .when(alone, |list| {
                        list.child(
                            div().p_3().child(
                                Button::new("first-bot")
                                    .w_full()
                                    .rounded(PILL)
                                    .label("Add your first bot")
                                    .on_click(cx.listener(|chat, _, window, cx| {
                                        chat.new_bot(&NewBot, window, cx)
                                    })),
                            ),
                        )
                    }),
            )
            .child(self.account_row(cx))
    }

    // Where the user picks how calls sound.
    pub fn voice(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let chat = cx.entity();
        Popover::new("voice")
            .anchor(Anchor::BottomRight)
            .trigger(Button::new("voice").ghost().rounded(PILL).size(px(34.)).icon(assets::IconName::AudioLines).tooltip("Voice"))
            .content(move |_, _, cx| {
                let this = chat.read(cx);
                let muted = cx.theme().muted_foreground;
                let using = this.voice_key.is_some();
                let (problem, input) = (this.voice_problem.clone(), this.voice_input.clone());
                let (save, forget, test) = (chat.clone(), chat.clone(), chat.clone());
                let can_test = this.call.as_ref().is_some_and(|call| !call.muted && !call.ringing
                    && !call.waiting && call.trouble.is_none() && matches!(call.phase(), Phase::Listening)
                    && this.open.get(&call.bot).is_some_and(|open| open.job.is_some()));
                let about = if using {
                    "Pick a voice to hear it. Each reply's text is sent to ElevenLabs to be spoken. Mic audio stays on this Mac."
                } else {
                    "Replies are read by your Mac. For a more natural voice, make an ElevenLabs key with Text to Speech set to Access and Voices set to Read, and paste it here. Each reply's text is then sent to ElevenLabs. Mic audio stays on this Mac."
                };
                let choice = if using {
                    let loading = this.voices.is_empty() && problem.is_none();
                    v_flex()
                        .gap_2()
                        .when(loading, |list| {
                            list.child(div().text_xs().text_color(muted).child("Getting your voices…"))
                        })
                        .when(!this.voices.is_empty(), |list| list.child(drum(&chat, this, cx)))
                        .child(
                            Button::new("forget-voice")
                                .outline()
                                .label("Use the Mac's voice")
                                .on_click(move |_, _, cx| {
                                    forget.update(cx, |chat, cx| chat.forget_voice_key(cx))
                                }),
                        )
                        .into_any_element()
                } else {
                    v_flex()
                        .gap_2()
                        .child(Input::new(&input).aria_label("ElevenLabs key"))
                        .child(
                            Button::new("save-voice")
                                .primary()
                                .label("Use ElevenLabs")
                                .on_click(move |_, window, cx| {
                                    save.update(cx, |chat, cx| chat.save_voice_key(window, cx))
                                }),
                        )
                        .into_any_element()
                };
                v_flex()
                    .w(px(280.))
                    .p_1()
                    .gap_3()
                    .child(Button::new("test-mic").outline().label("Test microphone")
                        .disabled(!can_test)
                        .tooltip("Try a phrase without sending it to your bot")
                        .on_click(move |_, _, cx| test.update(cx, |chat, cx| chat.check_mic(cx))))
                    .child(div().text_sm().font_medium().child("Reply voice"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(about),
                    )
                    .child(choice)
                    .children(problem.map(|problem| {
                        div().text_xs().text_color(cx.theme().danger).child(problem)
                    }))
            })
    }

    // The most-used limit as a ring, which opens all of them.
    fn usage_meter(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let most = self.usage.iter().flat_map(|(_, limits)| limits).map(used);
        let most = most.fold(0., f32::max);
        let color = usage_color(most, cx);
        let shown = self.usage.clone();
        Popover::new("usage")
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new("usage-meter")
                    .ghost()
                    .small()
                    .rounded(PILL)
                    .accessibility_label("Usage")
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(
                                ProgressCircle::new("most")
                                    .xsmall()
                                    .color(color)
                                    .value(most * 100.),
                            )
                            .child(div().text_xs().child(format!("{:.0}%", most * 100.))),
                    ),
            )
            .content(move |_, _, cx| div().w(px(248.)).p_1().child(usage(shown.clone(), cx)))
    }

    // A big face with its name, for the bots up top.
    fn bot_tile(
        &self,
        bot: &Bot,
        working: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = bot.id;
        let current = self.current == Some(id)
            && !self.account
            && self.editing.as_ref().is_none_or(|e| e.id.is_some());
        let asking = self.open.get(&id).is_some_and(|open| open.working && open.asking().is_some());
        let avatar = face(bot.look, px(52.));
        let avatar = if working && !asking { avatar.hopping() } else { avatar };
        v_flex()
            .id(("tile", id as usize))
            .test_support()
            .role(Role::Button)
            .aria_label(bot.name.clone())
            .tab_index(0)
            .w(px(82.))
            .flex_none()
            .items_center()
            .gap_1p5()
            .pt_3()
            .pb_2()
            .px_1()
            .rounded(px(16.))
            .cursor_pointer()
            .when(current, |tile| tile.bg(cx.theme().sidebar_accent))
            .hover(|tile| tile.bg(cx.theme().sidebar_accent))
            .focus_visible(|tile| tile.border_2().border_color(cx.theme().ring))
            .on_click(cx.listener(move |chat, _, window, cx| chat.open_bot(id, window, cx)))
            .child(avatar)
            .child(
                h_flex()
                    .max_w_full()
                    .gap_1()
                    .child(
                        div().min_w_0().truncate().text_sm().font_medium().child(bot.name.clone()),
                    )
                    .when(asking, |name| {
                        name.child(div().flex_none().size_1p5().rounded_full().bg(cx.theme().ring))
                    }),
            )
    }

    fn bot_row(
        &self,
        bot: &Bot,
        helper: Option<&HelperState>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = bot.id;
        let open = self.open.get(&id).filter(|open| open.working);
        let asking = open.is_some_and(|open| open.asking().is_some());
        let (latest, hopping): (SharedString, bool) = match (open, helper) {
            (Some(open), _) => (open.doing(), !asking),
            (_, Some(HelperState::Working)) => ("Reading".into(), true),
            (_, Some(HelperState::Waiting)) => ("Waiting for a turn".into(), false),
            _ if !bot.latest.is_empty() => (bot.latest.clone().into(), false),
            _ if id == self.lead => ("Runs your team".into(), false),
            _ => ("Ready for a job".into(), false),
        };
        let when = if bot.latest.is_empty() { String::new() } else { ago(now() - bot.updated) };
        let avatar = face(bot.look, px(40.));
        let avatar = if hopping { avatar.hopping() } else { avatar };
        let muted = cx.theme().muted_foreground;
        let current = self.current == Some(id)
            && !self.account
            && self.editing.as_ref().is_none_or(|e| e.id.is_some());
        h_flex()
            .id(("bot", id as usize))
            .test_support()
            .role(Role::Button)
            .aria_label(bot.name.clone())
            .tab_index(0)
            .p_2()
            .gap_3()
            .rounded(px(14.))
            .cursor_pointer()
            .when(current, |row| row.bg(cx.theme().sidebar_accent))
            .hover(|row| row.bg(cx.theme().sidebar_accent))
            .focus_visible(|row| row.border_2().border_color(cx.theme().ring))
            .on_click(cx.listener(move |chat, _, window, cx| chat.open_bot(id, window, cx)))
            .child(avatar)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_medium()
                                    .child(bot.name.clone()),
                            )
                            .when(id == self.lead, |row| {
                                row.child(div().text_xs().text_color(muted).child("Main"))
                            })
                            .child(div().text_xs().text_color(muted).child(when)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .truncate()
                            .map(|text| match asking {
                                true => text.font_medium(),
                                false => text.text_color(muted),
                            })
                            .child(latest),
                    ),
            )
            .when(asking, |row| row.child(div().size_2().rounded_full().bg(cx.theme().ring)))
    }

    fn conversation(
        &self,
        open: &OpenBot,
        helpers: &[Assignment],
        tall: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chat = cx.entity();
        let messages = MessageScroller::new("messages", self.scroller.clone(), move |ix, _, cx| {
            line(&chat, ix, cx)
        })
        .with_row_style(StyleRefinement::default().p_0())
        .size_full();
        let tasks = helpers
            .iter()
            .filter(|a| a.helper.bot_id == Some(open.bot.id))
            .enumerate()
            .map(|(i, task)| task.row(i, cx))
            .collect::<Vec<_>>();
        let messages = if open.lines.is_empty() && tasks.is_empty() {
            greeting(open, open.bot.id == self.lead, cx).into_any_element()
        } else {
            messages.into_any_element()
        };
        let call = self.call.as_ref().filter(|call| call.bot == open.bot.id);
        let footer = v_flex()
            .gap_2()
            .pb_4()
            .children(problem(
                open.problem.clone().or(self.problem.clone().filter(|_| self.settings().is_none())),
                cx,
            ))
            .child(self.composer(open, cx));
        // On a call the call bar shows what the bot is doing, so it isn't shown twice.
        let on_call = call.is_some();
        // A card needs its click, so the call makes room for it.
        let stage = tall && !self.call_small && open.asking().is_none();
        let ended = self
            .ended
            .as_ref()
            .filter(|(bot, ..)| stage && !on_call && *bot == open.bot.id)
            .map(|(_, seconds, _)| ended_call(open, *seconds));
        let room = match (stage, on_call || ended.is_some()) {
            (true, true) => STAGE,
            (false, true) => px(72.),
            _ => px(0.),
        };
        v_flex()
            .relative()
            .size_full()
            .child(header(open, self.details, self.settings().is_some(), cx))
            // The call floats over the top of the chat, so the messages start below it.
            .child(div().flex_1().min_h_0().pt(room).child(messages))
            .when(!tasks.is_empty(), |pane| {
                pane.child(centered(
                    v_flex()
                        .id("assignments")
                        .gap_2()
                        .max_h(px(148.))
                        .overflow_y_scroll()
                        .children(tasks),
                ))
            })
            .child(centered(if on_call {
                div().h_2().into_any_element()
            } else {
                status(open, cx)
            }))
            .child(centered(footer))
            .children(call.map(|call| self.call_bar(call, open, stage, cx)))
            .children(ended)
            .into_any_element()
    }

    fn composer(&self, open: &OpenBot, cx: &mut Context<Self>) -> AnyElement {
        let empty = self.composer.read(cx).value().trim().is_empty();
        let on_call = self.call.as_ref().is_some_and(|call| call.bot == open.bot.id);
        let button = Button::new("send").primary().rounded(PILL);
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
        let folder = Button::new("add-folder")
            .ghost()
            .rounded(PILL)
            .icon(IconName::Plus)
            .tooltip(if open.bot.folder.is_some() { "Change folder" } else { "Add a folder" })
            .on_click(cx.listener(|chat, _, window, cx| chat.add_folder(&AddFolder, window, cx)));
        let talk = Button::new("talk")
            .ghost()
            .rounded(PILL)
            .icon(assets::IconName::Phone)
            .tooltip(format!("Call {}", open.bot.name))
            .on_click(cx.listener(|chat, _, _, cx| chat.start_call(cx)));
        let label = format!("Message {}", open.bot.name);
        h_flex()
            .items_end()
            .gap_1()
            .p(px(6.))
            .rounded(px(24.))
            .border_1()
            .border_color(cx.theme().border)
            .child(level(folder))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Textarea::new(&self.composer).appearance(false).aria_label(label)),
            )
            .when(empty && !on_call, |bar| bar.child(level(talk)))
            .child(level(button))
            .into_any_element()
    }

    // On a call the chat stays in view and the call floats just under the header: the bot, what's
    // happening, and the controls.
    fn call_bar(
        &self,
        call: &Call,
        open: &OpenBot,
        stage: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let (popover, border) = (theme.popover, theme.border);
        let heard = call.caption();
        let speaking = matches!(call.phase(), Phase::Speaking);
        let quiet = call.muted || call.trouble.is_some() || open.job.is_none();
        let (status, caption): (SharedString, String) = if call.ringing {
            ("Calling…".into(), String::new())
        } else if open.job.is_none() {
            ("Demo".into(), "This bot is only a demo, so it can't hear you or answer.".into())
        } else if let Some(trouble) = &call.trouble {
            ("Can't hear you".into(), format!("{trouble} Tap {} to try again.", open.bot.name))
        } else if call.muted {
            ("Muted".into(), "Unmute when you want to talk.".into())
        } else if let Some(result) = &call.mic_check {
            let caption = if !heard.is_empty() {
                latest(&heard)
            } else if !result.is_empty() {
                latest(result)
            } else {
                "Say a few words. Nothing will be sent.".into()
            };
            ("Mic test".into(), caption)
        } else if speaking {
            ("Speaking".into(), "Talk or tap the bot to cut in.".into())
        } else if call.reviewing() {
            (
                "Checking words".into(),
                if heard.is_empty() { "Listening for speech…".into() } else { latest(&heard) },
            )
        } else if !heard.is_empty() {
            ("Listening".into(), latest(&heard))
        } else if call.waiting {
            let steps = &open.bot.plan.steps;
            let at = steps.iter().position(|step| step.status == Status::Doing);
            let caption = match at {
                Some(at) => format!("Step {} of {}. Talk to add to the job.", at + 1, steps.len()),
                None => "Talk to add to the job.".into(),
            };
            (open.doing(), caption)
        } else {
            let mut hint = if call.enhanced() {
                "Checked on this Mac"
            } else if call.local_only {
                "Getting ready to listen…"
            } else {
                "Mac dictation"
            }
            .to_owned();
            if !call.audio.echo_cancelled() {
                hint += " Headphones work best with this mic.";
            }
            if call.by_words.is_some() {
                hint += " Pauses go by your words alone right now.";
            }
            ("Listening".into(), hint)
        };
        let busy = call.waiting || speaking;
        let bot = face(open.bot.look, px(34.));
        // The core breathes while the bot works or talks, unless the Mac is set to reduce motion.
        let bot = if busy && !cx.reduce_motion() {
            bot.thinking(("call-bot", open.bot.id as usize))
        } else {
            bot.into_any_element()
        };
        let seconds = call.started.elapsed().as_secs();
        let line = div()
            .text_color(muted)
            .truncate()
            .when((!heard.is_empty() || call.mic_check.is_some()) && !quiet && !speaking, |line| {
                line.text_ellipsis_start()
            })
            .child(caption);
        // A fixed width keeps the captions still while each dot follows the active speaker.
        let level = if cx.reduce_motion() { 0. } else { call.voice_level() };
        let tint = ink(open.bot.look, cx);
        let dots = h_flex().flex_none().h(px(16.)).gap(px(3.)).children(
            [0.34, 0.72, 1., 0.72, 0.34].map(|weight| {
                div()
                    .w(px(4.))
                    .h(px(4. + 12. * weight * level))
                    .rounded_full()
                    .bg(tint.opacity(0.55 + 0.45 * weight))
            }),
        );
        let control = |button: Button| button.rounded(PILL).size(px(34.));
        let mute = control(Button::new("mute"))
            .map(|button| if call.muted { button.primary() } else { button.ghost() })
            .icon(if call.muted { assets::IconName::MicOff } else { assets::IconName::Mic })
            .tooltip(if call.muted { "Unmute" } else { "Mute" })
            .disabled(open.job.is_none())
            .on_click(cx.listener(|chat, _, _, cx| chat.toggle_mute(cx)));
        // Sends what's been said without waiting for a pause, for anyone who pauses a lot.
        let send =
            (!heard.is_empty() && !speaking && !quiet && call.mic_check.is_none()).then(|| {
                control(Button::new("send-now"))
                    .primary()
                    .icon(IconName::ArrowUp)
                    .tooltip("Send now")
                    .on_click(cx.listener(|chat, _, _, cx| chat.send_now(cx)))
            });
        // Solid red, like hanging up a phone, the same in light and dark.
        let hang_up = ButtonCustomVariant::new(cx)
            .foreground(white())
            .hover(black().opacity(0.12))
            .active(black().opacity(0.2));
        let end = div().rounded_full().bg(rgb(0xE5484D)).child(
            Button::new("end-call")
                .custom(hang_up)
                .rounded(PILL)
                .h(px(34.))
                .px_3()
                .child(Icon::empty().path(crate::HANG_UP).size_5().text_color(white()))
                .tooltip("End call")
                .on_click(cx.listener(|chat, _, _, cx| chat.end_call(cx))),
        );
        let resize = control(Button::new("resize-call"))
            .ghost()
            .icon(if stage { IconName::ChevronUp } else { IconName::ChevronDown })
            .tooltip(if stage { "Make the call smaller" } else { "Make the call bigger" })
            .on_click(cx.listener(move |chat, _, _, cx| {
                chat.call_small = stage;
                cx.notify();
            }));
        let voice = if call.mic_check.is_some() {
            Button::new("finish-mic-test")
                .rounded(PILL)
                .outline()
                .label("Done")
                .on_click(cx.listener(|chat, _, _, cx| chat.check_mic(cx)))
                .into_any_element()
        } else {
            self.voice(cx).into_any_element()
        };
        if stage {
            let phase = if call.ringing {
                call_orb::Phase::Ringing
            } else if quiet {
                call_orb::Phase::Muted
            } else if speaking {
                call_orb::Phase::Speaking
            } else if (call.waiting || call.reviewing()) && heard.is_empty() {
                call_orb::Phase::Thinking
            } else {
                call_orb::Phase::Listening
            };
            let orb = ("call-orb", open.bot.id as usize);
            let picture = div()
                .id("call-bot")
                .cursor_pointer()
                .child(
                    call_orb::call_orb(orb, open.bot.look, phase, call.voice_level())
                        .status(status)
                        .when(!call.ringing, |orb| orb.seconds(seconds)),
                )
                .on_click(cx.listener(|chat, _, _, cx| chat.interrupt(cx)));
            let controls = h_flex()
                .gap_1()
                .p(px(5.))
                .rounded_full()
                .bg(popover)
                .border_1()
                .border_color(border)
                .child(resize)
                .child(mute)
                .children(send)
                .child(voice)
                .child(end);
            return on_stage()
                .child(picture)
                .child(line.h(px(20.)).max_w(px(520.)).text_sm())
                .child(controls)
                .into_any_element();
        }
        let pill = h_flex()
            .id("call")
            .w_full()
            .max_w(px(560.))
            .gap_3()
            .p(px(6.))
            .pl(px(8.))
            .rounded(px(26.))
            .bg(popover)
            .border_1()
            .border_color(border)
            .shadow_lg()
            .child(
                div()
                    .id("call-bot")
                    .flex_none()
                    .cursor_pointer()
                    .child(bot)
                    .on_click(cx.listener(|chat, _, _, cx| chat.interrupt(cx))),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .child(
                        h_flex()
                            .gap_2()
                            .when(!quiet, |row| row.child(dots))
                            .child(LiveRegion::new("call-status", status).font_medium().truncate())
                            .child(div().text_xs().text_color(muted).child(format!(
                                "{}:{:02}",
                                seconds / 60,
                                seconds % 60
                            ))),
                    )
                    .child(line),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .children(send)
                    .child(mute)
                    .child(voice)
                    .when(self.call_small, |row| row.child(resize))
                    .child(end),
            );
        div()
            .absolute()
            .top(HEADER + px(8.))
            .left_0()
            .right_0()
            .px_4()
            .flex()
            .justify_center()
            .child(pill)
            .into_any_element()
    }

    fn settings_panel(
        &self,
        editing: &Editing,
        open: &OpenBot,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let bot = &open.bot;
        let (id, leads) = (bot.id, bot.id == self.lead);
        let (shapes, colors, skills) = self.pickers(editing, px(24.), px(16.), cx);
        // Four shapes across, five colours across.
        let across = px(150.);
        let unnamed = self.name.read(cx).value().trim().is_empty();
        let muted = cx.theme().muted_foreground;
        let title = h_flex()
            .justify_between()
            .child(div().text_lg().font_semibold().child("Settings"))
            .child(
                Button::new("close-settings")
                    .ghost()
                    .small()
                    .rounded(PILL)
                    .icon(IconName::Close)
                    .accessibility_label("Close settings")
                    .tooltip("Close")
                    .on_click(cx.listener(|chat, _, window, cx| chat.close_form(window, cx))),
            );
        let look = h_flex().gap_4().child(face(editing.look, px(64.)).follow_mouse()).child(
            v_flex()
                .gap_1()
                .child(h_flex().w(across).flex_wrap().gap(px(1.)).children(shapes))
                .child(h_flex().w(px(146.)).flex_wrap().gap(px(1.)).children(colors)),
        );
        let save = h_flex()
            .gap_2()
            .child(
                Button::new("cancel-settings")
                    .flex_1()
                    .rounded(PILL)
                    .label("Cancel")
                    .on_click(cx.listener(|chat, _, window, cx| chat.close_form(window, cx))),
            )
            .child(
                Button::new("save-settings")
                    .primary()
                    .flex_1()
                    .rounded(PILL)
                    .label("Save")
                    .disabled(unnamed)
                    .on_click(cx.listener(|chat, _, window, cx| chat.save_bot(window, cx))),
            );
        let folder = open.job.as_ref().map(|job| job.folder());
        let label = bot.folder.as_deref().map_or("Its own files".into(), name);
        let small = |id: &'static str| Button::new(id).outline().small().rounded(PILL);
        // These act at once, so they sit apart from what Save keeps.
        let work = v_flex()
            .gap_3()
            .mt_2()
            .pt_4()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                Switch::new("ask-first")
                    .checked(bot.ask_first)
                    .label("Ask before changing files")
                    .on_click(cx.listener(|chat, ask, _, _| chat.set_ask_first(*ask))),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .children(folder.map(|folder| {
                        small("show-folder")
                            .icon(IconName::Folder)
                            .label(label)
                            .tooltip("Show in Finder")
                            .on_click(move |_, _, cx| cx.reveal_path(&folder))
                    }))
                    .child(small("change-folder").label("Change folder").on_click(
                        cx.listener(|chat, _, window, cx| chat.add_folder(&AddFolder, window, cx)),
                    )),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("It can also use these folders."),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .children(bot.more_folders.iter().enumerate().map(|(i, folder)| {
                                let gone = folder.clone();
                                Button::new(("more-folder", i))
                                    .outline()
                                    .small()
                                    .rounded(PILL)
                                    .icon(IconName::Close)
                                    .label(name(folder))
                                    .tooltip(format!("Stop using {}", folder.display()))
                                    .on_click(cx.listener(move |chat, _, _, _| {
                                        chat.remove_more_folder(&gone)
                                    }))
                            }))
                            .child(
                                small("add-more-folder")
                                    .icon(IconName::Plus)
                                    .label("Add a folder")
                                    .on_click(cx.listener(|chat, _, window, cx| {
                                        chat.add_more_folders(window, cx)
                                    })),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .when(!leads, |row| {
                        row.child(
                            small("make-lead")
                                .label("Make main bot")
                                .tooltip("It brings in your other bots and checks their work")
                                .on_click(
                                    cx.listener(move |chat, _, _, cx| chat.make_lead(id, cx)),
                                ),
                        )
                        .child(
                            Button::new("remove-bot")
                                .ghost()
                                .small()
                                .rounded(PILL)
                                .label("Remove")
                                .on_click(cx.listener(move |chat, _, window, cx| {
                                    chat.forget(id, window, cx)
                                })),
                        )
                    })
                    .when(leads, |row| {
                        row.child(
                            div().text_sm().text_color(muted).child("Main bot, runs your team"),
                        )
                    }),
            )
            .when(leads, |work| work.child(self.routing(cx)));
        let body = v_flex()
            .id("settings-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_5()
            .pb_5()
            .gap_4()
            .child(look)
            .child(field("Name", Input::new(&self.name).aria_label("Name")))
            .child(field("What it does", Textarea::new(&self.role).aria_label("What it does")))
            .child(field("Soul", Textarea::new(&self.soul).aria_label("Soul")))
            .child(self.brain(editing, cx))
            .child(field("Skills for code", h_flex().flex_wrap().gap_2().children(skills)))
            .child(work);
        // Save stays in view however short the window is.
        let footer = v_flex()
            .flex_none()
            .gap_2()
            .px_5()
            .py_3()
            .border_t_1()
            .border_color(cx.theme().border)
            .children(problem(self.problem.clone(), cx))
            .child(save);
        v_flex()
            .id("settings")
            .w(px(320.))
            .flex_none()
            .bg(cx.theme().sidebar)
            .child(div().flex_none().px_5().pt_5().pb_4().child(title))
            .child(body)
            .child(footer)
    }

    // Which AI the main bot's helpers think with, for each kind of task it hands out.
    fn routing(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = KINDS.iter().zip(&self.routes).map(|((_, label), pick)| {
            h_flex().gap_3().child(div().w(px(84.)).flex_none().text_sm().child(*label)).child(
                div().flex_1().min_w_0().child(Select::new(pick).accessibility_label(*label)),
            )
        });
        v_flex()
            .gap_2()
            .child(div().text_sm().font_medium().child("Helpers think with"))
            .child(
                div().text_xs().text_color(cx.theme().muted_foreground).child(
                    "When this bot hands out a task, it goes to the AI picked for its kind.",
                ),
            )
            .children(rows)
    }

    // Which AI the bot thinks with, which of its models, and how hard. Codex runs ChatGPT.
    fn brain(&self, editing: &Editing, cx: &mut Context<Self>) -> impl IntoElement {
        let providers = PROVIDERS.map(|(id, name)| {
            Button::new(id)
                .xsmall()
                .rounded(PILL)
                .label(name)
                .map(
                    |button| if editing.provider == id { button.primary() } else { button.ghost() },
                )
                .on_click(
                    cx.listener(move |chat, _, window, cx| chat.choose_provider(id, window, cx)),
                )
        });
        let label = h_flex()
            .justify_between()
            .child(div().text_sm().font_medium().child("Model and effort"))
            .child(h_flex().gap_1().children(providers));
        let note = |text: &'static str| {
            div().flex_1().min_w_0().text_sm().text_color(cx.theme().muted_foreground).child(text)
        };
        let row = match (editing.provider, self.chatgpt) {
            (CHATGPT, Account::NotInstalled) => {
                h_flex()
                    .gap_2()
                    .child(note("ChatGPT bots need Codex."))
                    .child(Button::new("get-codex").rounded(PILL).label("Get Codex").on_click(
                        |_, _, cx| cx.open_url("https://developers.openai.com/codex/cli"),
                    ))
                    .into_any_element()
            }
            (CHATGPT, Account::SignedOut) if self.chatgpt_signing_in() => h_flex()
                .gap_2()
                .child(note("Finish sign-in in your browser."))
                .child(
                    Button::new("cancel-chatgpt")
                        .accessibility_label("Cancel ChatGPT sign-in")
                        .rounded(PILL)
                        .label("Cancel")
                        .on_click(cx.listener(|chat, _, _, cx| chat.cancel_chatgpt_sign_in(cx))),
                )
                .into_any_element(),
            (CHATGPT, Account::SignedOut) => Button::new("chatgpt-sign-in")
                .w_full()
                .rounded(PILL)
                .label("Continue with ChatGPT")
                .on_click(cx.listener(|chat, _, window, cx| chat.sign_in_chatgpt(window, cx)))
                .into_any_element(),
            _ => h_flex()
                .gap_2()
                .child(div().flex_1().child(Select::new(&self.model).accessibility_label("Model")))
                .child(
                    div().flex_1().child(Select::new(&self.effort).accessibility_label("Effort")),
                )
                .into_any_element(),
        };
        v_flex().w_full().gap_1p5().child(label).child(row)
    }

    // The shape, colour and skill choices, for the new-bot form and the settings panel.
    fn pickers(
        &self,
        editing: &Editing,
        shape_size: Pixels,
        color_size: Pixels,
        cx: &mut Context<Self>,
    ) -> (Vec<impl IntoElement + use<>>, Vec<impl IntoElement + use<>>, [Button; 3]) {
        let (id, look, chosen) = (editing.id, editing.look, &editing.skills);
        let ring = cx.theme().ring;
        let option = |id: (&'static str, usize), name: &'static str, chosen: bool| {
            div()
                .id(id)
                .test_support()
                .role(Role::Button)
                .aria_label(name)
                .tab_index(0)
                .p(px(4.))
                .rounded(px(16.))
                .border_2()
                .cursor_pointer()
                .border_color(if chosen { ring } else { transparent_black() })
                .focus_visible(|option| option.border_color(ring))
        };
        // Only Numo has the first shape.
        let shapes = (u8::from(id != Some(0))..SHAPES).map(|shape| {
            option(("shape", shape as usize), shape_name(shape), shape == look.shape)
                .child(face(Look { shape, ..look }, shape_size))
                .on_click(
                    cx.listener(move |chat, _, _, cx| chat.choose_look(Look { shape, ..look }, cx)),
                )
        });
        let shapes = shapes.collect::<Vec<_>>();
        let colors = (0..COLORS).map(|color| {
            option(("color", color as usize), color_name(color), color == look.color)
                .child(div().size(color_size).rounded_full().bg(ink(Look { color, ..look }, cx)))
                .on_click(
                    cx.listener(move |chat, _, _, cx| chat.choose_look(Look { color, ..look }, cx)),
                )
        });
        let colors = colors.collect::<Vec<_>>();
        let skills = SKILLS.map(|(skill, name, _)| {
            let on = chosen.iter().any(|s| s == skill);
            Button::new(skill)
                .map(|button| if on { button.primary() } else { button.outline() })
                .small()
                .rounded(PILL)
                .label(if on { format!("✓ {name}") } else { name.into() })
                .accessibility_label(name)
                .on_click(cx.listener(move |chat, _, _, cx| chat.toggle_skill(skill, cx)))
        });
        (shapes, colors, skills)
    }

    fn form(
        &self,
        editing: &Editing,
        room: Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let short = room.height < px(660.);
        let (id, look) = (editing.id, editing.look);
        let (shapes, colors, skills) = self.pickers(editing, px(38.), px(24.), cx);
        let unnamed = self.name.read(cx).value().trim().is_empty();
        let (title, done) = match id {
            Some(_) => ("Change this bot", "Save"),
            None => ("New bot", "Create"),
        };
        // Four shapes across.
        let grid = px(212.);
        let look_column = v_flex()
            .w(px(232.))
            .flex_none()
            .gap_4()
            .items_center()
            .child(face(look, px(if short { 88. } else { 132. })).follow_mouse())
            .child(h_flex().w(grid).flex_wrap().justify_center().gap(px(2.)).children(shapes))
            .child(h_flex().w(px(200.)).flex_wrap().justify_center().gap(px(2.)).children(colors));
        let buttons = h_flex()
            .w_full()
            .pt_1()
            .gap_2()
            .child(
                Button::new("cancel-bot")
                    .when(!short, |button| button.large())
                    .flex_1()
                    .rounded(PILL)
                    .label("Cancel")
                    .on_click(cx.listener(|chat, _, window, cx| chat.close_form(window, cx))),
            )
            .child(
                Button::new("save-bot")
                    .primary()
                    .when(!short, |button| button.large())
                    .flex_1()
                    .rounded(PILL)
                    .label(done)
                    .disabled(unnamed)
                    .on_click(cx.listener(|chat, _, window, cx| chat.save_bot(window, cx))),
            );
        let details =
            v_flex()
                .flex_1()
                .min_w(px(300.))
                .max_w(px(420.))
                .map(|column| if short { column.gap_2() } else { column.gap_4() })
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().text_xl().font_semibold().child(title))
                        .when(id.is_none(), |row| {
                            row.child(
                                Button::new("back-to-library")
                                    .ghost()
                                    .small()
                                    .rounded(PILL)
                                    .label("Library")
                                    .icon(IconName::ArrowLeft)
                                    .on_click(cx.listener(|chat, _, window, cx| {
                                        chat.open_library(window, cx)
                                    })),
                            )
                        }),
                )
                .child(field("Name", Input::new(&self.name).aria_label("Name")))
                .child(field("What it does", Textarea::new(&self.role).aria_label("What it does")))
                .child(field("Soul", Textarea::new(&self.soul).aria_label("Soul")))
                .child(self.brain(editing, cx))
                .child(field("Skills for code", h_flex().flex_wrap().gap_2().children(skills)))
                .children(problem(self.problem.clone(), cx))
                .child(buttons);
        h_flex()
            .id("form")
            .size_full()
            .overflow_y_scroll()
            .px_6()
            .map(|form| if short { form.py_4() } else { form.py_6() })
            .justify_center()
            .items_center()
            .gap_10()
            .on_mouse_move(cx.listener(|_, _, _, cx| cx.notify()))
            .child(look_column)
            .child(details)
    }
}

// Each provider's limits as thin bars, with how much is used and when each starts over.
pub fn usage(usage: Vec<(String, Vec<Limit>)>, cx: &App) -> impl IntoElement + use<> {
    let muted = cx.theme().muted_foreground;
    let track = cx.theme().muted;
    let claude = usage.iter().any(|(provider, _)| provider != CHATGPT);
    let providers = usage.into_iter().map(|(provider, limits)| {
        let name = PROVIDERS.iter().find(|(id, _)| *id == provider).map_or("Claude", |p| p.1);
        let bars = limits.into_iter().map(|limit| {
            let used = used(&limit);
            let left = limit.resets.map(|at| format!(" · resets {}", until(at - now())));
            let shown = format!("{:.0}%{}", used * 100., left.unwrap_or_default());
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .text_xs()
                        .child(limit.window)
                        .child(div().text_color(muted).child(shown)),
                )
                .child(
                    div().h(px(4.)).w_full().rounded_full().bg(track).child(
                        div()
                            .h_full()
                            .w(relative(used.clamp(0., 1.)))
                            .rounded_full()
                            .bg(usage_color(used, cx)),
                    ),
                )
        });
        v_flex().gap_2().child(div().text_sm().font_medium().child(name)).children(bars)
    });
    v_flex().gap_4().children(providers).when(claude, |card| {
        card.child(
            div().text_xs().text_color(muted).child("Claude's numbers update with each reply."),
        )
    })
}

// A limit whose window has started over since it was last heard is back to nothing.
fn used(limit: &Limit) -> f32 {
    if limit.resets.is_some_and(|at| at <= now()) { 0. } else { limit.used }
}

// Calm until a limit is nearly gone.
fn usage_color(used: f32, cx: &App) -> Hsla {
    match used {
        0.95.. => cx.theme().danger,
        0.8.. => cx.theme().warning,
        _ => cx.theme().foreground,
    }
}

// Rounded to the nearest unit, so two hours less a few seconds still reads "in 2 h".
fn until(seconds: i64) -> String {
    match (seconds + 30) / 60 {
        ..1 => "now".into(),
        minutes @ ..60 => format!("in {minutes} min"),
        minutes @ ..2880 => format!("in {} h", (minutes + 30) / 60),
        minutes => format!("in {} days", (minutes + 720) / 1440),
    }
}

// The voices on a drum: the picked one large in the band, its neighbours smaller and fainter as
// they curve away. Scrolling or clicking a row turns it, with a short roll.
fn drum(chat: &Entity<Chat>, this: &Chat, cx: &App) -> impl IntoElement {
    let at = this.voices.iter().position(|(id, _)| *id == this.voice).unwrap_or(0) as i32;
    let theme = cx.theme();
    let rows = (-3..=3).map(|away: i32| {
        let row = div().h(px(ROW)).flex_none();
        let Some((_, name)) = usize::try_from(at + away).ok().and_then(|i| this.voices.get(i))
        else {
            return row.into_any_element();
        };
        let who = name.split_once(" - ").map_or(name.as_str(), |(who, _)| who).to_owned();
        let far = away.unsigned_abs() as usize;
        let chat = chat.clone();
        row.id(("drum", (at + away) as usize))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px([18., 14., 12., 10.][far]))
            .opacity([1., 0.55, 0.28, 0.12][far])
            .when(far == 0, |row| row.font_semibold())
            .when(far > 0, |row| row.cursor_pointer())
            .on_click(move |_, _, cx| chat.update(cx, |chat, cx| chat.turn_voice(away, cx)))
            .child(who)
            .into_any_element()
    });
    let roll = this.turned;
    let wheel = chat.clone();
    let fade = |angle| {
        linear_gradient(
            angle,
            linear_color_stop(theme.popover, 0.),
            linear_color_stop(theme.popover.opacity(0.), 1.),
        )
    };
    let about = this
        .voices
        .get(at as usize)
        .and_then(|(_, name)| name.split_once(" - "))
        .map(|(_, about)| about.to_owned());
    v_flex()
        .gap_1()
        .child(
            div()
                .id("drum")
                .relative()
                .h(px(ROW * 5.))
                .overflow_hidden()
                .on_scroll(move |event, _, cx| {
                    let by = event.delta.pixel_delta(px(ROW)).y;
                    wheel.update(cx, |chat, cx| chat.scroll_voices(f32::from(by), cx))
                })
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(ROW * 2.))
                        .h(px(ROW))
                        .rounded(PILL)
                        .border_1()
                        .border_color(theme.border)
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(theme.secondary.opacity(0.6), 0.),
                            linear_color_stop(theme.secondary, 1.),
                        )),
                )
                .child(
                    v_flex()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(-ROW))
                        .children(rows)
                        .with_animation(
                            ("roll", at as usize),
                            Animation::new(Duration::from_millis(220))
                                .with_easing(ease_out_quint()),
                            move |rows, time| rows.top(px(-ROW + roll * ROW * (1. - time))),
                        ),
                )
                .child(div().absolute().top_0().left_0().right_0().h(px(ROW * 1.4)).bg(fade(180.)))
                .child(
                    div().absolute().bottom_0().left_0().right_0().h(px(ROW * 1.4)).bg(fade(0.)),
                ),
        )
        .child(
            div()
                .h(px(16.))
                .text_xs()
                .text_center()
                .text_color(theme.muted_foreground)
                .truncate()
                .children(about),
        )
}

// The end of what the user is saying, which is the part they're watching for.
fn latest(heard: &str) -> String {
    const KEEP: usize = 90;
    let count = heard.chars().count();
    if count <= KEEP {
        return heard.to_owned();
    }
    let tail: String = heard.chars().skip(count - KEEP).collect();
    let tail = tail.split_once(' ').map_or(tail.as_str(), |(_, rest)| rest);
    format!("…{tail}")
}

fn level(button: Button) -> impl IntoElement {
    div().h(px(35.)).flex().items_center().child(button)
}

fn field(label: &'static str, input: impl IntoElement) -> impl IntoElement {
    v_flex().w_full().gap_1p5().child(div().text_sm().font_medium().child(label)).child(input)
}

fn header(open: &OpenBot, showing: bool, set: bool, cx: &mut Context<Chat>) -> impl IntoElement {
    let pill = h_flex()
        .id("details")
        .test_support()
        .role(Role::Button)
        .aria_label(format!("About {}", open.bot.name))
        .aria_expanded(showing)
        .tab_index(0)
        .h(px(34.))
        .min_w_0()
        .pl_2()
        .pr_3()
        .gap_2()
        .rounded_full()
        .cursor_pointer()
        .hover(|pill| pill.bg(cx.theme().muted))
        .focus_visible(|pill| pill.border_2().border_color(cx.theme().ring))
        .on_click(cx.listener(|chat, _, window, cx| chat.toggle_details(window, cx)))
        .child(face(open.bot.look, px(22.)))
        .child(div().min_w_0().font_medium().truncate().child(open.bot.name.clone()))
        .children(open.bot.folder.as_ref().map(|folder| {
            div().flex_none().text_sm().text_color(cx.theme().muted_foreground).child(name(folder))
        }));
    let gear = Button::new("settings")
        .map(|gear| if set { gear.outline() } else { gear.ghost() })
        .rounded(PILL)
        .icon(IconName::Settings)
        .accessibility_label("Settings")
        .tooltip("Settings")
        .on_click(cx.listener(|chat, _, window, cx| chat.toggle_settings(window, cx)));
    // A long name is cut short, so the gear stays on screen.
    h_flex().h(HEADER).flex_none().px_4().justify_center().gap_1().child(pill).child(gear)
}

fn ideas(folder: &Path) -> &'static [&'static str] {
    if folder.join(".git").exists() { &CODE_IDEAS } else { &IDEAS }
}

// What a bot says before its first job.
fn greeting(open: &OpenBot, leads: bool, cx: &mut Context<Chat>) -> impl IntoElement {
    let bot = &open.bot;
    let hello = if leads {
        format!(
            "Hi, I'm {}. Give me a job and I'll see it through. When you add more bots, I'll bring them in and check their work.",
            bot.name
        )
    } else if bot.role.is_empty() {
        format!("Hi, I'm {}.", bot.name)
    } else {
        format!("Hi, I'm {}. Here's what I'll take care of: {}", bot.name, bot.role)
    };
    let next = match &bot.folder {
        None => "First, which folder should I work in? I'll only touch what's inside, and I'll ask before I change anything.".to_owned(),
        Some(folder) => format!("I'm set up in {}. What should I do first?", name(folder)),
    };
    let choices =
        match &bot.folder {
            None => vec![Button::new("folder").primary().label("Choose a folder").on_click(
                cx.listener(|chat, _, window, cx| chat.add_folder(&AddFolder, window, cx)),
            )],
            Some(folder) => ideas(folder)
                .iter()
                .map(|idea| {
                    Button::new(*idea)
                        .outline()
                        .label(*idea)
                        .on_click(cx.listener(move |chat, _, _, cx| _ = chat.say(idea, cx)))
                })
                .collect(),
        };
    let content = v_flex()
        .h_full()
        .justify_end()
        .items_start()
        .gap_1()
        .pb_3()
        .child(face(bot.look, px(72.)).arriving(("hello", bot.id as usize), 0))
        .child(div().pt_3().child(bubble(cx).child(hello)))
        .child(bubble(cx).child(next))
        .child(
            h_flex()
                .pt_2()
                .flex_wrap()
                .gap_2()
                .children(choices.into_iter().map(|button| button.rounded(PILL))),
        );
    centered(content).h_full()
}

// Overshoots a little before settling.
// The step being worked on: its letters rise in one after another, then a light keeps sweeping
// across them until the step is done.
fn live_note(key: String, text: String, cx: &App) -> Div {
    let (dim, bright) = (cx.theme().muted_foreground, cx.theme().foreground);
    let letters: Vec<String> =
        text.chars().map(|c| if c == ' ' { '\u{a0}' } else { c }.to_string()).collect();
    let width = letters.len() as f32;
    let sweep = Animation::new(Duration::from_millis(1800)).repeat();
    let row =
        h_flex().flex_wrap().with_animation(SharedString::from(format!("{key}-sweep")), sweep, {
            let key = key.clone();
            move |row, time| {
                let at = time * (width + 12.) - 6.;
                row.children(letters.iter().enumerate().map(|(i, letter)| {
                    let glow = (1. - (i as f32 - at).abs() / 4.).max(0.);
                    let delay = i as f32 * 0.02;
                    let rise = Animation::new(Duration::from_secs_f32(0.28 + delay));
                    div()
                        .relative()
                        .text_color(mix(dim, bright, glow))
                        .child(letter.clone())
                        .with_animation(
                            SharedString::from(format!("{key}-{i}")),
                            rise,
                            move |letter, time| {
                                let shown = ((time * (0.28 + delay) - delay) / 0.28).clamp(0., 1.);
                                letter.top(px(5. * (1. - ease_out_back(shown)))).opacity(shown)
                            },
                        )
                }))
            }
        });
    div().min_w_0().px_3().py_1().text_sm().child(row)
}

// A sent message is inked in: it lifts out of the message box as a faint shell, then ink floods
// in from the send button's side, turning each letter light as it passes over it.
fn inked(index: usize, text: String, cx: &App) -> Div {
    let (ink, paper) = (cx.theme().foreground, cx.theme().background);
    // One line of letters follows the ink exactly; a longer message turns light all at once.
    let letters: Option<Vec<String>> = (text.chars().count() <= 56)
        .then(|| text.chars().map(|c| if c == ' ' { '\u{a0}' } else { c }.to_string()).collect());
    let ease = |time: f32| 1. - (1. - time.clamp(0., 1.)).powi(3);
    let soft = 0.14;
    let ask = bubble(cx).with_animation(
        ("sent", index),
        Animation::new(Duration::from_millis(680)),
        move |ask, time| {
            let lift = ease(time / 0.4);
            let edge = 1. + soft - ease((time - 0.15) / 0.85) * (1. + 2. * soft);
            let ask = ask.relative().top(px(18. * (1. - lift))).opacity(0.3 + 0.7 * lift).bg(
                linear_gradient(
                    90.,
                    linear_color_stop(ink.opacity(0.08), edge),
                    linear_color_stop(ink, edge + soft),
                ),
            );
            let lit = |at: f32| mix(ink, paper, ((at - edge) / soft).clamp(0., 1.));
            match &letters {
                Some(letters) => {
                    let count = letters.len().max(1) as f32;
                    ask.child(h_flex().children(letters.iter().enumerate().map(|(i, letter)| {
                        div().text_color(lit((i as f32 + 0.5) / count)).child(letter.clone())
                    })))
                }
                None => ask.text_color(lit(0.5)).child(text.clone()),
            }
        },
    );
    h_flex().w_full().pt_4().pb_1().justify_end().child(ask)
}

fn mix(from: Hsla, to: Hsla, by: f32) -> Hsla {
    let at = |a: f32, b: f32| a + (b - a) * by;
    Hsla { h: at(from.h, to.h), s: at(from.s, to.s), l: at(from.l, to.l), a: at(from.a, to.a) }
}

fn ease_out_back(time: f32) -> f32 {
    let lift = 1.4;
    1. + (lift + 1.) * (time - 1.).powi(3) + lift * (time - 1.).powi(2)
}

// Three dots that brighten in turn, while the bot is working.
fn typing(cx: &App) -> AnyElement {
    let still = cx.reduce_motion();
    let dot = |n: usize| {
        let dot = div().size(px(7.)).rounded_full().bg(cx.theme().muted_foreground);
        if still {
            return dot.opacity(0.6).into_any_element();
        }
        let beat = Animation::new(Duration::from_millis(1200)).repeat();
        dot.with_animation(("typing", n), beat, move |dot, time| {
            let phase = (time - n as f32 * 0.18).rem_euclid(1.);
            dot.opacity(0.3 + 0.7 * (1. - (phase * 3. - 1.).abs()).max(0.))
        })
        .into_any_element()
    };
    h_flex()
        .flex_none()
        .gap(px(5.))
        .px(px(14.))
        .h(px(34.))
        .rounded(px(17.))
        .bg(cx.theme().muted)
        .children((0..3).map(dot))
        .into_any_element()
}

fn status(open: &OpenBot, cx: &App) -> AnyElement {
    let text = if open.working { open.doing() } else { "".into() };
    let muted = cx.theme().muted_foreground;
    let avatar = open.working.then(|| match open.asking() {
        None => typing(cx),
        Some(_) => face(open.bot.look, px(30.)).into_any_element(),
    });
    h_flex()
        .h(if open.working { px(52.) } else { px(32.) })
        .pl_1()
        .gap_3()
        .children(avatar)
        .child(LiveRegion::new("status", text).text_sm().text_color(muted))
        .into_any_element()
}

fn details_panel(
    open: &OpenBot,
    leads: bool,
    memories: &[Memory],
    editing: Option<&(i64, Entity<InputState>, About)>,
    cx: &mut Context<Chat>,
) -> Stateful<Div> {
    let muted = cx.theme().muted_foreground;
    let bot = &open.bot;
    // Memories for every bot show with the main bot, which runs the team.
    let kept = memories.iter().filter(|memory| match &memory.about {
        About::Everyone => leads,
        _ => memory.for_bot(bot),
    });
    let kept: Vec<_> = kept.map(|memory| remembers(memory, bot, editing, cx)).collect();
    let steps = bot.plan.steps.iter().map(|step| {
        let mark = div().size(px(9.)).mt(px(6.)).flex_none().rounded_full().border_2();
        let mark = match step.status {
            Status::Done => mark.bg(muted).border_color(muted),
            Status::Doing => mark.bg(ink(bot.look, cx)).border_color(ink(bot.look, cx)),
            Status::Todo | Status::Dropped => mark.border_color(cx.theme().border),
        };
        let title = div().min_w_0().child(step.title.clone());
        let title = match step.status {
            Status::Doing => title.font_semibold(),
            Status::Done => title,
            Status::Todo => title.text_color(muted),
            Status::Dropped => title.text_color(muted).line_through(),
        };
        h_flex().items_start().gap_3().text_sm().child(mark).child(title)
    });
    let facts = bot.plan.facts.iter().map(|fact| div().text_sm().child(fact.clone()));
    let top = v_flex()
        .items_center()
        .text_center()
        .gap_1()
        .child(face(bot.look, px(72.)))
        .child(div().pt_2().text_lg().font_semibold().child(bot.name.clone()))
        .when(leads, |top| top.child(div().text_sm().child("Main bot, runs your team")))
        .when(!bot.role.is_empty(), |top| {
            top.child(div().text_sm().text_color(muted).child(bot.role.clone()))
        });
    v_flex()
        .id("panel")
        .w(px(280.))
        .flex_none()
        .p_5()
        .gap_3()
        .overflow_y_scroll()
        .bg(cx.theme().sidebar)
        .child(top)
        .when(!bot.plan.steps.is_empty(), |panel| {
            panel.child(div().pt_4().font_semibold().child(bot.plan.goal.clone())).children(steps)
        })
        .when(!bot.plan.facts.is_empty(), |panel| {
            panel.child(div().pt_4().text_sm().text_color(muted).child("Keeping in mind"))
        })
        .children(facts)
        .when(bot.plan.steps.is_empty() && bot.plan.facts.is_empty(), |panel| {
            panel.child(
                div()
                    .pt_4()
                    .text_sm()
                    .text_color(muted)
                    .text_center()
                    .child("Its plan shows here once it has a job with several steps."),
            )
        })
        .child(div().pt_4().font_semibold().child("Remembers"))
        .when(kept.is_empty(), |panel| {
            panel.child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child("Nothing yet. What it keeps for later chats shows here."),
            )
        })
        .children(kept)
}

// One memory: what it says, who it's for and who kept it, or the words being changed.
fn remembers(
    memory: &Memory,
    bot: &Bot,
    editing: Option<&(i64, Entity<InputState>, About)>,
    cx: &mut Context<Chat>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let id = memory.id;
    let small =
        |name: &'static str| Button::new((name, id as usize)).ghost().xsmall().rounded(PILL);
    if let Some((_, input, about)) = editing.filter(|(editing, ..)| *editing == id) {
        let mut choices = vec![(About::Everyone, "Every bot"), (About::Bot(bot.id), "This bot")];
        choices.extend(bot.folder.clone().map(|folder| (About::Folder(folder), "This folder")));
        let choices = choices.into_iter().enumerate().map(|(number, (choice, label))| {
            let chosen = *about == choice;
            Button::new(("memory-for", number))
                .xsmall()
                .rounded(PILL)
                .label(label)
                .map(|button| if chosen { button.primary() } else { button.ghost() })
                .on_click(cx.listener(move |chat, _, _, cx| chat.memory_for(choice.clone(), cx)))
        });
        return v_flex()
            .gap_2()
            .child(Input::new(input).aria_label("Memory"))
            .child(h_flex().flex_wrap().gap_1().children(choices))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new(("save-memory", id as usize))
                            .primary()
                            .xsmall()
                            .rounded(PILL)
                            .label("Save")
                            .on_click(cx.listener(|chat, _, _, cx| chat.save_memory(cx))),
                    )
                    .child(
                        small("cancel-memory")
                            .label("Cancel")
                            .on_click(cx.listener(|chat, _, _, cx| chat.cancel_memory(cx))),
                    ),
            )
            .into_any_element();
    }
    let about = match &memory.about {
        About::Everyone => "For every bot".to_owned(),
        About::Bot(_) => "For this bot".to_owned(),
        About::Folder(folder) => format!("For {}", name(folder)),
    };
    v_flex()
        .gap_1()
        .text_sm()
        .child(div().child(memory.text.clone()))
        .child(
            h_flex()
                .gap_1()
                .text_xs()
                .text_color(muted)
                .child(
                    div().flex_1().min_w_0().child(format!("{about}, kept by {}", memory.saved_by)),
                )
                .child(small("edit-memory").label("Edit").on_click(
                    cx.listener(move |chat, _, window, cx| chat.edit_memory(id, window, cx)),
                ))
                .child(
                    small("forget-memory")
                        .label("Forget")
                        .on_click(cx.listener(move |chat, _, _, cx| chat.forget_memory(id, cx))),
                ),
        )
        .into_any_element()
}

fn reply(key: SharedString, text: String, cx: &App) -> Div {
    let theme = cx.theme();
    let mut table = StyleRefinement::default();
    table.overflow.x = Some(Overflow::Scroll);
    let style = TextViewStyle::default()
        .paragraph_gap(rems(0.95))
        .heading_font_size(|level, _| {
            px(match level {
                1 => 23.,
                2 => 20.,
                3 => 17.,
                _ => 15.,
            })
        })
        .table(table)
        .code_block(
            StyleRefinement::default()
                .bg(theme.sidebar)
                .rounded(px(12.))
                .text_size(px(13.))
                .line_height(px(21.)),
        );
    let reply = TextView::markdown(key, text)
        .style(style)
        .w_full()
        .line_height(relative(1.6))
        .list_style(StyleRefinement::default().text_color(theme.link).font_medium().pr_2())
        .inline_code_style(
            StyleRefinement::default()
                .bg(theme.muted)
                .text_color(theme.foreground)
                .rounded(px(5.))
                .px_1()
                .text_size(px(13.)),
        )
        .selectable(true)
        .code_block_actions(|block, _, _| {
            let code = block.code();
            let mut hash = std::hash::DefaultHasher::new();
            std::hash::Hash::hash(&code, &mut hash);
            let id = ElementId::NamedInteger("copy".into(), std::hash::Hasher::finish(&hash));
            Clipboard::new(id).value(code).tooltip("Copy")
        })
        .on_link_click(|url, _, window, cx| open_link(url, window, cx));
    div().w_full().min_w_0().py_3().child(reply)
}

fn line(chat: &Entity<Chat>, index: usize, cx: &mut App) -> AnyElement {
    let Some(open) = chat.read(cx).current() else { return Empty.into_any_element() };
    let Some(line) = open.lines.get(index).cloned() else { return Empty.into_any_element() };
    let id = open.bot.id;
    let folder = open.job.as_ref().map(|job| job.folder()).unwrap_or_default();
    let moving = open.asking().is_none();
    let muted = cx.theme().muted_foreground;
    let quiet =
        |text: String| div().min_w_0().px_3().py_1().text_sm().text_color(muted).child(text);
    let content = match line {
        Line::Ask(text) => {
            let (back, front) = (cx.theme().foreground, cx.theme().background);
            let ask = bubble(cx).bg(back).text_color(front).child(text.clone());
            if open.fresh != Some(index) || cx.reduce_motion() {
                div().w_full().child(h_flex().w_full().pt_4().pb_1().justify_end().child(ask))
            } else {
                div().w_full().child(inked(index, text, cx))
            }
        }
        Line::Note(text)
            if index + 1 == open.lines.len() && open.working && !cx.reduce_motion() =>
        {
            live_note(format!("note-{id}-{index}"), text, cx)
        }
        Line::Note(text) => quiet(text),
        Line::Reply(text) => {
            // On a call, a reply shows as it's said, not ahead of the voice.
            let said = chat.read(cx).call.as_ref().filter(|call| call.bot == id);
            let text = match said.and_then(|call| call.shown(index)) {
                Some(upto) => text.get(..upto).unwrap_or(&text).to_owned(),
                None => text,
            };
            if text.trim().is_empty() {
                return Empty.into_any_element();
            }
            let key = SharedString::from(format!("reply-{id}-{index}"));
            reply(key, text, cx)
        }
        Line::Helpers(helpers) => team(&helpers, moving, cx),
        // The line after an approved card already says what was done.
        Line::Card { card: Card::Changes { .. }, answer: Some(answer) } if answer == "Yes" => {
            return Empty.into_any_element();
        }
        Line::Card { card: Card::NewBot { .. }, answer: Some(answer) } => quiet(answer),
        Line::Card {
            card: Card::Question { text: asked, .. } | Card::Changes { summary: asked, .. },
            answer: Some(answer),
        } => v_flex()
            .min_w_0()
            .child(quiet(asked))
            .child(div().px_3().text_sm().font_medium().child(answer)),
        Line::Card { card, answer: None } => open_card(chat, index, card, &folder, cx),
        Line::Changed(batch) => changed(chat, index, batch, cx),
        Line::Remembered { id: memory, text } => {
            let kept = chat.read(cx).memories.iter().any(|kept| kept.id == memory);
            let forget = chat.clone();
            h_flex()
                .min_w_0()
                .gap_2()
                .px_3()
                .py_1()
                .text_sm()
                .text_color(muted)
                .child(div().min_w_0().child(format!("Remembered: {text}")))
                .child(if kept {
                    Button::new(("forget", index))
                        .ghost()
                        .xsmall()
                        .rounded(PILL)
                        .label("Forget")
                        .on_click(move |_, _, cx| {
                            forget.update(cx, |chat, cx| chat.forget_memory(memory, cx))
                        })
                        .into_any_element()
                } else {
                    div().flex_none().child("Forgotten").into_any_element()
                })
        }
    };
    centered(h_flex().w_full().py(px(2.)).child(content)).into_any_element()
}

struct Assignment<'a> {
    from: &'a Bot,
    line: usize,
    helper: &'a Helper,
}

impl Assignment<'_> {
    fn row(&self, index: usize, cx: &mut Context<Chat>) -> Div {
        let (id, line) = (self.from.id, self.line);
        let state = if self.helper.state == HelperState::Working {
            "Reading for"
        } else {
            "Waiting to help"
        };
        let title = self.helper.task.trim();
        let title = if title.is_empty() { "Assigned task" } else { title };
        h_flex()
            .w_full()
            .flex_none()
            .rounded(px(16.))
            .bg(cx.theme().muted)
            .gap_3()
            .p_3()
            .child(face(self.from.look, px(32.)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().font_medium().truncate().child(title.to_owned()))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(format!("{state} {}", self.from.name)),
                    ),
            )
            .child(
                Button::new(("assignment", index))
                    .small()
                    .outline()
                    .rounded(PILL)
                    .label("View chat")
                    .on_click(cx.listener(move |chat, _, window, cx| {
                        chat.open_bot(id, window, cx);
                        chat.scroller.update(cx, |scroller, cx| {
                            scroller.scroll_to_item(line, cx);
                        });
                    })),
            )
    }
}

fn active_helpers<'a>(jobs: impl Iterator<Item = (&'a Bot, &'a [Line])>) -> Vec<Assignment<'a>> {
    let mut active = Vec::new();
    for (from, lines) in jobs {
        for (line, entry) in lines.iter().enumerate() {
            let Line::Helpers(helpers) = entry else { continue };
            for helper in helpers {
                if helper.bot_id.is_some()
                    && matches!(helper.state, HelperState::Working | HelperState::Waiting)
                {
                    active.push(Assignment { from, line, helper });
                }
            }
        }
    }
    // The sidebar shows active reading ahead of any queued tasks.
    active.sort_by_key(|a| a.helper.state == HelperState::Waiting);
    active
}

// The bots working on this, each with its own face.
fn team(helpers: &[Helper], moving: bool, cx: &App) -> Div {
    let rows = helpers.iter().enumerate().map(|(number, helper)| {
        let muted = cx.theme().muted_foreground;
        let (state, color) = match &helper.state {
            HelperState::Waiting => ("Waiting for a turn".into(), muted),
            HelperState::Working => ("Reading".into(), muted),
            HelperState::Done { quotes: 0 } => ("Done".into(), muted),
            HelperState::Done { quotes } => {
                (format!("Done, {} checked", count(*quotes, "quote")), muted)
            }
            HelperState::Failed(reason) => (reason.clone(), cx.theme().danger),
        };
        let spare = Look { shape: 1 + (number * 3 % 8) as u8, color: 1 + (number * 4 % 9) as u8 };
        let avatar = face(helper.look.unwrap_or(spare), px(30.));
        let avatar = match helper.state {
            HelperState::Working if moving => avatar.hopping().into_any_element(),
            _ => avatar.into_any_element(),
        };
        h_flex().gap_3().child(avatar).child(
            v_flex()
                .min_w_0()
                .text_sm()
                .child(
                    h_flex().gap_2().child(div().font_medium().child(helper.name.clone())).when(
                        !helper.ran_on.is_empty(),
                        |row| {
                            row.child(
                                div().text_xs().text_color(muted).child(helper.ran_on.clone()),
                            )
                        },
                    ),
                )
                .child(div().text_color(color).child(state)),
        )
    });
    bubble(cx).v_flex().min_w(px(260.)).p_3().gap_3().children(rows)
}

fn thinks_with(bot: &Bot) -> String {
    let mut label = if bot.provider == CHATGPT { "ChatGPT" } else { "Claude" }.to_owned();
    if !bot.model.is_empty() {
        let model = MODELS.iter().find(|(id, _)| *id == bot.model);
        label += &format!(" {}", model.map_or(bot.model.as_str(), |m| m.1));
    }
    if !bot.effort.is_empty()
        && let Some((_, effort)) = EFFORTS.iter().find(|(id, _)| *id == bot.effort)
    {
        label += &format!(" · {effort} effort");
    }
    label
}

fn open_card(chat: &Entity<Chat>, index: usize, card: Card, folder: &Path, cx: &App) -> Div {
    let button = |id: &'static str, answer: Answer| {
        let chat = chat.clone();
        Button::new((id, index))
            .on_click(move |_, _, cx| chat.update(cx, |chat, _| chat.answer(index, answer.clone())))
    };
    let body = bubble(cx).w(px(540.)).v_flex().p_4().gap_3();
    let body = match card {
        Card::NewBot { draft, reason } => {
            let (edit, skip) = (chat.clone(), chat.clone());
            let muted = cx.theme().muted_foreground;
            let title = h_flex().gap_3().child(face(draft.look, px(44.))).child(
                v_flex()
                    .min_w_0()
                    .child(div().font_semibold().truncate().child(draft.name.clone()))
                    .child(div().text_sm().text_color(muted).child(thinks_with(&draft))),
            );
            let role = div().text_sm().line_clamp(2).child(draft.role.clone());
            let make = Button::new(("edit-bot", index))
                .primary()
                .rounded(PILL)
                .label("Edit and make")
                .on_click(move |_, window, cx| {
                    edit.update(cx, |chat, cx| {
                        chat.edit(None, &draft, window, cx);
                        if let Some(form) = &mut chat.editing {
                            form.proposal = Some(index);
                        }
                    })
                });
            let later =
                Button::new(("skip-bot", index)).outline().rounded(PILL).label("Not now").on_click(
                    move |_, _, cx| skip.update(cx, |chat, _| chat.answer_proposal(index, None)),
                );
            return body
                .child(title)
                .child(role)
                .child(div().text_sm().text_color(muted).child(reason))
                .child(h_flex().gap_2().child(make).child(later));
        }
        Card::Question { text, choices } => {
            let choices = choices.into_iter().enumerate().map(|(number, choice)| {
                let chat = chat.clone();
                Button::new(SharedString::from(format!("choice-{index}-{number}")))
                    .outline()
                    .rounded(PILL)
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
                                .rounded(PILL)
                                .label(format!("Make {}", count(changes.len(), "change"))),
                        )
                        .child(button("no", Answer::No).outline().rounded(PILL).label("Don't")),
                )
        }
    };
    let hint = div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child("Or type what you'd rather have.");
    body.child(hint)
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
        Change::Write { path, .. } | Change::Edit { path, .. } => {
            let parts = change.diff(folder);
            let size = |part: &str| part.lines().count();
            let (old, new) = parts.iter().fold((0, 0), |(old, new), (before, after)| {
                (old + size(before), new + size(after))
            });
            let there = folder.join(path).exists();
            let how = match there {
                true => format!("+{new} −{old}"),
                false => format!("is a new file, {}", count(new, "line")),
            };
            let (added, removed) = (cx.theme().success, cx.theme().danger);
            let code = |text: &str, sign: &str, color: Hsla| {
                let lines: Vec<String> =
                    text.lines().map(|line| format!("{sign} {line}")).collect();
                let lines = (!text.is_empty()).then(|| lines.join("\n"));
                lines.map(|lines| div().px_2().bg(color.opacity(0.14)).child(lines))
            };
            let parts = parts.iter().map(|(before, after)| {
                if !there {
                    return div().px_2().child(after.clone());
                }
                div().children(code(before, "−", removed)).children(code(after, "+", added))
            });
            v_flex().gap_1().child(row(path.clone(), how)).child(
                div()
                    .id(id)
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .py_2()
                    .v_flex()
                    .gap_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().background)
                    .text_xs()
                    .font_family("Menlo")
                    .children(parts),
            )
        }
    }
}

fn changed(chat: &Entity<Chat>, index: usize, batch: Batch, cx: &App) -> Div {
    let chat = chat.clone();
    let muted = cx.theme().muted_foreground;
    let text = div().min_w_0().flex_1().child(batch.summary.clone());
    let text = if batch.undone { text.text_color(muted).line_through() } else { text };
    let end = if batch.undone {
        div().text_sm().text_color(muted).child("Undone").into_any_element()
    } else {
        Button::new(("undo", index))
            .outline()
            .small()
            .rounded(PILL)
            .label(format!("Undo {}", count(batch.changes.len(), "change")))
            .on_click(move |_, _, cx| chat.update(cx, |chat, cx| chat.undo(index, cx)))
            .into_any_element()
    };
    bubble(cx).h_flex().gap_4().child(text).child(end)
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

pub fn problem(problem: Option<SharedString>, cx: &App) -> Option<impl IntoElement> {
    let color = cx.theme().danger;
    Some(LiveRegion::new("problem", problem?).assertive().text_sm().text_color(color))
}

fn name(folder: &Path) -> String {
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
}

pub fn count(number: usize, thing: &str) -> String {
    format!("{number} {thing}{}", if number == 1 { "" } else { "s" })
}

fn ago(seconds: i64) -> String {
    match seconds {
        ..60 => "now".into(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}

fn centered(content: impl IntoElement) -> Div {
    let content = div().size_full().max_w(COLUMN).min_w_0().child(content);
    h_flex().w_full().justify_center().px_5().child(content)
}

fn bubble(cx: &App) -> Div {
    let radius = cx.theme().radius_lg;
    div().max_w(px(580.)).min_w_0().px_4().py_2().rounded(radius).bg(cx.theme().muted)
}

#[cfg(test)]
mod tests {
    use super::{
        Bot, CHATGPT, Card, Helper, HelperState, Line, OpenBot, active_helpers, thinks_with,
    };

    #[test]
    fn a_proposal_neither_waits_nor_hides_a_question() {
        let mut open = OpenBot {
            job: None,
            bot: Bot::default(),
            lines: vec![Line::Card {
                card: Card::NewBot { draft: Box::default(), reason: "Weekly job".into() },
                answer: None,
            }],
            working: true,
            problem: None,
            fresh: None,
            _updates: gpui_kit::Task::ready(()),
        };
        assert_eq!(open.asking(), None);
        let card = Card::Question { text: "Which week?".into(), choices: vec![] };
        open.lines.insert(0, Line::Card { card, answer: None });
        assert_eq!(open.asking(), Some(0));
    }

    #[test]
    fn a_proposal_shows_the_provider_and_any_chosen_model_and_effort() {
        let mut bot = Bot { provider: CHATGPT.into(), ..Bot::default() };
        assert_eq!(thinks_with(&bot), "ChatGPT");
        bot.provider = "claude".into();
        bot.model = "sonnet".into();
        bot.effort = "xhigh".into();
        assert_eq!(thinks_with(&bot), "Claude Sonnet · Extra high effort");
    }

    #[test]
    fn only_live_assignments_mark_a_bot_busy() {
        use HelperState::*;
        let task = |bot_id, state| Helper {
            name: "Code fixer".into(),
            assignment_id: None,
            task: String::new(),
            bot_id,
            look: None,
            state,
            ran_on: String::new(),
        };
        let lines = [
            Line::Helpers(vec![
                task(None, Working),
                task(Some(1), Working),
                task(Some(2), Waiting),
            ]),
            Line::Helpers(vec![
                task(Some(1), Waiting),
                task(Some(3), Failed("Stopped".into())),
                task(Some(4), Done { quotes: 0 }),
            ]),
        ];
        let lead = Bot { id: 7, ..Bot::default() };
        let active = active_helpers([(&lead, lines.as_slice())].into_iter());
        assert_eq!(active.len(), 3);
        assert_eq!(active[0].helper.state, Working);
        assert_eq!(active[2].helper.state, Waiting);
        assert_eq!((active[2].from.id, active[2].line), (7, 1));
    }
}
