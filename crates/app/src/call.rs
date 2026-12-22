use std::{
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};

use gpui_kit::component::speech::{SpeechError, SpeechEvent, SpeechState};
use gpui_kit::*;
use numo_core::{Line, Update};

use crate::chat::{Chat, Stage, home};

// How long the user can pause before what they said is sent.
const PAUSE: Duration = Duration::from_millis(1300);
// The keychain entry for the user's ElevenLabs key.
pub const VOICE_KEY: &str = "numo-elevenlabs-key";
// The voice in ElevenLabs' own examples, and its fastest model.
const VOICE: &str = "JBFqnCBsd6RMkjVDRZzb";
const MODEL: &str = "eleven_flash_v2_5";

pub struct Call {
    pub bot: i64,
    pub hearing: Entity<SpeechState>,
    // Said and not answered yet.
    pub waiting: bool,
    pub trouble: Option<SharedString>,
    voice: Option<Child>,
    // Fetching the reply's sound from ElevenLabs.
    preparing: bool,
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
        match (self.voice.is_some() || self.preparing, self.waiting) {
            (true, _) => Phase::Speaking,
            (false, true) => Phase::Thinking,
            (false, false) => Phase::Listening,
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        if let Some(voice) = &mut self.voice {
            _ = voice.kill();
        }
        clear_voice();
    }
}

impl Chat {
    pub fn start_call(&mut self, cx: &mut Context<Self>) {
        let Some(bot) = self.current else { return };
        self.end_call(cx);
        let hearing = cx.new(SpeechState::new);
        // Leave the live captions in SpeechState exactly as heard.
        let heard = cx.subscribe(&hearing, |chat, _, event: &SpeechEvent, cx| match event {
            SpeechEvent::Final(text) => chat.heard(&SpeechEvent::Final(clean(text).into()), cx),
            _ => chat.heard(event, cx),
        });
        self.call = Some(Call {
            bot,
            hearing,
            waiting: false,
            trouble: None,
            voice: None,
            preparing: false,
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
        (call.preparing, call._voice, call.trouble) = (false, None, None);
        clear_voice();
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

    // Reads the text out with ElevenLabs if the user gave a key, else with the Mac's own voice,
    // then listens again unless a reply is still coming.
    fn speak(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        call.hearing.update(cx, |hearing, cx| hearing.cancel(cx));
        if let Some(mut voice) = call.voice.take() {
            _ = voice.kill();
        }
        let (Some(key), Ok(folder)) = (self.voice_key.clone(), voice_folder()) else {
            return self.play(mac_voice(text), cx);
        };
        call.preparing = true;
        let text = text.to_owned();
        call._voice = Some(cx.spawn(async move |chat, cx| {
            let said = text.clone();
            let audio = cx.background_spawn(async move { eleven(&key, &said, &folder) }).await;
            _ = chat.update(cx, |chat, cx| {
                let Some(call) = &mut chat.call else { return };
                call.preparing = false;
                match audio {
                    Ok(audio) => chat.play(Command::new("/usr/bin/afplay").arg(audio).spawn(), cx),
                    Err(error) => {
                        let bot = call.bot;
                        if let Some(open) = chat.open.get_mut(&bot) {
                            open.problem = Some(format!("ElevenLabs didn't answer ({error}), so the Mac's voice read that.").into());
                        }
                        chat.play(mac_voice(&text), cx);
                    }
                }
            });
        }));
        cx.notify();
    }

    fn play(&mut self, voice: io::Result<Child>, cx: &mut Context<Self>) {
        let Some(call) = &mut self.call else { return };
        let Ok(voice) = voice else { return self.listen(cx) };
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
            clear_voice();
        }));
        cx.notify();
    }

