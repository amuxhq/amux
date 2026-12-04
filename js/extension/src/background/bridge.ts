// The way to amux: native messaging to `amux internal browser`, which speaks
// high-level JSON operations over stdin/stdout (framing 3) and owns the
// typed `amux.v1` client calls and fleet projection on the Rust side.

/** How a request or stream failed: gRPC's status code and message. */
export interface RpcError {
  code: number;
  message: string;
}

/** Why amux could not be reached at all. */
export type Unreachable =
  /** No host manifest: amux is not installed, or is older than this extension. */
  | "not-installed"
  /** The host ran and stopped: amux is installed but its bridge failed. */
  | "stopped";

export class CallError extends Error {
  constructor(readonly end: RpcError) {
    super(end.message || `amux ended the call with code ${end.code}`);
  }
}

/** gRPC's "unavailable": the daemon is not answering. */
export const UNAVAILABLE = 14;

/**
 * The revision of the framing this extension speaks: high-level JSON
 * operations. An amux whose bridge says less is older than this extension.
 */
export const FRAMING = 3;

interface OpenUnary {
  kind: "unary";
  resolve(value: unknown): void;
  reject(error: CallError): void;
}

interface OpenStream {
  kind: "stream";
  onEvent(event: unknown): void;
  onEnd(end: RpcError): void;
}

type Open = OpenUnary | OpenStream;

export function toBase64(bytes: Uint8Array): string {
  let binary = "";
  const step = 0x8000;
  for (let at = 0; at < bytes.length; at += step) {
    binary += String.fromCharCode(...bytes.subarray(at, at + step));
  }
  return btoa(binary);
}

/** A frame as the bridge sends it. */
type Frame =
  | { hello: { version: string; framing: number } }
  | { id: number; ok: unknown }
  | { id: number; error: RpcError }
  | { id: number; event: unknown }
  | { id: number; end: RpcError };

/** The native port, opened on first use and again after it closes. */
export class Bridge {
  private port: chrome.runtime.Port | null = null;
  private next = 1;
  private open = new Map<number, Open>();
  /** The amux version the bridge said it is, once it said. */
  version: string | null = null;
  /** The revision of the framing the bridge said it speaks, once it said. */
  framing: number | null = null;
  /** Why the last port closed, if it did. */
  unreachable: Unreachable | null = null;
  private listeners = new Set<() => void>();
  /** Whether to keep the port open with no call open, while a panel watches. */
  private held = false;

  constructor(private readonly host: string) {}

  /**
   * Keeps the port open between calls, or lets it close once no call is
   * open: an open native port keeps the service worker and the bridge
   * process running.
   */
  hold(held: boolean) {
    this.held = held;
    this.release();
  }

  private release() {
    if (this.held || this.open.size > 0 || !this.port) return;
    const port = this.port;
    this.forget();
    port.disconnect();
  }

  /** What a closed port said of itself, gone with it. */
  private forget() {
    this.port = null;
    this.version = null;
    this.framing = null;
  }

  /** Hears when reachability or the version changes. */
  onChange(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private changed() {
    for (const listener of this.listeners) listener();
  }

  private connect(): chrome.runtime.Port {
    if (this.port) return this.port;
    this.version = null;
    this.framing = null;
    const port = chrome.runtime.connectNative(this.host);
    this.port = port;
    port.onMessage.addListener((frame: Frame) => this.receive(frame));
    port.onDisconnect.addListener(() => {
      if (this.port !== port) return;
      const error = chrome.runtime.lastError?.message ?? "";
      this.forget();
      this.unreachable = /not found|forbidden/i.test(error) ? "not-installed" : "stopped";
      const ended: RpcError = { code: UNAVAILABLE, message: error || "amux's bridge stopped" };
      const open = [...this.open.values()];
      this.open.clear();
      for (const call of open) {
        if (call.kind === "unary") call.reject(new CallError(ended));
        else call.onEnd(ended);
      }
      this.changed();
    });
    return port;
  }

  private receive(frame: Frame) {
    if ("hello" in frame) {
      this.version = frame.hello.version;
      this.framing = frame.hello.framing;
      this.unreachable = null;
      if (frame.hello.framing < FRAMING) {
        const ended: RpcError = { code: 9, message: "this version of amux needs updating" };
        const open = [...this.open.values()];
        this.open.clear();
        for (const call of open) {
          if (call.kind === "unary") call.reject(new CallError(ended));
          else call.onEnd(ended);
        }
        const port = this.port;
        this.port = null;
        port?.disconnect();
      }
      this.changed();
      return;
    }
    const call = this.open.get(frame.id);
    if (!call) return;
    if (call.kind === "unary") {
      this.open.delete(frame.id);
      if ("ok" in frame) call.resolve(frame.ok);
      else if ("error" in frame) call.reject(new CallError(frame.error));
      else if ("end" in frame) call.reject(new CallError(frame.end));
      this.release();
      return;
    }
    if ("end" in frame) {
      this.open.delete(frame.id);
      call.onEnd(frame.end);
      this.release();
      return;
    }
    if ("error" in frame) {
      this.open.delete(frame.id);
      call.onEnd(frame.error);
      this.release();
      return;
    }
    if ("event" in frame) {
      call.onEvent(frame.event);
    }
  }

  /** Sends one unary operation and resolves with its `ok` payload. */
  request<T = unknown>(op: string, params: Record<string, unknown> = {}): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const id = this.next++;
      this.open.set(id, {
        kind: "unary",
        resolve: (value) => resolve(value as T),
        reject,
      });
      try {
        this.connect().postMessage({ id, op, ...params });
      } catch (error) {
        if (this.open.delete(id)) {
          reject(new CallError({ code: UNAVAILABLE, message: String(error) }));
        }
      }
    });
  }

  /** Opens a streaming operation and returns a function that cancels it. */
  stream<T = unknown>(
    op: string,
    params: Record<string, unknown>,
    onEvent: (event: T) => void,
    onEnd: (end: RpcError) => void,
  ): () => void {
    const id = this.next++;
    this.open.set(id, {
      kind: "stream",
      onEvent: (event) => onEvent(event as T),
      onEnd,
    });
    try {
      this.connect().postMessage({ id, op, ...params });
    } catch (error) {
      if (this.open.delete(id)) {
        onEnd({ code: UNAVAILABLE, message: String(error) });
      }
    }
    return () => {
      if (this.open.delete(id)) {
        this.port?.postMessage({ id, cancel: true });
        this.release();
      }
    };
  }
}
