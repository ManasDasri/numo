<a href="https://github.com/sponsors/ManasDasri"><img align="right" src="site/signs/8.svg" width="160" alt="Sponsor Numo and put your logo here"></a>

<img src="assets/icon.svg" width="96" alt="">

# Numo

A team of bots for your Mac. Open source, private and simple.

Make a bot for each kind of work: a researcher, a code fixer, one for receipts. Pick its shape and colour, name it, say what it does, and give it a soul: how it talks and what it cares about. A soul is plain Markdown, so an OpenClaw `SOUL.md` pastes straight in. Each bot thinks with Claude or ChatGPT, with its own model and effort, so a receipts bot can run on Haiku while a code fixer runs on Opus. ChatGPT bots run through OpenAI's Codex, which keeps its own folder inside Numo's, away from your Codex setup, and nothing it hears is saved. The gear next to a bot's name opens its settings beside the chat. The phone in a bot's header starts a call: talk, pause, and the bot gets to work. It starts answering as soon as its first sentence is ready, keeps listening so you can cut in or add to the job, says each new step as it gets there, and tells you out loud when it's done. Replies use your Mac's voice, or any voice on your ElevenLabs account once you add your own key (then each reply's text goes to ElevenLabs). Speech is turned into text on your Mac, and a spoken "yes" never approves a change; that still takes a click. The ring at the top of the sidebar shows how much of your Claude or ChatGPT plan you've used, and clicking it shows every limit and when each one resets. Message a bot directly, or ask your main bot, which brings in the right one, checks its quotes against your files and gives you one answer. Numo is the main bot to begin with, and you can pick another. In the main bot's settings you can pick which AI each kind of helper task goes to (quick tasks, research or code), and when one AI is near its plan limit it asks before using the other. Bots keep memories between chats, for every bot, one bot or one folder. Each one shows in the chat when it's kept and in the bot's details, where you can change it or forget it.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/numo-dark.jpg">
  <img src="site/numo-light.jpg" alt="Numo's window, with Numo reporting back on a question it passed to the Receipts bot">
</picture>

**Status: early, and Mac only.** Bots can read text, PDFs, Word files, photos and scans, sort and rename files, and write text files such as tables and code. They can't run programs or tests, use websites, send email or delete anything. There's no signed download yet, so for now you build it yourself.

## Run it

You need a Mac, [Rust](https://rustup.rs) and [Claude Code](https://code.claude.com/docs/en/setup). Full Xcode isn't needed, only the command line tools.

```sh
scripts/bundle.sh
open target/Numo.app
```

Numo runs the Claude Code already on your computer. If you aren't signed in, it opens Claude Code's own sign-in page, and never sees that login. Replies count towards your Claude plan's limits. You can use an Anthropic API key instead, and then each run stops at $5, plus $1 for each helper.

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

Numo is free, with no paid version. Sponsors pay for the work, from $7 a month, and get their logo here and on the website. They don't get your data, ads in the app or a say in what the bots do.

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
- `site`: the website. Its bots come from the app: `NUMO_DRAW=1 cargo test -p numo` draws them again.

To run a job without the window, saying yes to every change:

```sh
cargo run -p numo-core --example run -- <folder> "<request>"
```

Numo is an independent project, not affiliated with or endorsed by Anthropic.

Licensed under [Apache-2.0](LICENSE). The bundled Ponytail skill is MIT, © DietrichGebert ([licence](crates/core/skills/PONYTAIL-LICENSE)).
