use std::time::Duration;

use gpui_kit::Context;
use numo_core::{
    About, Bot, Card, Change, Helper, HelperState, Limit, Line, Look, Memory, Plan, Status, Step,
    Update, now,
};

use crate::chat::{Chat, OpenBot, Stage};

const HISTORY: usize = 2000;
const REPLY: &str = "Here is what I found:\n\n- **March** has three invoices\n- **April** has one, and it is missing a total\n\n| File | Total |\n|---|---|\n| acme.pdf | 120 |\n| studio.pdf | 480 |\n\nEach one would go here:\n\n```\nInvoices/March/acme.pdf\n```\n\nShould I put these in a spreadsheet?\n\n";

impl Chat {
    // A long made-up job with a streaming reply, for measuring size and speed.
    pub fn start_trial(&mut self, cx: &mut Context<Self>) {
        let limit = |window: &str, used, hours: i64| Limit {
            window: window.into(),
            used,
            resets: Some(now() + hours * 3600),
        };
        self.usage = vec![
            ("claude".into(), vec![limit("5 hours", 0.82, 2), limit("Week", 0.31, 76)]),
            ("chatgpt".into(), vec![limit("Month", 0.04, 650)]),
        ];
        let mut lines: Vec<Line> = (0..HISTORY)
            .map(|id| match id % 3 {
                0 => Line::Ask(format!("What came in, part {id}?")),
                1 => Line::Note("Read 4 files".into()),
                _ => Line::Reply(REPLY.into()),
            })
            .collect();
        let helper = |name: &str, state| Helper {
            name: name.into(),
            assignment_id: None,
            bot_id: None,
            task: String::new(),
            look: None,
            state,
            ran_on: "Haiku, for a quick task".into(),
        };
        lines.extend([
            Line::Ask("Sort out this month's invoices".into()),
            Line::Note("Looked through the folder".into()),
            Line::Remembered { id: 2, text: "Invoices are filed by month".into() },
        ]);
        let late = [
            Line::Helpers(vec![
                helper("March invoices", HelperState::Done { quotes: 6 }),
                helper("April invoices", HelperState::Waiting),
                Helper {
                    name: "Bank".into(),
                    assignment_id: None,
                    bot_id: Some(1),
                    task: "Match invoice payments".into(),
                    look: Some(Look { shape: 3, color: 8 }),
                    state: HelperState::Working,
                    ran_on: "Sonnet".into(),
                },
            ]),
            Line::Card {
                card: Card::Changes {
                    summary: "Sort the March invoices and add a table of totals".into(),
                    changes: vec![
                        Change::Move { from: "acme.pdf".into(), to: "March/acme.pdf".into() },
                        Change::Move { from: "scan(3).pdf".into(), to: "March/studio.pdf".into() },
                        Change::Write {
                            path: "totals.csv".into(),
                            content: "file,total\nacme.pdf,120\nstudio.pdf,480".into(),
                        },
                    ],
                },
                answer: None,
            },
        ];
        let step = |title: &str, status| Step { title: title.into(), status };
        let other = |id, name: &str, latest: &str, look| Bot {
            id,
            name: name.into(),
            look,
            folder: Some("/Invoices".into()),
            latest: latest.into(),
            ask_first: true,
            updated: now() - id * 4000,
            ..Bot::default()
        };
        let bot = Bot {
            plan: Plan {
                goal: "Sort out this month's invoices".into(),
                steps: vec![
                    step("Read every invoice", Status::Done),
                    step("Match them to the bank statement", Status::Doing),
                    step("File them by month", Status::Todo),
                ],
                facts: vec!["Totals are in US dollars".into()],
            },
            more_folders: vec!["/Bank statements".into(), "/Desktop/Tax 2026".into()],
            ..other(0, "Numo", "Sort out this month's invoices", Look::default())
        };
        let count = lines.len();
        let stream = cx.spawn(async move |chat, cx| {
            let mut reply = String::new();
            for word in REPLY.split_inclusive(' ').cycle().take(400) {
                cx.background_executor().timer(Duration::from_millis(20)).await;
                let update = match reply.is_empty() {
                    true => Update::Added(Line::Reply(word.into())),
                    false => Update::Changed(count, Line::Reply(format!("{reply}{word}"))),
                };
                reply.push_str(word);
                if chat.update(cx, |chat, cx| chat.on_update(0, update, cx)).is_err() {
                    return;
                }
            }
            for line in late {
                _ = chat.update(cx, |chat, cx| chat.on_update(0, Update::Added(line), cx));
            }
        });
        self.me.name = "Sam Rivera".into();
        self.bots = vec![
            bot.clone(),
            other(1, "Bank", "The March statement is in", Look { shape: 3, color: 8 }),
            other(2, "Contracts", "Two renewals end in April", Look { shape: 2, color: 2 }),
            other(3, "Photos", "All 214 are sorted by trip", Look { shape: 4, color: 5 }),
        ];
        let memory = |id, text: &str, about| Memory {
            id,
            text: text.into(),
            about,
            saved_by: "Numo".into(),
            by: Some(0),
            made: now() - id * 60,
        };
        self.memories = vec![
            memory(1, "Manas likes short replies with a table", About::Everyone),
            memory(2, "Invoices are filed by month", About::Bot(0)),
            memory(3, "scan(3).pdf is the Studio North invoice", About::Folder("/Invoices".into())),
        ];
        // NUMO_WELCOME=1 stops on the welcome screen, to look at it.
        (self.stage, self.started) = (Stage::Ready, std::env::var_os("NUMO_WELCOME").is_none());
        let open = OpenBot {
            job: None,
            bot,
            lines,
            working: true,
            problem: None,
            fresh: None,
            _updates: stream,
        };
        self.open.insert(0, open);
        self.open.insert(
            1,
            OpenBot {
                job: None,
                bot: self.bots[1].clone(),
                lines: Vec::new(),
                working: false,
                problem: None,
                fresh: None,
                _updates: gpui_kit::Task::ready(()),
            },
        );
        self.current = Some(0);
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
            scroller.scroll_to_end(cx);
        });
    }
}
