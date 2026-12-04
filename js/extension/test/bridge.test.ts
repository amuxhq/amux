import { describe, expect, it } from "vitest";
import { toBase64 } from "../src/background/bridge.ts";

describe("base64 encoding", () => {
  it("encodes arbitrary bytes round-trip", () => {
    const bytes = Uint8Array.from({ length: 1000 }, (_, n) => n % 251);
    const decoded = Uint8Array.from(atob(toBase64(bytes)), (c) => c.charCodeAt(0));
    expect(decoded).toEqual(bytes);
  });
});

describe("the native port", () => {
  function fakeChrome() {
    const ports: Array<{ disconnected: boolean; sent: unknown[]; deliver(frame: unknown): void }> = [];
    (globalThis as { chrome?: unknown }).chrome = {
      runtime: {
        lastError: undefined,
        connectNative() {
          const listeners: Array<(frame: unknown) => void> = [];
          const port = {
            disconnected: false,
            sent: [] as unknown[],
            deliver: (frame: unknown) => {
              for (const listen of listeners) listen(frame);
            },
            onMessage: { addListener: (listen: (frame: unknown) => void) => listeners.push(listen) },
            onDisconnect: { addListener() {} },
            postMessage(message: unknown) {
              port.sent.push(message);
            },
            disconnect() {
              port.disconnected = true;
            },
          };
          ports.push(port);
          return port;
        },
      },
    };
    return ports;
  }

  it("closes once no call is open and nothing holds it, so the service worker can stop", async () => {
    const ports = fakeChrome();
    const { Bridge } = await import("../src/background/bridge.ts");
    const bridge = new Bridge("sh.amux.browser");
    const answered = bridge.request("listProfiles");
    ports[0]!.deliver({ id: 1, ok: [] });
    expect(await answered).toEqual([]);
    expect(ports[0]!.disconnected).toBe(true);
  });

  it("stays open between calls while held, and closes when let go", async () => {
    const ports = fakeChrome();
    const { Bridge } = await import("../src/background/bridge.ts");
    const bridge = new Bridge("sh.amux.browser");
    bridge.hold(true);
    const cancel = bridge.stream(
      "subscribeFleet",
      { profile: "ab01" },
      () => {},
      () => {},
    );
    cancel();
    expect(ports[0]!.sent).toContainEqual({ id: 1, cancel: true });
    expect(ports[0]!.disconnected).toBe(false);
    bridge.hold(false);
    expect(ports[0]!.disconnected).toBe(true);
  });

  it("sends high-level JSON operations directly", async () => {
    const ports = fakeChrome();
    const { Bridge } = await import("../src/background/bridge.ts");
    const bridge = new Bridge("sh.amux.browser");
    bridge.hold(true);
    void bridge.request("listProfiles");
    bridge.stream(
      "subscribeFleet",
      { profile: "ab01" },
      () => {},
      () => {},
    );
    expect(ports[0]!.sent).toEqual([
      { id: 1, op: "listProfiles" },
      { id: 2, op: "subscribeFleet", profile: "ab01" },
    ]);
  });

  it("rejects pending requests and disconnects when the host speaks an older framing", async () => {
    const ports = fakeChrome();
    const { Bridge, CallError } = await import("../src/background/bridge.ts");
    const bridge = new Bridge("sh.amux.browser");
    bridge.hold(true);
    const pending = bridge.request("listProfiles");
    ports[0]!.deliver({ hello: { version: "0.10.3", framing: 2 } });
    await expect(pending).rejects.toBeInstanceOf(CallError);
    expect(bridge.framing).toBe(2);
    expect(ports[0]!.disconnected).toBe(true);
  });
});
