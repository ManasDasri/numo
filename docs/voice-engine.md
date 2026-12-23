# Calls

How a call hears you, talks back and keeps the work separate from both.

## Three things run side by side

- **Listening** (`crates/core/src/floor.rs`, `turn.rs`, `vad.rs`, `crates/app/src/audio.rs`): the mic goes through macOS voice processing (echo cancellation) into Apple's on-device recognizer and a voice detector. `Floor` decides whether you're still holding the floor or have finished your turn. `Ear` decides what words heard while the bot talks mean.
- **Talking** (`crates/app/src/call.rs`): each sentence of a reply becomes sound in memory (ElevenLabs if you added a key, else the Mac's voice) and plays through the same engine as the mic, so the canceller knows what to take out.
- **Work** (`crates/core/src/job.rs`): one job per bot. Talking over the bot changes what's playing, not the work. Only "cancel the job" (or the stop button) stops it, and hanging up never does.

## Rules the code keeps

- Silence doesn't end a turn, and neither does the recognizer finishing a segment. The turn ends when `Floor` decides, and is sent once. Voice after a decision cancels it, so a late final or a stale score never sends half a thought.
- A reply that arrives while you're mid-thought waits until you've finished.
- Cutting in stops the voice at once and drops everything queued. A late sound from before the cut is never played.
- A bare "stop", "wait" or "no" quiets the bot and sends nothing. The bot's own "no" coming back through the mic is never taken as yours.
- The bot's next turn is told roughly how much of its answer you heard before you cut in. The whole answer stays in the chat.
- Nothing said out loud approves a change. That still takes a click.
- Muting, hanging up, switching bot, signing in or quitting lets go of the mic.

## When your turn ends

`Floor` (`floor.rs`) keeps each turn through `Idle → Speaking → Pause → Holding or Ready → Committed`. The recognizer's segments are joined into one turn. A revised final replaces its own segment, and an empty final can't erase what was already heard. Every bit of voice bumps a generation number, so nothing decided before it can end the turn.

What it weighs, at each pause:

- How long the voice has actually been quiet, from `vad.rs`. It measures loudness over the room's learned noise, in 20 ms frames of the echo-cancelled sound, and times a pause from the last loud frame, not from the recognizer's last callback.
- Your pauses this call. `Cadence` keeps your last 24 pauses within a thought (0.25 to 4.5 s), and waits a little past their 90th percentile. That's pulled towards a 0.8 s prior until there are a few, so one odd pause doesn't swing it. It keeps timing only, never sound or words, and starts afresh each call.
- Whether the words hand the turn over ("go ahead", "that's it", "what do you think"), and whether a short "yeah" or "both" answers a question the bot just asked. Either ends the turn after 0.35 s.
- Whether the request starts work ("review", "make", "delete"…). Starting on half a request costs more than a slower answer, and a restriction often follows ("but only…"), so these wait at least 1.5 s.
- An end-of-turn model's score, when there is one (see below).

| | |
|---|---|
| A clear question, or a sure finish | 0.35 s, or a third of your long pause if that's more |
| A request that starts work | at least 1.5 s |
| Unsure | 1.5 to 2.5 s, from your pauses |
| Sounds unfinished | up to 4.5 s (3 s without the model), then sent marked as maybe unfinished. The bot is then asked to check rather than start work |
| A quiet "mm-hm" | at most once a turn, 2.2 s into a pause that sounds unfinished, and not again within 25 s. Your next word stops it |
| One unclear word over the bot | the voice pauses for up to 0.8 s, then carries on |
| "On it." | after 1.5 s of silence once sent, at most every 30 s |
| Mic kept from just before listening starts | 400 ms, in memory |

Send now on the call screen ends the turn at once. So does saying "go ahead".

These numbers are starting points, not measurements of real speech. See "What's measured" below.

### The end-of-turn model

The plan is [Smart Turn v3.2](https://github.com/pipecat-ai/smart-turn) (BSD-2-Clause, code and weights). It's a Whisper Tiny encoder with a classifier, 8.7 MB quantized for CPU. It hears the last 8 s of the turn at 16 kHz, padded with silence at the start, and gives the probability that the turn is complete. Because it hears intonation, it can tell a finished "review the code." from a "review the code…" that's still going.

What's here already:

- The policy that uses its score. Scores come back tagged with a generation, and a score for an older generation is dropped.
- The audio it needs: the turn's last 8 s, kept in memory from just before the voice starts, and cleared when the turn ends, on mute and on hang-up.
- Its input features (`features.rs`). These are Whisper's log-mel spectrogram, written in Rust and pinned to a numpy version of the Hugging Face extractor (`scripts/turn-features.py`) to within 2e-4.

What's not here yet: the model file and something to run it. Neither is in the repo, and both need a download. Until then the call says nothing about meaning. It uses the word-based waits above, which are slower on purpose.

### What's measured

`cargo test -p numo-core baseline_against -- --nocapture` runs five scripted turns from the spec through the #39 timer and through `Floor`. Words arrive every 280 ms, the pauses are as written, and a stand-in plays the model. #39 sent part of a thought early 6 times; `Floor` did once. That one is "Make a report." [1.5 s] "Actually, do not send it anywhere.", which is sent as two turns, leaving the second as a correction for the bot.

These are scripts, not people. There are no recordings of real speech yet. So there are no real numbers for early sends, missed turn ends, or the delay from the end of speech to the bot answering.

## Privacy

- Speech is recognized on the Mac only (`requiresOnDeviceRecognition`). Mic sound is never written anywhere and never leaves the Mac.
- With an ElevenLabs key, each reply's text goes to ElevenLabs, and the sound comes back into memory. The key stays in the Keychain and is passed to `curl` on stdin, never in its arguments.
- The Mac's voice is rendered into a private folder (`0700`), read back and deleted at once. The folder is cleared at the end of each call and at the next start.

## What it can't do yet

- Text decides what's echo. If voice processing is off, quoting the bot word for word reads as echo.
- Some devices can't do voice processing. The call then says headphones work best.
- AirPods switch to their call mode during a call, which sounds lower quality. That's macOS.
- How much of a sentence you heard is estimated from playback time, not measured from the speaker.
- There is no push-to-talk yet.
- The voice detector measures loudness. In a loud room, or with someone talking nearby, it can take noise for voice, which only makes the call wait longer.
- English only. The word lists and the stand-in timing are English. Nothing has been tested in another language.

## Checking it by hand

Use the bundled app (`sh scripts/bundle.sh`, then open `target/Numo.app`), because only the signed bundle has the mic entitlement. On each of built-in speakers, wired headphones and AirPods:

1. Ask something with a long answer, and stay quiet. It should read the whole answer and send nothing by itself.
2. Say "stop" halfway through. It should go quiet within a moment and send nothing.
3. Say "wait, only the March ones" over it. It should stop, and the chat should show "wait, only the March ones" with none of the bot's words in front.
4. Say "mm-hm" while it talks. It should carry on.
5. Cough or tap the desk while it talks. It may pause briefly, then carry on.
6. Start a long job, then say "cancel the job". It should say "Stopped." and the chat should show Stopped.
7. Start a job and hang up. The job should finish.
8. Say "check the invoices and…", pause for a second, then go on. It should wait for you.
11. Say "Review the changes I made today", pause about a second, then "but only look at authentication". The chat should show one message with both.
12. Say "I was thinking, uh…", wait three seconds, then finish the thought. It should wait, perhaps with one quiet "mm-hm", and send one message.
13. Ask "What changed?" and stop. It should answer within about a second.
14. After the bot asks a yes-or-no question, say "yeah". It should go on at once.
9. Plug in or unplug headphones mid-call. The call should keep going within a second or two.
10. Do 1 to 4 with music playing in another app.
