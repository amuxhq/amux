<p align="center">
  <a href="https://amux.sh/"><img src="images/brand/amux.svg" alt="amux" width="80"></a>
</p>

<h1 align="center">Your agents, <em>everywhere.</em></h1>

<p align="center">
  Run Claude Code on your Mac and Codex on a Linux server.<br>
  Use <strong>amux</strong> to work with both from your terminal, desktop, phone or
  <a href="#build-your-own-client">a client you build</a>.
</p>

<p align="center">
  <a href="https://amux.sh/get/"><strong>Get amux free</strong></a> ·
  <a href="#get-started">Terminal</a> ·
  <a href="https://amux.sh/docs/">Docs</a> ·
  <a href="https://amux.sh/">Demos</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="images/readme/hero-dark.png">
    <img src="images/readme/hero-light.png" alt="Claude redesigns checkout on the Mac while Codex asks for permission to run tests on the build server. The approval is open on an iPhone.">
  </picture>
</p>

## Get started

[Download amux for Mac](https://amux.sh/releases/Amux.dmg), [set up a Windows PC](docs/guide/get-started/install.md)
or install the terminal app on macOS or Linux with one command.

```sh
curl -fsSL https://amux.sh/install | sh
```

Open a new terminal and run `amux`. Already working on something? During setup,
[import a copy of a recent chat](docs/guide/use/continue-a-chat.md) and pick it up on your phone.

- **Add a server in one click.** In the Mac app, open **Devices → +** and click **Add**
  beside a server under [Add over SSH](docs/guide/get-started/add-another-computer.md#over-ssh).
  amux installs itself on the server and pairs it with your Mac.
- **Connect your phone.** Choose **Devices → + → Show QR Code** or run `amux pair`.
  Scan the code with your [iPhone](https://apps.apple.com/app/amux/id6760197635)
  or [Android phone](https://play.google.com/store/apps/details?id=sh.amux.android).

## Let Claude ask Codex

> Redesign checkout as a single page. Have Codex on the build server write the
> payment tests while you work.

Claude on your Mac can [start Codex on your Linux server](docs/guide/use/agents-working-together.md).
Codex reports back to Claude in the same chat. Already have an agent working on
the payments API? Claude can message it directly to ask how to charge a saved card.

<p align="center">
  <picture>
    <source media="(max-width: 640px)" srcset="images/readme/chat-narrow.png">
    <img src="images/readme/chat-dark.png" alt="The amux terminal app shows Claude running checkout tests while it waits for Codex. Two review comments are attached to the next message.">
  </picture>
</p>

amux also runs OpenCode, Antigravity and Grok. You can [bring your own agent](docs/guide/use/other-agents.md#add-your-own-agent)
through the Agent Client Protocol (ACP).

## From your desk to your phone

Your agents [keep working](docs/guide/understand/how-amux-works.md#your-agents-keep-running)
even when you quit the app or amux updates itself. Open amux on your phone and
the agents waiting for an answer come first.

- **[Open localhost](docs/guide/use/previews.md).** Tap `localhost:5173` in the chat.
  amux tunnels the page and its API calls to your phone. Ask Claude to move the
  Pay button and watch the page reload.
- **[Keep a remote terminal running](docs/guide/use/terminals.md).** Start the tests
  on your server from the Mac app. Open the same shell on your phone. If a test
  fails, tap **Send to Chat** to attach the command and its output.
- **[Finish a review](docs/guide/use/reviews.md).** Start commenting on the diff in
  your terminal. On your phone, [open the full file](docs/guide/use/files.md),
  check the surrounding code and send your comments. Next time, see just what
  changed since your review.

## Build your own client

Build a menu bar app that counts agents waiting for you, or approve commands
right in your editor. Connect once to amux on your computer and you can reach agents on
every paired machine. amux handles networking, authentication and encryption.

The [one-file Rust example](crates/client/examples/fleet.rs) prints a live list
of your agents. [Build on the same Rust crates as the amux apps](docs/guide/build/build-a-client.md)
or use the [gRPC API](proto/amux/v1) from your language of choice.

## How amux works

**Fast on every device.** All amux apps are native and share a Rust core.
Your phone shows the last agent list, then fetches only what changed. On an
iPhone 14 Pro running iOS 27, the median time from cold launch to the first
list was [201 ms](https://amux.sh/iphone-14-pro-ios27.json).

**Keep work and personal separate.** [Switch profiles](docs/guide/understand/how-amux-works.md#accounts-and-profiles)
without disconnecting either one. Each has its own agents, history and paired
devices. [Usage](docs/guide/use/usage.md) shows how much of each plan you have
left and when it resets.

**End-to-end encrypted.** Only devices you [pair](docs/guide/understand/security-and-privacy.md)
can reach your agents. Connections between them use hybrid post-quantum key
exchange (X25519 and ML-KEM-768). Even the relay can't read your chats or code.

**Free without an account.** Use your existing agent subscriptions and
connect locally or over SSH. [Pro](https://amux.sh/docs/account/plans-and-billing/)
adds push notifications, remote pairing and a relay for mobile and corporate
networks that block direct connections.

[Terminal shortcuts](docs/guide/use/terminal.md) · [What amux sends](docs/guide/understand/what-amux-sends.md) · [Developer documentation](docs/README.md)

## License

amux is source-available under the [Functional Source License](LICENSE) (FSL-1.1-ALv2).
Each version becomes available under Apache 2.0 two years after publication.

You're welcome to use, modify and share amux, including at work. Build your own
free client, add amux to your editor or share a dashboard with the community.
We'd love to see what you make.

The main restriction is using our software to **compete commercially with us**.
We welcome paid integrations that complement amux, too.

Planning to sell a product built on amux? See the [licensing guide](docs/LICENSING.md)
or email [support@amux.sh](mailto:support@amux.sh) to discuss licensing opportunities.
