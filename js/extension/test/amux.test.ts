import { beforeEach, describe, expect, it, vi } from "vitest";

const LOCAL = "11111111111111111111111111111111";
const FAR = "22222222222222222222222222222222";

interface Sent {
  id: number;
  op?: string;
  cancel?: boolean;
  profile?: string;
  host?: string;
  agent?: string;
  cwd?: string;
  [key: string]: unknown;
}

/** A native port to a bridge of `framing` that answers the high-level JSON ops. */
function fakeBridge(framing: number): Sent[] {
  const sent: Sent[] = [];
  let fleetStreamId: number | null = null;
  let deliverFrame: ((frame: unknown) => void) | null = null;
  (globalThis as { chrome?: unknown }).chrome = {
    runtime: {
      lastError: undefined,
      connectNative() {
        const listeners: Array<(frame: unknown) => void> = [];
        const deliver = (frame: unknown) =>
          queueMicrotask(() => {
            for (const listen of listeners) listen(frame);
          });
        deliverFrame = deliver;
        deliver({ hello: { version: "0.12.0", framing } });
        return {
          onMessage: { addListener: (listen: (frame: unknown) => void) => listeners.push(listen) },
          onDisconnect: { addListener() {} },
          postMessage(message: Sent) {
            sent.push(message);
            if (message.cancel) return;
            switch (message.op) {
              case "listProfiles":
                deliver({ id: message.id, ok: [{ id: "ab01", label: "work" }] });
                break;
              case "subscribeFleet":
                fleetStreamId = message.id;
                deliver({
                  id: message.id,
                  event: { caughtUp: true, localHost: LOCAL, agents: [], folders: [] },
                });
                break;
              case "createAgent": {
                const agent = String(message.agent ?? "bb");
                deliver({ id: message.id, ok: { host: LOCAL, agent } });
                if (fleetStreamId !== null && deliverFrame) {
                  deliverFrame({
                    id: fleetStreamId,
                    event: {
                      caughtUp: true,
                      localHost: LOCAL,
                      agents: [
                        {
                          profile: "ab01",
                          host: LOCAL,
                          agent,
                          name: "new-agent",
                          handle: "new-agent",
                          hostName: "local",
                          cwd: String(message.cwd ?? ""),
                          repository: "",
                          closed: false,
                          needsYou: false,
                          local: true,
                        },
                      ],
                      folders: [],
                    },
                  });
                }
                break;
              }
              case "putBlob":
                deliver({
                  id: message.id,
                  ok: { hash: "", name: "region-1.png", mime: "image/png", size: 1 },
                });
                break;
              case "sendPrompt":
                deliver({ id: message.id, ok: { accepted: true, queued: false } });
                break;
            }
          },
          disconnect() {},
        };
      },
    },
  };
  return sent;
}

const review = {
  url: "http://localhost:5173/",
  title: "Home",
  comments: [
    {
      id: "c1",
      url: "http://localhost:5173/",
      title: "Home",
      element: { selector: "h1", text: "Welcome", source: "" },
      quote: "",
      region: null,
      text: "Bigger",
      pin: { x: 0, y: 0 },
    },
  ],
  snippets: [],
};

async function sendToFarAgent(framing: number): Promise<Sent[]> {
  const sent = fakeBridge(framing);
  const { Amux } = await import("../src/background/amux.ts");
  const amux = new Amux("sh.amux.browser");
  await amux.watch();
  await amux.send(
    { kind: "agent", profile: "ab01", host: FAR, agent: "aa" },
    review,
    "Fix it",
    new Map([["c1", { png: new Uint8Array([1]) }]]),
    () => {},
  );
  amux.unwatch();
  return sent;
}

describe("what the extension asks amux", () => {
  beforeEach(() => {
    vi.resetModules();
  });

  it("names the agent's host on every act on it", async () => {
    const ops = (await sendToFarAgent(3)).filter((frame) => frame.op);
    expect(ops.map((frame) => [frame.op, frame.host ?? null])).toEqual([
      ["listProfiles", null],
      ["subscribeFleet", null],
      ["putBlob", FAR],
      ["sendPrompt", FAR],
    ]);
  });

  it("says amux needs updating when its bridge is older than this extension", async () => {
    fakeBridge(2);
    const { Amux } = await import("../src/background/amux.ts");
    const amux = new Amux("sh.amux.browser");
    await amux.watch();
    expect(amux.reach()).toEqual({ status: "not-installed" });
    amux.unwatch();
  });

  it("makes a new agent on the profile's own host and sends the prompt there", async () => {
    const sent = fakeBridge(3);
    const { Amux } = await import("../src/background/amux.ts");
    const amux = new Amux("sh.amux.browser");
    await amux.watch();
    const name = await amux.send(
      { kind: "new", profile: "ab01", cwd: "~/site" },
      review,
      "Fix it",
      new Map(),
      () => {},
    );
    amux.unwatch();
    expect(name).toBe("new-agent");
    const ops = sent.filter((frame) => frame.op);
    expect(ops.map((frame) => [frame.op, frame.host ?? null])).toEqual([
      ["listProfiles", null],
      ["subscribeFleet", null],
      ["createAgent", null],
      ["sendPrompt", LOCAL],
    ]);
  });
});
