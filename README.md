<a href="https://github.com/sponsors/ManasDasri"><img align="right" src="site/signs/8.svg" width="160" alt="Sponsor Numo and put your logo here"></a>

<img src="assets/icon.svg" width="96" alt="">

# Numo

A team of bots for your Mac. Open source, private and simple.

Make a bot for each kind of work: a researcher, a code fixer, one for receipts. Talk to it in a chat or on a call, and it works in the folders you give it, asking before it changes anything.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/numo-dark.jpg">
  <img src="site/numo-light.jpg" alt="Numo's window, with Numo reporting back on a question it passed to the Receipts bot">
</picture>

**Status: early, and Mac only.** Bots can read text, PDFs, Word files, photos and scans, sort and rename files, and write text files such as tables and code. They can't run programs or tests, use websites, send email or delete anything. There's no signed download yet, so for now you build it yourself.

## Your bots

- **Make one in a minute.** Pick its shape and colour, name it, say what it does, and give it a soul: how it talks and what it cares about. A soul is plain Markdown, so an OpenClaw `SOUL.md` pastes straight in.
- **Or start from the library.** 24 ready-made bots in six kinds: files, money, writing, code, research and home. Pick one and change anything you like.
- **Each thinks with Claude or ChatGPT**, with its own model and effort, so a receipts bot can run on Haiku while a code fixer runs on Opus. ChatGPT bots run through OpenAI's Codex, which keeps its own folder inside Numo's, away from your Codex setup, and nothing it hears is saved.
- **One main bot brings in the others.** Message a bot directly, or ask your main bot, which brings in the right one, checks its quotes against your files and gives you one answer. Numo is the main bot to begin with, and you can pick another. In the main bot's settings you choose which AI each kind of helper task goes to (quick tasks, research or code). When one AI is near its plan limit, it asks before using the other.
- **Folders.** Give a bot one folder, or more. It sees only those.
- **Memory.** Bots keep memories between chats, for every bot, one bot or one folder. Each one shows in the chat when it's kept and in the bot's details, where you can change it or forget it.
- **Your plan at a glance.** The ring at the top of the sidebar shows how much of your Claude or ChatGPT plan you've used. Click it to see every limit and when each one resets.

The gear next to a bot's name opens its settings beside the chat.

## Calls

Press the phone in the message box. It rings, then just talk. The bot fills the top of the chat, and shrinks to a small bar when you ask, when the window is short, or when it needs a click from you.

- **It gives you room to think.** A pause doesn't end your turn. Numo learns how long you pause during the call, waits longer when you sound mid-thought, and waits a little longer still before starting work, in case a "but only…" follows. Say "go ahead", or press Send now, to hand over at once.
- **Talk over it to cut in.** It stops at once and keeps what you said. A nod like "mm-hm" doesn't stop it.
- **It keeps listening while it works**, so you can add to the job. It says each new step as it gets there, and tells you out loud when it's done.
- **Ask how it's going.** "What are you doing?" mid-job is answered from the job itself (the step it's on, which helpers are working or done, and whether it's waiting for you), so the answer is never made up and the work isn't interrupted.
- **Echo cancellation.** Calls use the Mac's own voice processing, so the mic leaves out the bot's voice. If a mic can't do that, the call says headphones work best.
- **Voices.** Replies use your Mac's voice, or any voice on your ElevenLabs account once you add your own key. Then each reply's text goes to ElevenLabs.
- **A spoken "yes" never approves a change.** That still takes a click.

**Better hearing.** Run `scripts/install-speech.sh` once to install a speech model, Cohere Transcribe 2.0 Nano, and the Silero speech detector (about 387 MB). Start a new call. When it says “Checked on this Mac”, Numo checks your words again when you pause. Apple supplies live captions and works on its own if the models are missing. Open **Voice → Test microphone** to try a phrase without sending it to your bot. Click **Done** to resume the call.

Speech is turned into text on your Mac. [docs/voice-engine.md](docs/voice-engine.md) has how calls work, what's measured and what isn't, and a list of checks to do by hand.

## Run it