    pub fn save_voice_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.voice_input.read(cx).value().trim().to_owned();
        if key.is_empty() {
            return;
        }
        if !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            self.voice_problem = Some("That doesn't look like an ElevenLabs key.".into());
            return cx.notify();
        }
        let saved = cx.write_credentials(VOICE_KEY, "api-key", key.as_bytes());
        cx.spawn_in(window, async move |chat, cx| {
            let saved = saved.await;
            _ = chat.update_in(cx, |chat, window, cx| {
                match saved {
                    Ok(()) => {
                        chat.voice_key = Some(key);
                        chat.voice_problem = None;
                        chat.voice_input.update(cx, |input, cx| input.set_value("", window, cx));
                    }
                    Err(error) => {
                        chat.voice_problem = Some(format!("Couldn't save the key: {error}").into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn forget_voice_key(&mut self, cx: &mut Context<Self>) {
        let deleted = cx.delete_credentials(VOICE_KEY);
        cx.spawn(async move |chat, cx| {
            let deleted = deleted.await;
            _ = chat.update(cx, |chat, cx| {
                match deleted {
                    Ok(()) => chat.voice_key = None,
                    Err(error) => {
                        chat.voice_problem =
                            Some(format!("Couldn't remove the key: {error}").into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn mac_voice(text: &str) -> io::Result<Child> {
    let mut voice = Command::new("/usr/bin/say")
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = voice.stdin.take() {
        stdin.write_all(text.as_bytes())?;
    }
    Ok(voice)
}

// A reply is already in the encrypted record, so its text and sound aren't kept anywhere else.
// ponytail: a request still running when this clears can leave its file until the next clear.
pub fn clear_voice() {
    _ = home().map(|home| fs::remove_dir_all(home.join("voice")));
}

fn voice_folder() -> io::Result<PathBuf> {
    let folder = home()?.join("voice");
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

// Turns a reply into speech with ElevenLabs and returns where the sound was saved.
fn eleven(key: &str, text: &str, folder: &Path) -> io::Result<PathBuf> {
    let (body, audio) = (folder.join("reply.json"), folder.join("reply.mp3"));
    clear_voice();
    fs::create_dir_all(folder)?;
    fs::write(&body, serde_json::json!({ "text": text, "model_id": MODEL }).to_string())?;
    let mut curl = Command::new("/usr/bin/curl")
        .args(["-sS", "--fail", "--max-time", "30", "-K", "-"])
        .args(["-H", "Content-Type: application/json", "--data-binary"])
        .arg(format!("@{}", body.display()))
        .arg("-o")
        .arg(&audio)
        .arg(format!(
            "https://api.elevenlabs.io/v1/text-to-speech/{VOICE}?output_format=mp3_44100_128"
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    // The key goes in on stdin, so it never shows in the list of running programs.
    if let Some(mut stdin) = curl.stdin.take() {
        stdin.write_all(format!("header = \"xi-api-key: {key}\"\n").as_bytes())?;
    }
    let done = curl.wait_with_output();
    _ = fs::remove_file(&body);
    let done = done?;
    if done.status.success() {
        return Ok(audio);
    }
    let said = String::from_utf8_lossy(&done.stderr);
    Err(io::Error::other(match said.rsplit(' ').next().map(str::trim) {
        Some("401") => "it turned the key down".into(),
        Some("402" | "429") => "your ElevenLabs plan is used up for now".into(),
        _ => said.trim().trim_start_matches("curl: ").to_owned(),
    }))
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

// Leave ambiguous words like "like" and "well" for the bot to interpret.
fn clean(text: &str) -> String {
    let mut out = String::new();
    let mut previous = "";
    let mut quoted = false;
    for word in text.split_whitespace() {
        let quotes = word.matches(['"', '“', '”', '`']).count();
        let literal = quoted || quotes > 0;
        quoted ^= quotes % 2 == 1;
        let key = word.trim_end_matches([',', '.', '?', '!', '…']).to_ascii_lowercase();
        let filler =
            matches!(key.as_str(), "um" | "umm" | "ummm" | "uh" | "uhh" | "uhhh" | "erm" | "hmm");
        let stutter = previous.eq_ignore_ascii_case(word)
            && matches!(key.as_str(), "i" | "we" | "the" | "can" | "could" | "what" | "please");
        if !literal && (filler || stutter) {
            if out.ends_with(',') {
                out.pop();
            }
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
        previous = word.trim_end_matches(',');
    }
    out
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

    #[test]
    fn only_clear_hesitations_drop_out() {
        use super::clean;
        assert_eq!(
            clean("Um, could could you, uh, check the the totals?"),
            "could you check the totals?"
        );
        assert_eq!(clean("Hmm…  uh, um."), "");
        assert_eq!(
            clean("I, um, I like 4 4, no, 5. Don't change um.txt."),
            "I like 4 4, no, 5. Don't change um.txt."
        );
        assert_eq!(clean("Find “well um I I” in `um`."), "Find “well um I I” in `um`.");
    }
}
