# Calls

How a call hears you, talks back and keeps the work separate from both.

## Three things run side by side

- **Listening** (`crates/core/src/turn.rs`, `crates/app/src/audio.rs`): the mic goes through macOS voice processing (echo cancellation) into Apple's on-device recognizer. `Ear` decides when you've finished, and what words heard while the bot talks mean.
- **Talking** (`crates/app/src/call.rs`): each sentence of a reply becomes sound in memory (ElevenLabs if you added a key, else the Mac's voice) and plays through the same engine as the mic, so the canceller knows what to take out.
- **Work** (`crates/core/src/job.rs`): one job per bot. Talking over the bot changes what's playing, not the work. Only "cancel the job" (or the stop button) stops it, and hanging up never does.

## Rules the code keeps

- Each listening session's words are sent at most once. A pause timer from an earlier session never ends a later one.
- Cutting in stops the voice at once and drops everything queued. A late sound from before the cut is never played.
- A bare "stop", "wait" or "no" quiets the bot and sends nothing. The bot's own "no" coming back through the mic is never taken as yours.
- The bot's next turn is told roughly how much of its answer you heard before you cut in. The whole answer stays in the chat.
- Nothing said out loud approves a change. That still takes a click.
- Muting, hanging up, switching bot, signing in or quitting lets go of the mic.

## Timing

All of these are in `turn.rs` and can be tuned.

| | |
|---|---|
| A short finished turn | 0.6 s pause |
| A longer finished turn | 0.9 s |
| Ends on "and", "um", a comma, half a number | 1.6 s (also the longest wait) |
| One unclear word over the bot | the voice pauses for up to 0.8 s, then carries on |
| "On it." | after 1.5 s of silence, at most every 30 s |
| Mic kept from just before listening starts | 400 ms, in memory |

Anyone who pauses a lot can press Send now on the call screen.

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
9. Plug in or unplug headphones mid-call. The call should keep going within a second or two.
10. Do 1 to 4 with music playing in another app.
