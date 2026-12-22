use std::{
    io::Write as _,
    process::{Child, Command, Stdio},
    time::Duration,
};

use gpui_kit::component::speech::{SpeechError, SpeechEvent, SpeechState};
use gpui_kit::*;
use numo_core::{Line, Update};

use crate::chat::{Chat, Stage};

// How long the user can pause before what they said is sent.
const PAUSE: Duration = Duration::from_millis(1300);

pub struct Call {
    pub bot: i64,
    pub hearing: Entity<SpeechState>,
    // Said and not answered yet.
    pub waiting: bool,
    pub trouble: Option<SharedString>,
    voice: Option<Child>,
    _pause: Option<Task<()>>,
    _voice: Option<Task<()>>,
    _heard: Subscription,
}

pub enum Phase {
    Listening,
    Thinking,
    Speaking,
}

impl Call {
    pub fn phase(&self) -> Phase {
        match (&self.voice, self.waiting) {
            (Some(_), _) => Phase::Speaking,
            (None, true) => Phase::Thinking,
            (None, false) => Phase::Listening,
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        if let Some(voice) = &mut self.voice {
            _ = voice.kill();
        }
    }
}

impl Chat {
    pub fn start_call(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.current else { return };
        self.end_call(cx);
        let hearing = cx.new(SpeechState::new);
        let heard =
            cx.subscribe(&hearing, |chat, _, event: &SpeechEvent, cx| chat.heard(event, cx));
        self.call = Some(Call {
            bot,
            hearing,
            waiting: false,
            trouble: None,
            voice: None,
            _pause: None,
            _voice: None,
            _heard: heard,
        });
        // A demo bot can't answer, so there's nothing to listen for.
        if self.open.get(&bot).is_some_and(|open| open.job.is_some()) {
            self.listen(cx);
        }
        cx.notify();
    }

    pub fn end_call(&mut self, cx: &mut Context<Self>) {
        if let Some(call) = self.call.take() {
            call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
        }
        cx.notify();
    }

    // Tapping the bot while it talks cuts it off, and after a problem tries again.
    pub fn interrupt(&mut self, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        if let Some(mut voice) = call.voice.take() {
            _ = voice.kill();
        }
        call.trouble = None;
        if !call.waiting {
            self.listen(cx);
        }
        cx.notify();
    }

    fn listen(&mut self, cx: &mut Context<Self>) {
        match &self.call {
            Some(call) if self.on_screen(call.bot) => {
                call.hearing.update(cx, |hearing, cx| hearing.start(cx));
            }
            Some(_) => self.end_call(cx),
            None => {}
        }
    }

    // Never listen for a bot that isn't on screen.
    fn on_screen(&self, bot: i64) -> bool {
        let new_bot = self.editing.as_ref().is_some_and(|editing| editing.id.is_none());
        self.stage == Stage::Ready && self.current == Some(bot) && !new_bot
    }

    fn heard(&mut self, event: &SpeechEvent, cx: &mut Context<Self>) {
        let Some(bot) = self.call.as_ref().map(|call| call.bot) else { return };
        if !self.on_screen(bot) {
            return self.end_call(cx);
        }
        let Some(call) = &mut self.call else { return };
        match event {
            SpeechEvent::Partial(_) => {
                let hearing = call.hearing.clone();
                call._pause = Some(cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(PAUSE).await;
                    hearing.update(cx, |hearing, cx| hearing.stop(cx));
                }));
            }
            SpeechEvent::Final(text) if text.trim().is_empty() => self.listen(cx),
            SpeechEvent::Final(text) => {
                let said = self
                    .open
                    .get(&call.bot)
                    .and_then(|open| open.job.as_ref())
                    .map(|job| job.say(text.trim()));
                match said {
                    Some(Ok(())) => call.waiting = true,
                    Some(Err(error)) => self.speak(&error.to_string(), cx),
                    None => self.speak("This bot is only a demo, so it can't answer.", cx),
                }
                self.scroller.update(cx, |scroller, cx| scroller.scroll_to_end(cx));
            }
            SpeechEvent::Error(error) => call.trouble = Some(trouble(error).into()),
            _ => {}
        }
        cx.notify();
    }

    pub fn call_heard(&mut self, id: i64, update: &Update, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        if call.bot != id {
            return;
        }
        match update {
            Update::Working(false) if call.waiting => {
                call.waiting = false;
                let lines = self.open.get(&id).map(|open| &open.lines[..]).unwrap_or_default();
                let reply =
                    lines.iter().rev().take_while(|line| !matches!(line, Line::Ask(_))).find_map(
                        |line| match line {
                            Line::Reply(text) => Some(spoken(text)),
                            _ => None,
                        },
                    );
                self.speak(reply.as_deref().unwrap_or("Done."), cx);
            }
            Update::Added(Line::Card { .. }) => {
                self.speak("There's something on your screen for you to answer.", cx)
            }
            _ => {}
        }
    }

    // Reads the text out with the Mac's own voice, then listens again unless a reply is still
    // coming.
    fn speak(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
        if let Some(mut voice) = call.voice.take() {
            _ = voice.kill();
        }
        let voice = Command::new("/usr/bin/say")
            .args(["-f", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut voice) = voice else { return self.listen(cx) };
        if let Some(mut stdin) = voice.stdin.take() {
            _ = stdin.write_all(text.as_bytes());
        }
        call.voice = Some(voice);
        call._voice = Some(cx.spawn(async move |chat, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let done = chat.update(cx, |chat, cx| {
                    let Some(call) = &mut chat.call else { return true };
                    let Some(voice) = &mut call.voice else { return true };
                    if matches!(voice.try_wait(), Ok(None)) {
                        return false;
                    }
                    call.voice = None;
                    if !call.waiting {
                        chat.listen(cx);
                    }
                    cx.notify();
                    true
                });
                if done.unwrap_or(true) {
                    break;
                }
            }
        }));
        cx.notify();
    }
}

fn trouble(error: &SpeechError) -> String {
    match error {
        SpeechError::PermissionDenied => {
            "Numo can't hear you. Allow the microphone and speech recognition for Numo in System Settings, Privacy & Security.".into()
        }
        SpeechError::NoInputDevice => "No microphone is connected.".into(),
        SpeechError::Unsupported => {
            "This Mac can't recognise speech offline yet. Turn on Dictation in System Settings, Keyboard, then try again.".into()
        }
        error => format!("Couldn't hear you: {error}."),
    }
}

// A reply as it sounds: tables, code and markdown marks are for reading.
fn spoken(reply: &str) -> String {
    let mut code = false;
    let mut out = Vec::new();
    for line in reply.lines().map(str::trim) {
        if line.starts_with("```") {
            code = !code;
            continue;
        }
        if code || line.starts_with('|') || line.is_empty() {
            continue;
        }
        out.push(line.trim_start_matches(['#', '-', '*', '>', ' ']).replace(['*', '`'], ""));
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::spoken;

    #[test]
    fn replies_are_read_without_markdown() {
        let reply =
            "## Found\n\n- **March** has `three`\n| File | Total |\n|---|---|\n```\nls\n```\nDone.";
        assert_eq!(spoken(reply), "Found March has three Done.");
    }
}