You need a Mac, CMake, [Rust](https://rustup.rs) and [Claude Code](https://code.claude.com/docs/en/setup). Full Xcode isn't needed, only the command line tools.

```sh
scripts/bundle.sh
open target/Numo.app
```

Numo runs the Claude Code already on your computer. If you aren't signed in, it opens Claude Code's own sign-in page, and never sees that login. Replies count towards your Claude plan's limits. You can use an Anthropic API key instead, and then each run stops at $5, plus $1 for each helper.

## On the web

[numobots.vercel.app/app](https://numobots.vercel.app/app/) runs the team in your browser, with your own Anthropic API key. That key stays in the browser and goes only to Anthropic.

- **Numo runs the team.** It uses Claude Opus 5.6 and hands work to bots from the library on Claude Sonnet 5.6. You can change both in Settings.
- **Open a folder** in Chrome or Edge, and the bots can read its files. Saving a file always asks you first.
- **Call it.** The browser hears you and reads replies out. In Chrome and Edge, speech goes to the browser maker's service to be turned into text.

There's no undo, journal or Claude Code here; that's the Mac app. `scripts/web-check` drives the page against a stand-in API.

## In a code folder

- Bots search your code and skip hidden files, `node_modules` and whatever `.gitignore` names.
- They make small edits instead of rewriting files, and show you the diff before they save it.
- Code fixer, Reviewer and Docs writer are ready to pick when you make a bot.
- Developer bots can be given [Ponytail](https://github.com/DietrichGebert/ponytail) skills: write the least code that works, and review or audit a repo for what can be deleted. Code fixer and Reviewer come with them on; you can switch them off.
- They never run your code, so they tell you how to test a change.

## Private by default

- Numo has no server, no account and no analytics.
- Your chats and undo copies stay on your Mac, encrypted, with the key in your keychain.
- A bot sees only the folder you give it, and asks before it changes a file. You can undo its changes, unless you've edited those files since.
- **What a bot reads goes to the AI it thinks with**: Anthropic for Claude bots, OpenAI for ChatGPT bots. Your messages go there too.
- On a call, your voice is turned into text on your Mac. Replies are read by your Mac's voice, or by ElevenLabs if you add a key, and then each reply's text goes to ElevenLabs.
- Nothing else in Numo leaves your Mac.

[SECURITY.md](SECURITY.md) has the details and the limits.

## Small

It's written in Rust with [GPUI](https://github.com/zed-industries/gpui), with no web browser packed inside. [docs/measurements.md](docs/measurements.md) has the size, memory and speed, and how to check them.

## Sponsors

Sponsors help keep Numo free and open source. If it helps you or your team, you can sponsor it from $7 a month, and as a thank you your logo goes here and on the website.

<p align="center">
  <a href="https://github.com/sponsors/ManasDasri"><img src="site/signs/7.svg" width="160" alt="Your logo here"></a>
  <a href="https://github.com/sponsors/ManasDasri"><img src="site/signs/4.svg" width="160" alt="Your logo here"></a>
  <a href="https://github.com/sponsors/ManasDasri"><img src="site/signs/2.svg" width="160" alt="Your logo here"></a>
  <a href="https://github.com/sponsors/ManasDasri"><img src="site/signs/3.svg" width="160" alt="Your logo here"></a>
</p>

<p align="center"><a href="https://github.com/sponsors/ManasDasri"><b>Sponsor Numo</b></a></p>

## Layout

- `crates/core`: bots, tools, the encrypted record and the Claude Code connection. No window needed.
- `crates/app`: the window.
- `web`: the website, built with Astro into plain files: `cd web && npm ci && npm run build` writes `web/dist`.
- `site`: what the website and the app share: the browser version (`site/app`), the bots' pictures and the library. They come from the app: `NUMO_DRAW=1 cargo test -p numo` draws them again.

To run a job without the window, saying yes to every change:

```sh
cargo run -p numo-core --example run -- <folder> "<request>"
```

Numo is an independent project, not affiliated with or endorsed by Anthropic.

Licensed under [Apache-2.0](LICENSE). The bundled Ponytail skill is MIT, © DietrichGebert ([licence](crates/core/skills/PONYTAIL-LICENSE)).
