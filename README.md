# Numo

One assistant that keeps a whole job straight, in a small native app.

You talk to Numo in one chat. You pick a folder and say what you want. It plans the job, does the reading, shows you every change before it makes it, and can undo it afterwards. It's written in Rust with [GPUI](https://github.com/zed-industries/gpui), so there is no bundled browser.

**Status: early, Mac only.** Numo can read text, PDFs, Word files, photos and scans, sort and rename files, and write text files such as tables. It can't send email, use websites or delete anything. The plan is in [docs/plan.md](docs/plan.md).

## Run it

You need a Mac, [Rust](https://rustup.rs) and [Claude Code](https://code.claude.com/docs/en/setup). Full Xcode isn't needed, only the command line tools.

```sh
cargo run --release
```

To build an app you can keep in Applications:

```sh
scripts/bundle.sh
```

That makes `target/Numo.app`, about 19 MB. It's signed for your own Mac only. Sharing it needs an Apple Developer ID, passed as `SIGN_AS`, and Apple's notarization.

Numo runs the Claude Code app already on your computer. If you aren't signed in, it opens Claude Code's own sign-in page. Numo never sees or stores that login, and replies count towards your Claude plan's limits.

You can use an Anthropic API key instead, from the Numo menu. It's kept in your Mac's keychain and passed only to Claude Code. Each run stops at $5, plus $1 for each helper.

What it reads from your folder is sent to Anthropic, the same as when you use Claude Code yourself.

## What a bot can touch

- Only the folder you pick. Paths and links that lead outside it are refused, and so are hidden files.
- Only Numo's own tools. Claude Code's built-in tools, including the shell, are switched off.
- Nothing changes until you say yes, unless you turn off "Ask before changing files" for that job.
- Every set of changes can be undone, unless you've edited those files since. Nothing is ever deleted.
- Helpers can only read. Their quotes are checked word for word against your files.

These rules are code, not requests to the model. They live in [`folder.rs`](crates/core/src/folder.rs), [`changes.rs`](crates/core/src/changes.rs) and [`job.rs`](crates/core/src/job.rs), and have tests.

Numo reads up to about 50 files by itself and uses helpers for bigger piles. Helpers run on Claude Sonnet. The reason is in [docs/measurements.md](docs/measurements.md).

## Layout

- `crates/core`: jobs, tools, the record and the Claude Code connection. No window needed.
- `crates/app`: the window.

To run a job without the window, saying yes to every change:

```sh
cargo run -p numo-core --example run -- <folder> "<request>"
```

Numo is an independent project, not affiliated with or endorsed by Anthropic.

Licensed under [Apache-2.0](LICENSE).
