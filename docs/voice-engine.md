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
- "How's it going?" and other short status questions during a job are answered by `progress::report` from the job's real state: the plan step it's on, the helpers working, finished or failed, and an open question card. Nothing is sent to the AI and the job isn't steered.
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

It's [Smart Turn v3.2](https://github.com/pipecat-ai/smart-turn) by Daily (BSD-2-Clause, code and weights), a Whisper Tiny encoder with a classifier. It hears the last 8 s of the turn at 16 kHz, padded with silence at the start, and gives the probability that the turn is complete. Because it hears intonation, it can tell a finished "review the code." from a "review the code…" that's still going.

- **The file** is `crates/core/models/smart-turn-v3.2-cpu.onnx`, the 8-bit CPU build, built into the app. It was downloaded from the pinned upstream revision `f766f81d3cfdf7737ac64aad813d91bbfd56bf93`, and `crates/core/models/README.md` has where from. Its SHA-256 (`2bb02631…967e4f`) matches Hugging Face's metadata, and it's checked before every load, and by a test. Nothing is downloaded when the app runs.
- **It runs** in [tract](https://github.com/sonos/tract) 0.23.12, pinned. That's pure Rust on the CPU, in Numo's own process, with no Python, no service and no network. The model's saved intermediate shapes fix the batch at 1 in places and leave it open in others, so tract is told to ignore them and work the shapes out from the input, which is `[1, 80, 800]`.
- **Its input** (`features.rs`) is Whisper's log-mel spectrogram, in Rust with `rustfft`. It's pinned to a numpy version of the Hugging Face extractor (`scripts/turn-features.py`) to within 2e-4.
- **When** it scores: 150 ms into a pause, on a background thread, tagged with the turn's generation. A score that comes back after the user has gone on is dropped.
- **Its memory**: it's loaded when a call starts and freed when the call ends, because it takes about 87 MB (`footprint`), more than the rest of Numo at rest.
- **If it can't load or run**, the call goes by words alone, waits longer, and says so on the call screen.

Measured on an Apple silicon Mac, release build, 23 December 2026 (`cargo run --release -p numo-core --example turn_probe`):

| | |
|---|---|
| Loading (checksum, parse, optimize) | 110 to 130 ms, once per call, in the background |
| One score (features 13 ms, model about 45 ms) | 58 to 59 ms median |
| Memory while loaded | 87 MB footprint, 109 MB resident |
| The app, with the model and tract | download 9.5 → 23.3 MB, on disk 22 → 48 MB. The model is 8.7 MB of that, and most of the rest is tract's code |

The same probe scores ten phrases read by the Mac's own voice (`say`), each followed by 200 ms of silence. Complete ones scored 0.88 to 0.95 ("What changed?" 0.923, "Make a report." 0.950). Unfinished ones scored 0.006 to 0.089 ("Can you check the" 0.089, "I was thinking, uh" 0.006). That's a synthetic voice, not people. It shows the pipeline works end to end, not how accurate the model is on real speech.

Compared with ONNX Runtime 1.19.2, run with Pipecat's settings on the same ten clips (`scripts/turn-reference.py`, then the `turn_compare` example):

- **The features are identical**: on every clip, all 64,000 values match the numpy reference exactly.
- **The scores differ a little.** tract against ONNX Runtime differs by 0.03 on average and 0.13 at most. The worst is "Can you check the": 0.089 here, 0.221 in ONNX Runtime. All ten fall on the same side of 0.5.
- **Why:** the model is quantized as quantize-dequantize pairs around float operations, 78 and 114 of them, and its output is sensitive to how that 8-bit maths is done. ONNX Runtime disagrees with itself by up to 0.08 between all optimizations and none ("Can you check the": 0.221 against 0.140). tract is a third way, within about 0.05 of ONNX Runtime with none.

So a score near a threshold can land on either side, depending on the runtime. The unquantized 32 MB build of the model would likely be steadier, but it hasn't been tried.

### What's measured

`cargo test -p numo-core baseline_against -- --nocapture` runs five scripted turns from the spec through the #39 timer and through `Floor`. Words arrive every 280 ms, the pauses are as written, and a stand-in plays the model. #39 sent part of a thought early 6 times; `Floor` did once. That one is "Make a report." [1.5 s] "Actually, do not send it anywhere.", which is sent as two turns, leaving the second as a correction for the bot.

These are scripts, not people. There are no recordings of real speech yet. So there are no real numbers for early sends, missed turn ends, or the delay from the end of speech to the bot answering.

The thresholds in `floor.rs` (finished at 0.85 or more, unfinished below 0.5) haven't been tuned on real speech either. Tuning them needs recordings of real turns, with consent, marked where each turn truly ended.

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
15. Start a job that hands work to helpers, then ask "what are you doing?". It should name the real step and helpers, and the job should carry on.
