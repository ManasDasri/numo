use std::{rc::Rc, time::Duration};

use gpui_kit::Context;

use crate::chat::{Chat, Kind, Line, Stage};

const HISTORY: usize = 2000;
const REPLY: &str = "Here is what I found:\n\n- **March** has three invoices\n- **April** has one, and it is missing a total\n\n| File | Total |\n|---|---|\n| acme.pdf | 120 |\n| studio.pdf | 480 |\n\nShould I put these in a spreadsheet?\n\n";

impl Chat {
    // A long made-up chat with a streaming reply, for measuring size and speed.
    pub fn start_trial(&mut self, cx: &mut Context<Self>) {
        let line = |id| match id % 3 {
            0 => Line { id, kind: Kind::Ask, text: format!("What came in, part {id}?").into() },
            1 => Line { id, kind: Kind::Step, text: "Looked in the folder".into() },
            _ => Line { id, kind: Kind::Reply, text: REPLY.into() },
        };
        self.lines = Rc::new((0..HISTORY).map(line).collect());
        self.scroller.update(cx, |scroller, cx| scroller.reset(HISTORY, cx));
        self.push(Kind::Ask, "Sort out this month's invoices", cx);
        self.push(Kind::Step, "Looked in the folder", cx);
        self.stage = Stage::Ready;
        self.working = true;
        cx.spawn(async move |chat, cx| {
            for word in REPLY.split_inclusive(' ').cycle().take(400) {
                cx.background_executor().timer(Duration::from_millis(20)).await;
                if chat.update(cx, |chat, cx| chat.stream(word, cx)).is_err() {
                    return;
                }
            }
            _ = chat.update(cx, |chat, cx| chat.finish(cx));
        })
        .detach();
    }
}
