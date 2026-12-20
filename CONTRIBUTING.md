# Contributing

Open an issue before a large change, so nobody builds something twice.

Before you open a pull request, run what CI runs:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Two rules for anything a bot can do:

- The limit is enforced in code, in `crates/core`. Asking the model nicely doesn't count.
- It comes with a test that tries to break it.

Contributions are accepted under Apache-2.0, the same licence as the project.
