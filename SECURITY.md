# Security and privacy

## Where your data is

- **Your files** stay in the folders you picked. Numo has no server, no account and no analytics.
- **Your chats, plans and undo copies** are in one database on your Mac, encrypted with [SQLCipher](https://www.zetetic.net/sqlcipher/) (AES-256). Its key is made on your Mac and kept in your keychain, as is an API key if you use one.
- **What a bot reads goes to Anthropic**, because Claude does the thinking. [Anthropic's rules for that data](https://code.claude.com/docs/en/data-usage) apply. Numo can't change them, so only give a bot files you're willing to send.
- **Claude Code** is started without its own chat history, and with its usage reports and other optional traffic switched off.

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

## Report a problem

Please report it privately through [GitHub's form](https://github.com/ManasDasri/numo/security/advisories/new), not in a public issue. These always count:

- A bot reading or changing anything outside its folder.
- A bot using a tool Numo didn't give it.
- A file or message approving something in your place.
- Numo reading, storing or passing on your Claude login.
- Chats, undo copies or keys readable on disk.
