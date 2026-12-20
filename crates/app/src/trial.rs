use std::time::Duration;

use gpui_kit::Context;
use numo_core::{Card, Change, Helper, HelperState, JobInfo, Line, Plan, Status, Step, Update};

use crate::chat::{Chat, OpenJob};

const HISTORY: usize = 2000;
const REPLY: &str = "Here is what I found:\n\n- **March** has three invoices\n- **April** has one, and it is missing a total\n\n| File | Total |\n|---|---|\n| acme.pdf | 120 |\n| studio.pdf | 480 |\n\nShould I put these in a spreadsheet?\n\n";

impl Chat {
    // A long made-up job with a streaming reply, for measuring size and speed.
    pub fn start_trial(&mut self, cx: &mut Context<Self>) {
        let mut lines: Vec<Line> = (0..HISTORY)
            .map(|id| match id % 3 {
                0 => Line::Ask(format!("What came in, part {id}?")),
                1 => Line::Note("Read 4 files".into()),
                _ => Line::Reply(REPLY.into()),
            })
            .collect();
        let helper = |name: &str, state| Helper { name: name.into(), state };
        lines.extend([
            Line::Ask("Sort out this month's invoices".into()),
            Line::Note("Looked through the folder".into()),
        ]);
        let late = [
            Line::Helpers(vec![
                helper("March invoices", HelperState::Done { quotes: 6 }),
                helper("April invoices", HelperState::Working),
                helper("Bank statement", HelperState::Waiting),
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
        let info = JobInfo {
            id: 0,
            folder: "/Invoices".into(),
            title: "Sort out invoices".into(),
            plan: Plan {
                goal: "Sort out this month's invoices".into(),
                steps: vec![
                    step("Read every invoice", Status::Done),
                    step("Match them to the bank statement", Status::Doing),
                    step("File them by month", Status::Todo),
                ],
                facts: vec!["Totals are in US dollars".into()],
            },
            session: None,
            ask_first: true,
            updated: 0,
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
        self.jobs = vec![info.clone()];
        let open =
            OpenJob { job: None, info, lines, working: true, problem: None, _updates: stream };
        self.open.insert(0, open);
        self.current = Some(0);
        self.scroller.update(cx, |scroller, cx| {
            scroller.reset(count, cx);
            scroller.scroll_to_end(cx);
        });
    }
}
