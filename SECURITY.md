# Security and privacy

## Where your data is

- **Your files** stay in the folders you picked. The app has no server, no account and no analytics.
- **Your chats, plans and undo copies** are in one database on your Mac, encrypted with [SQLCipher](https://www.zetetic.net/sqlcipher/) (AES-256). Its key is made on your Mac and kept in your keychain, as is an API key if you use one.
- **Your name and picture** in the sidebar are read from your Mac's own user account each time Numo opens. They aren't saved or sent anywhere.
- **Your Mac's keychain** holds the database key, and any API key you give Numo: Anthropic's, or ElevenLabs'.

## What leaves your Mac, and where it goes

Each bot thinks with one AI, picked in its settings. Only give a bot files you're willing to send to that AI. Numo can't change the AI companies' rules for your data.

- **Claude bots**: your messages and what the bot reads go to Anthropic, through the Claude Code on your Mac. [Anthropic's rules](https://code.claude.com/docs/en/data-usage) apply. Claude Code runs without its own chat history, and with its usage reports and other optional traffic switched off.
- **ChatGPT bots**: your messages and what the bot reads go to OpenAI, through Codex. [OpenAI's rules](https://openai.com/policies/privacy-policy/) apply. Numo gives Codex its own folder, away from your own Codex setup. Its conversations aren't saved, and its own tools, including web search, are switched off.
- **Bots helping each other**: when your main bot brings in another bot, that bot's AI gets the task and what that bot reads. So a Claude main bot that brings in a ChatGPT bot sends that part of the job to OpenAI.
- **Calls**: Apple's speech recognizer runs in on-device mode. If installed, the local Cohere Transcribe and Silero models run in a separate Numo process connected by pipes. Numo keeps mic audio in memory only and never uploads it. The final transcript goes to the bot's provider like a typed message. Microphone test phrases stay local and out of the chat. Replies are read by your Mac's own voice, unless you add an ElevenLabs key. Then each reply's text goes to ElevenLabs to be spoken, and [ElevenLabs' rules](https://elevenlabs.io/privacy-policy) apply. The key and the text go to ElevenLabs through curl's standard input, never through a file or the list of running programs. ElevenLabs audio stays in memory. The Mac voice uses a private temporary file which Numo removes after reading it.
- **Usage**: the ring that shows your plan's limits reads them from Claude Code and Codex, without sending anything new.

## What encryption doesn't cover

- The files in your folders, and the ones a bot makes, are ordinary files. [FileVault](https://support.apple.com/guide/mac-help/mh11785/mac) encrypts your whole disk, so turn it on.
- A program that can already act as you on your Mac may be able to ask for the key, as with any app.
- If the key is lost from your keychain, your chats can't be read again. Numo says so and never replaces the key by itself.

## What a bot can do

- It sees only its own folder. Paths and links that lead outside it are refused, and so are hidden files.
- It has only Numo's tools. It can't run programs, open websites or send anything.
- It asks before changing files. If you turn that off, it's on again as soon as the bot gets another folder. The main bot also keeps asking once it has brought in another bot, whatever the switch says.
- Nothing in a file can answer for you. Only a click or a message from you counts as a yes.

These rules are code with tests, in [`crates/core`](crates/core), not requests to the model.

## The website

The website is separate from the app. Its pages are static files, plus one small function for the demo below, with no analytics and no cookies. The only thing it keeps in your browser is your light or dark choice. The "your turn" demo on the home page and the Permissions page sends what you type there to [Groq](https://groq.com/privacy-policy/), which plans changes to a pretend folder. That text isn't stored by the site, and the demo's files aren't real. If Groq can't be reached, a plan written ahead of time is shown and labelled as such.

## Report a problem

Please report it privately through [GitHub's form](https://github.com/ManasDasri/numo/security/advisories/new), not in a public issue. These always count:

- A bot reading or changing anything outside its folder.
- A bot using a tool Numo didn't give it.
- A file or message approving something in your place.
- Numo reading, storing or passing on your Claude or ChatGPT login.
- Text, sound or keys from a call left readable on disk.
- Chats, undo copies or keys readable on disk.
