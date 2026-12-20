# Numo

One assistant that keeps a whole job straight, in a small native app.

You talk to Numo in one chat. It plans the job, hands parts to helpers, checks what they bring back and gives you one answer. It's written in Rust with [GPUI](https://github.com/zed-industries/gpui), so there is no bundled browser.

**Status: early trial.** Today Numo can chat and look inside a folder you pick. It can't change anything yet. The plan is in [docs/plan.md](docs/plan.md).

## Run it

You need a Mac, [Rust](https://rustup.rs) and [Claude Code](https://code.claude.com/docs/en/setup). Full Xcode isn't needed, only the command line tools.

```sh
cargo run --release
```

Numo runs the Claude Code app already on your computer. If you aren't signed in, it opens Claude Code's own sign-in page. Numo never sees or stores that login. Replies count towards your Claude plan's limits.

## What a bot can touch

- Only the folder you pick. Paths and links that lead outside it are refused.
- Only Numo's own tools. Claude Code's built-in tools, including the shell, are switched off.

The rules live in [`crates/core/src/tools.rs`](crates/core/src/tools.rs), and have tests.

## Layout

- `crates/core`: tools, the tool server and the Claude Code connection. No window needed.
- `crates/app`: the window.

Numo is an independent project, not affiliated with or endorsed by Anthropic.

Licensed under [Apache-2.0](LICENSE).
