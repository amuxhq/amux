// Opens one dev server's page in Chromium through a preview's SOCKS proxy,
// as the apps' web views do, and reports what happened as one JSON line.
//
//   node check.mjs '<json>'
//
// The JSON names `proxy` (the SOCKS port), `url` (under `.localhost`), and
// optionally `edit` ({file, from, to, expect}: a source edit whose text should
// appear, in any frame; `hmr` says whether it showed in the same document)
// and `fetch` ({path}: a path the page's origin answers from its backend).
//
// Test hosts share this machine's loopback, so a request to a literal
// loopback name would load without the tunnel. Every such request is
// aborted and recorded; every `.localhost` one is recorded with its host and
// port, for the caller to find in the proxy's connection log, and every
// other one as direct.

import fs from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(new URL("../package.json", import.meta.url));
const { chromium } = require("@playwright/test");

const job = JSON.parse(process.argv[2]);
const LITERAL = new Set(["localhost", "127.0.0.1", "[::1]", "::1"]);
const report = {
  url: job.url,
  loaded: false,
  status: null,
  text: "",
  consoleErrors: [],
  literal: [],
  proxied: [],
  direct: [],
  hmr: null,
  fetched: null,
  cookies: [],
  error: null,
};

function hostPort(raw) {
  const url = new URL(raw);
  const port = url.port || (url.protocol === "https:" || url.protocol === "wss:" ? "443" : "80");
  return { host: url.hostname, port, shown: `${url.hostname}:${port}` };
}

// What becomes of a request: "literal", aborted; "proxied", through the
// tunnel; or "direct", for a name outside `.localhost`.
function record(raw) {
  const { host, shown } = hostPort(raw);
  if (LITERAL.has(host)) {
    report.literal.push(raw);
    return "literal";
  }
  const proxied = host.endsWith(".localhost");
  const list = proxied ? report.proxied : report.direct;
  if (!list.includes(shown)) list.push(shown);
  return proxied ? "proxied" : "direct";
}

const browser = await chromium.launch({
  args: [
    `--proxy-server=socks5://127.0.0.1:${job.proxy}`,
    // Chrome bypasses loopback names by default; `<-loopback>` takes that
    // back so `.localhost` names go to the proxy, and the three literal
    // names are listed again so they stay direct, as on the phones.
    "--proxy-bypass-list=<-loopback>;localhost;127.0.0.1;[::1]",
  ],
});
try {
  const context = await browser.newContext();
  // The apps' web views send only `.localhost` names to the proxy, and
  // Chrome can send everything or loopback names nowhere (its implicit
  // loopback bypass applies to PAC scripts too). So every name goes to the
  // proxy here, and requests for other names, the internet's, are fetched
  // here directly instead, as the apps' web views would.
  await context.route("**/*", async (route) => {
    const raw = route.request().url();
    if (!raw.startsWith("http")) return route.continue();
    const way = record(raw);
    if (way === "literal") return route.abort("blockedbyclient");
    if (way === "proxied") return route.continue();
    try {
      return await route.fulfill({ response: await route.fetch() });
    } catch {
      return route.abort("failed");
    }
  });
  // Only literal loopback websockets are routed, to close them: a routed
  // websocket that is passed on to its server loses messages in a child
  // frame (Storybook's story iframe missed its hot updates), so the rest
  // are only watched.
  await context.routeWebSocket(
    (url) => LITERAL.has(url.hostname),
    (socket) => {
      record(socket.url());
      socket.close();
    },
  );
  const page = await context.newPage();
  page.on("websocket", (socket) => {
    if (!LITERAL.has(new URL(socket.url()).hostname)) record(socket.url());
  });
  // The page's navigations and console go to the starter's log, for
  // working out a failure.
  const started = Date.now();
  const note = (line) => process.stderr.write(`check +${Date.now() - started}ms ${line}\n`);
  page.on("framenavigated", (frame) => note(`navigated ${frame.url()}`));
  page.on("console", (message) => {
    note(`console ${message.type()} ${message.text().slice(0, 300)}`);
    if (message.type() === "error") report.consoleErrors.push(message.text());
  });
  page.on("pageerror", (error) => report.consoleErrors.push(String(error)));
  const response = await page.goto(job.url, { waitUntil: "load", timeout: 60_000 });
  report.status = response?.status() ?? null;
  await page.waitForLoadState("networkidle", { timeout: 15_000 }).catch(() => {});
  report.loaded = true;
  // biome-ignore lint/performance/useDomNodeTextContent: the rendered text is what a person reads; textContent would lead with inline scripts' source, as Next.js pages carry.
  report.text = (await page.locator("body").innerText()).slice(0, 400);

  if (job.fetch) {
    report.fetched = await page.evaluate(async (path) => {
      try {
        const answer = await fetch(path);
        return { status: answer.status, body: (await answer.text()).slice(0, 200) };
      } catch (error) {
        return { status: null, body: String(error) };
      }
    }, job.fetch.path);
  }

  if (job.edit) {
    // The edit may show in a child frame (Storybook draws stories in an
    // iframe), so every frame is marked and searched, and the frame that
    // shows the text says whether its document survived.
    for (const frame of page.frames()) {
      await frame
        .evaluate(() => {
          window.__sameDocument = true;
        })
        .catch(() => {});
    }
    const before = fs.readFileSync(job.edit.file, "utf8");
    if (!before.includes(job.edit.from)) throw new Error(`${job.edit.file} lacks ${job.edit.from}`);
    fs.writeFileSync(job.edit.file, before.replace(job.edit.from, job.edit.to));
    note(`edited ${job.edit.file}`);
    try {
      let shown = null;
      const deadline = Date.now() + 30_000;
      while (!shown && Date.now() < deadline) {
        for (const frame of page.frames()) {
          if (
            await frame
              .getByText(job.edit.expect)
              .count()
              .catch(() => 0)
          ) {
            shown = frame;
            break;
          }
        }
        if (!shown) await page.waitForTimeout(250);
      }
      if (!shown) {
        report.hmr = "none";
        // biome-ignore lint/performance/useDomNodeTextContent: the rendered text, as above.
        report.textAfterEdit = (
          await page
            .locator("body")
            .innerText()
            .catch(() => "")
        ).slice(0, 400);
      } else {
        const same = await shown.evaluate(() => window.__sameDocument === true).catch(() => false);
        report.hmr = same ? "hot" : "reloaded";
      }
    } finally {
      fs.writeFileSync(job.edit.file, before);
    }
  }
  report.cookies = (await context.cookies(job.url)).map((cookie) => `${cookie.name}@${cookie.domain}`);
} catch (error) {
  report.error = String(error).split("\n")[0];
} finally {
  await browser.close();
}
process.stdout.write(`${JSON.stringify(report)}\n`);
