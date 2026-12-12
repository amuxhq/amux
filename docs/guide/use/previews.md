---
title: Previewing your app
description: Open the web app an agent is running on another device from your Mac, iPhone or Android phone, where localhost means the agent's device.
sidebar:
  order: 4
---

When an agent starts a dev server and says "the site is running at
`http://localhost:5173`", that `localhost` is the device the agent runs on,
not the one in your hand. A preview opens it anyway: tap the link and the
page loads from the agent's device, through amux, with its stylesheets,
its API calls, its sign-in and its live reload.

Previews work from the Mac app and from your iPhone or Android phone. Your
devices don't need to be on the same network. Where they are, the preview
connects directly; elsewhere it goes through amux's relay.

## Switch previews on

Previews need two [experiments](terminal.md#settings) on the device the
agent runs on: `workspaces`, which gives each folder an agent works in a
name of its own, and `tunnels`, which lets your other devices reach the
pages that device serves.

- **In the terminal app**, press `,` on home and turn on **workspaces** and
  **tunnels** under experiments.
- **In the Mac app**, open **Settings** and turn on **Workspaces** and
  **Tunnels** under **Experiments**.
- **From the command line**, add both to the experiments you have on:
  `amux config set experiments.enabled '["workspaces", "tunnels"]'`,
  listing any others you already use beside them.

Your Mac and phone need no switch of their own. As with every experiment,
how previews work may change in any release.

## Open a preview

**Tap a `localhost` link in the chat**, or ⌘-click (tap, on a phone) the
address a server prints in one of the agent's [terminals](terminals.md). A link to `localhost`, `127.0.0.1`
or `[::1]` on any port opens in a preview of the agent's device. Any other
link opens in your browser, as before.

- **On the Mac**, the page opens in a tab beside the chat. To open one
  yourself, show the tools (⌥⌘I), pick **Browser** and type a port (`5173`)
  or an address (`localhost:3000/admin`). **+** after the last tab opens
  another. The [chat's card](mac.md#the-chats-card) lists the pages you have
  open.
- **On your iPhone or Android phone**, the page opens over the chat. Type a
  port or an address into the field at the top to go somewhere else on the
  device. To go back a page, swipe from the edge or use the menu on an
  iPhone; on Android, use the back and forward buttons along the bottom.

The address field shows the page as `localhost:5173/…` with the agent's
folder beside it. Behind it, every preview of that folder has a name of its
own under `.localhost`, such as `http://my-app-7c2e.localhost:5173/`. Copy
it from the menu: it opens the same page in a browser on the agent's
device, too.

**Your own names for your machine.** If your app runs at a name like
`myapp.test`, hold the link (right-click on the Mac) and choose **Open as
Preview on** your device. The preview sends that name to the agent's
device as well.

**Other sites.** An address you type for another site opens in your
browser, as a preview is for the agent's device. A link in the page to
another site opens in the preview.

## Pages the agent wrote

Tap an `.html` file the agent names, such as a report or a chart it
generated, and it opens as a page rather than as source. The page loads
its images, stylesheets and scripts from the files beside it on the
agent's device, so `<img src="chart.png">` and
`<link href="styles/report.css">` work as they do on the agent's device.
A link that names a line, such as `report.html:12`, opens the source at
that line instead.

These pages don't need a server or the `tunnels` experiment. Two limits:

- **Links that start with `/`** are read from the top of the device's
  filesystem, not from the page's folder, so `/style.css` won't find
  `style.css` beside the page. Use relative links, or ask the agent to
  serve the folder (`python3 -m http.server`) and open the preview.
- **Very large files** are cut at 8 MB.

## What works

These starters were tried in December 2026, each at the version shown, in
Chrome and in WebKit: the page loads, its live reload shows an edit, and
its sign-in or cookies work. "Config" is anything you need to change from
how the starter comes. Later versions may need something different.

| Starter | Version | Works | Config |
| --- | --- | --- | --- |
| Vite (React, Vue, Svelte) | create-vite 9.4 | Yes | None |
| SvelteKit | sv 1.9 | Yes | None |
| Nuxt | nuxi 4.1 | Yes | None |
| Astro | create-astro 5.3 | Yes | None |
| React Router | create-react-router 8.5 | Yes | None |
| Next.js | create-next-app 16.5 | Yes | None |
| Angular | Angular CLI 22.3 | Yes | None |
| Storybook | 11.0 | Yes | None |
| Vite with Mock Service Worker | msw 3.0 | Yes, except on iPhone | None. Apple's web views run service workers only for sites built into an app, so on an iPhone the page loads but its mocks don't start |
| Django | 6.1 | Yes | None |
| FastAPI with a Vite front end | FastAPI 0.166 | Yes | None |
| Rails (`bin/dev`) | 8.1 | Yes | None |
| Phoenix LiveView | phx_new 1.8 | Yes | None |
| Laravel (`artisan serve` with Vite) | 13.11 | Yes, with one line | In `vite.config.js`, add `server: { hmr: { host: 'my-app-7c2e.localhost' } }` with your preview's name, copied from the menu |
| Jupyter | JupyterLab 4.6 | Yes | Start it with `jupyter lab --ServerApp.allow_remote_access=True` |
| Hugo | 0.172 | Yes | Start it with `hugo server --baseURL / --appendPort=false` |
| ASP.NET Core (`dotnet watch`) | .NET 11.0 | Yes, with one setting | Start it with `DOTNET_WATCH_AUTO_RELOAD_WS_ORIGINS=my-app-7c2e.localhost` in its environment, with your preview's name, copied from the menu |

## When a page calls `localhost` directly

A preview can only send names under `.localhost` to the agent's device.
A page that asks for the literal address `localhost:8000`,
`127.0.0.1:8000` or `[::1]:8000` reaches the device in your hand instead,
which is usually not running that server. Neither Apple's nor Google's web
views let an app send those addresses anywhere else, so every preview
behaves this way, on every device.

When a page does this, a notice above it names the address it called.
The fix is usually one line in the app, and it works in your own browser
too:

- **Use the page's own address.** Call `/api/orders` rather than
  `http://localhost:8000/api/orders`, and let the dev server proxy the
  API (`server.proxy` in Vite, `rewrites` in Next.js, `proxy.conf.json` in
  Angular).
- **Build URLs from the page's location.** Where you need a full URL, use
  `window.location.origin`, or `location.host` for a websocket.
- **Don't fix the server's own address in its config.** Hugo's `--baseURL`
  above is this fix.

Laravel's Vite plugin writes the address Vite listens on, such as
`http://[::1]:5173`, into `public/hot`, and every `@vite` tag loads
scripts and styles from it. Setting `server.hmr.host` to the preview's
name, as in the table, makes those links use the name instead.

`dotnet watch` refuses live reload to a page at a name it wasn't told
about, which is what the setting in the table is for. It needs the .NET 11
SDK. With the .NET 10 SDK tried here (10.0.100), live reload connects to
`localhost` instead and doesn't reach the agent's device: reload the page
by hand after an edit, or set `DOTNET_WATCH_SUPPRESS_BROWSER_REFRESH=1` to
stop the script.

On the Mac, a preview of another device blocks the page's literal
`localhost` calls instead of letting them reach your Mac, where your own
copy of the server may be running and would answer for the agent's. When
the agent runs on the Mac itself, those calls work and no notice shows.

## Why a page didn't load

Instead of the browser's error page, a preview says what went wrong:

- **Nothing is running on port 5173.** Nothing on the agent's device is
  listening there. Start the server, or ask the agent to, then reload.
- **The device can't be reached.** It's offline or asleep. The preview
  loads again once it's back.
- **The device is reachable only through the relay.** Previews through
  the relay need a subscription. On the same network, they connect
  directly.
- **Previews are off.** Switch on `tunnels` on the agent's device.
- **The address isn't on the device.** A preview reaches only the agent's
  device: its `localhost` and the names under `.localhost`.

**After the app was in the background.** Switching away from amux for a
moment leaves a page as it was, form fields and all: amux holds its
connections for 25 seconds. If you were away longer while the page had a
connection open, such as a dev server's live reload, the page loads again
when you come back and says so above it.

## Sign-ins and data

Cookies, storage and sign-ins are kept per folder: every agent working in
the same folder shares them, and you sign in to your app once. Once no
agent works in a folder any more, the app removes its data the next time
it opens. A Mac and a phone keep their own.

## Security

A preview reaches every port on the agent's device's loopback, not only
the one the agent named. On a machine you share with other people, that
includes servers they run on `localhost`. Only devices you paired can
open previews, and the device must have `tunnels` switched on, so switch
it on only where you're comfortable with that.

While a preview is open, the Mac or phone showing it runs a proxy on its
own `127.0.0.1`. Other apps on that device could reach the agent's device
through it until you close the preview.

## From the terminal

The terminal app has no web view. To open the agent's pages in your own
browser, forward the port from the agent's device:

```sh
amux forward desk 5173
```

`localhost:5173` on this machine now reaches port 5173 on `desk`, until
you stop it. Add `--local-port 8080` to use another local port.

To reach every port at once, run a SOCKS proxy and point a browser
profile at it for names under `.localhost`:

```sh
amux forward desk --socks
```

The same connection works for ssh, without opening a port on the device:

```sh
ssh -o ProxyCommand='amux tunnel desk 22' desk
```

All three need `tunnels` switched on on that device.
