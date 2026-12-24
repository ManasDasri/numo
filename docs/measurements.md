# Measurements

Taken on 20 December 2026, on an Apple silicon Mac running macOS 27.2.1, with the release build of Numo 0.0.1.

| | Numo | OpenMausBot 0.1.213 |
|---|---|---|
| Download | 9.5 MB | 347 MB |
| Size on disk | 22 MB | 838 MB |
| Time to a window | 0.3 seconds, or 1 to 2 the first time | not measured |
| Memory, first screen at rest | 59 MB | not measured |
| Memory, 2,000 messages, at rest | 48 to 61 MB | not measured |
| Memory, while drawing a reply | up to 106 MB | not measured |
| Processor, idle or waiting for you | 0% | not measured |
| Processor, writing a reply | 10 to 22% of one core | not measured |

- Since 23 December the app carries its own turn model, which takes the download to 23.3 MB and the size on disk to 48 MB. [voice-engine.md](voice-engine.md) has those numbers, and the model's memory during a call.
- OpenMausBot does more than Numo, so a smaller size isn't the whole story. Its sizes are for `OpenMausBot-0.1.213-arm64.dmg` and the app inside it.
- Its memory and speed aren't here because `spctl` rejected that build as not notarized, so it wasn't opened.
- Memory is what `footprint` reports for Numo's own process. Claude Code runs as a separate process and isn't included.
- The window was in front. Behind other windows, Numo uses less.
- The 2,000-message and reply figures are from four runs. The first screen is from one run of a slightly earlier build that day.
- Start-up is from six launches in a row of an earlier build that day. Other programs were using the Mac at the time.

To repeat Numo's numbers, run `scripts/bundle.sh`, then `target/Numo.app/Contents/MacOS/numo trial`.

## Do helpers help?

On the same day, Numo read 40 made-up service agreements, about 600 words each, and wrote a table of supplier, current fee, end date and notice period. Ten agreements had an amendment that changed the fee. One run each way.

| | Alone | With 4 helpers |
|---|---|---|
| Facts right | 160 of 160 | 160 of 160 |
| Time | 37 seconds | 68 seconds |
| Cost at list prices | $0.54 | $0.61 |

So Numo reads jobs of this size by itself. Bigger piles, where helpers might win, haven't been tested.
