# Measurements

Taken on 20 December 2026, on an Apple silicon Mac running macOS 27.2.1.

| | Numo (stage 1) | OpenMausBot 0.1.213 |
|---|---|---|
| Size on disk | 19 MB | 838 MB |
| Memory, first screen | 45 MB | not measured |
| Memory, 2,000 messages and idle | 50 MB | not measured |
| Memory, 2,000 messages while streaming | 95 MB | not measured |

- Numo's size is the release binary. OpenMausBot's is the app inside `OpenMausBot-0.1.213-arm64.dmg`, which does more than Numo.
- Memory is the footprint reported by `footprint` for Numo's own process. Claude Code runs as a separate process and isn't included.
- OpenMausBot's memory isn't here because `spctl` rejected that build as not notarized, so it wasn't opened.

To repeat Numo's numbers, run `cargo build --release`, then `target/release/numo trial`.

## Do helpers help?

On the same day, Numo read 40 made-up service agreements, about 600 words each, and wrote a table of supplier, current fee, end date and notice period. Ten agreements had an amendment that changed the fee. One run each way.

| | Alone | With 4 helpers |
|---|---|---|
| Facts right | 160 of 160 | 160 of 160 |
| Time | 37 seconds | 68 seconds |
| Cost at list prices | $0.54 | $0.61 |

So Numo reads jobs of this size by itself. Bigger piles, where helpers might win, haven't been tested.
