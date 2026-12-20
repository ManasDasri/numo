# Plan: Numo, an open-source orchestrator in a small native Rust app

**The bet (your USP)**
- You have a team of bots, and one main bot of your choice runs it. It plans, brings in the others, checks their quotes and gives you one answer. You can also message any bot directly.
- The gap: [OpenMausBot](https://github.com/milind-soni/OpenMausBot) (about 33k stars) is an Electron app with many bots, rooms and model pickers. [An open issue](https://github.com/milind-soni/OpenMausBot/issues/1883) reports its "Chief of Staff" needing repeated approval to delegate.
- Anyone can claim "coherent", "simple" and "light", so we measure all three and publish the results.
- First users: freelance developers, who can use it, star it and contribute. First job: receipts and invoices into a clean folder, a spreadsheet and draft follow-ups.

**Coherent**
- One job record holds the goal, plan, facts, decisions and files. Only the orchestrator changes it.
- Helpers get a short brief and return a result with evidence. They never message each other or you.
- Questions and approvals reach you as one card. Jobs survive a restart.

**Simple**
- One window: your bots, the chat, and the live plan beside it. Numo is there from the start, so no setup is needed to begin.
- Target: a new user finishes a real job within five minutes, without help.

**How it's built**
- One Rust app: [GPUI](https://github.com/zed-industries/gpui) for the window, [GPUI Kit](https://github.com/longbridge/gpui-kit) for ready-made components, SQLite for storage. No browser engine or local web server.
- Two crates: `core` (orchestrator, tools, storage) and `app` (the window), so the core can be tested without a screen.
- Two ways to connect Claude, chosen on first launch:
  - **Claude plan:** Numo runs the unmodified Claude Code app already on your computer, and you sign in through Anthropic's own page. Numo never sees or stores that login.
  - **API key:** the same Claude Code app, given the key and a dollar limit. This replaced a separate connection through Anthropic's Rust SDK, so there's one engine to maintain.
- Why not our own "Sign in with Claude" button: [Anthropic's terms](https://code.claude.com/docs/en/legal-and-compliance) forbid it, but allow people to sign in to unmodified Claude Code themselves. Running it inside a product also means accepting their Commercial Terms. We ask Anthropic to confirm our setup before launch.
- On the Claude plan route, Claude Code's built-in tools are switched off and it gets only Numo's, so undo and approvals work the same way on both.
- Risks: GPUI (0.3) can change under us, so we pin versions.
- I found no measured GPUI vs Electron memory comparison, so step 1 produces one.

**Safety, enforced in code**
- Specific tools only: no shell or mouse control in v1. Bots see only folders you pick, and keys stay in the system keychain.
- File changes can be undone, sending waits for approval, and payments and permanent deletion are blocked.
- Emails and documents can't approve anything. Every job has a hard limit: dollars with an API key, turns and time on a Claude plan.

**Steps, each a PR with tests**
1. Small GPUI trial: a streaming chat window with a long history. Measure app size, memory and startup against OpenMausBot, and check text input and screen readers. Your Mac lacks Apple's `metal` compiler, so this may need full Xcode. Also prove the Claude plan route: sign in, one streamed reply, one Numo tool call.
2. `core`: orchestrator, job record, file tools, undo and spending limit, run on 20 realistic jobs through both connections. If helpers don't beat a single bot, drop them. First result, on 40 files: equally accurate but slower, so Numo reads alone up to about 50 files and the choice to keep them is still open.
3. The real window: chat, live plan, approvals and restarts, plus tests with malicious documents.
4. Gmail drafts, then approved sending. Check Google's review rules and cost first.
5. GitHub: answer when someone tags the bot in an issue or pull request. Only in repositories you choose, asking you before it posts or pushes, and never taking orders from the issue's text. `@numo` belongs to another organisation, so the bot needs a different name.
6. Publish the comparison, then do a security review, signed installers and a public launch.

**Open source and sponsors**
- Everything is Apache-2.0, with no paid edition. People pay their own AI costs, so each new user costs us almost nothing.
- Sponsors usually follow adoption, so expect little at first. Open GitHub Sponsors at launch, then approach AI and developer-tool companies once there is real usage. OpenMausBot's README lists sponsors of this kind.
- Sponsorship starts at $7 a month.
- Payments come later. [GitHub Sponsors](https://docs.github.com/en/enterprise-cloud@latest/sponsors/getting-started-with-github-sponsors/about-github-sponsors) takes cards, and nothing we found says it takes UPI. [Razorpay Subscriptions](https://razorpay.com/docs/payments/subscriptions/faqs) lists both, with UPI in rupees only, so it's the first one to try. Either way the payment page is theirs, and Numo never handles card details.
- Sponsors get a logo in the README and site. They never get user data, ads in the app or a say in which tools the bot picks.

**Decided**
- Platform: Mac first, Windows and Linux soon after.
- Name: Numo, with "numobots" for the helpers here and there.
- GitHub home: your main account, `ManasDasri/numo`, private until launch.

**Still open**
- The name is already used by [Numo, an ADHD planner](https://apps.apple.com/us/app/numo-adhd-brain-dump/id1628994767) with AI features. That is close enough to cause confusion or a trademark complaint. We can build under Numo, but need a proper trademark check before going public.
