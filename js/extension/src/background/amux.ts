// amux as the extension sees it: the profiles, each profile's fleet kept
// from `subscribeFleet`, and sending a page review to an agent through
// `amux internal browser`'s high-level JSON operations.

import {
  type AgentChoice,
  byPage,
  type Destination,
  type Folder,
  type PendingReview,
  type Reach,
} from "../shared/messages.ts";
import { Bridge, CallError, FRAMING, toBase64, UNAVAILABLE } from "./bridge.ts";

interface FleetSnapshot {
  caughtUp: boolean;
  localHost: string;
  agents: AgentChoice[];
  folders: Folder[];
  more?: boolean;
}

interface Profile {
  id: string;
  label: string;
  localHost: string;
  agents: AgentChoice[];
  folders: Folder[];
  pendingAgents: AgentChoice[];
  pendingFolders: Folder[];
  cancel: () => void;
}

/** How long to wait before subscribing again after a stream ends. */
const RETRY_MS = [500, 1000, 2000, 5000, 10000];

/** How long a new agent may take to appear in the fleet before its review is sent. */
const NEW_AGENT_PATIENCE_MS = 15000;

export interface Image {
  png: Uint8Array;
}

function randomHex(bytes: number): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(bytes)), (byte) => byte.toString(16).padStart(2, "0")).join(
    "",
  );
}

export class Amux {
  readonly bridge: Bridge;
  private profiles = new Map<string, Profile>();
  private watching = false;
  private retries = 0;
  private retry: ReturnType<typeof setTimeout> | null = null;
  private daemon: "unknown" | "answering" | "not-running" = "unknown";
  private stopDetail = "";
  private listeners = new Set<() => void>();

  constructor(host: string) {
    this.bridge = new Bridge(host);
    this.bridge.onChange(() => this.changed());
  }

  onChange(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  private changed() {
    for (const listener of this.listeners) listener();
  }

  reach(): Reach {
    if (this.bridge.unreachable === "not-installed") return { status: "not-installed" };
    // An amux older than this extension serves none of the calls it makes.
    if (this.bridge.framing !== null && this.bridge.framing < FRAMING) return { status: "not-installed" };
    if (this.daemon === "not-running") return { status: "not-running" };
    if (this.bridge.unreachable === "stopped" && this.daemon !== "answering") {
      return { status: "stopped", detail: this.stopDetail };
    }
    if (this.bridge.version && this.daemon === "answering") return { status: "ok", version: this.bridge.version };
    return { status: "connecting" };
  }

  profileList(): Array<{ id: string; label: string }> {
    return [...this.profiles.values()].map(({ id, label }) => ({ id, label }));
  }

  /** Keeps every profile's fleet while something is watching. */
  async watch(): Promise<void> {
    if (this.watching) return;
    this.watching = true;
    this.bridge.hold(true);
    await this.open();
  }

  /**
   * Stops every stream and lets the native port close once no call is open,
   * so the service worker and the bridge process may stop.
   */
  unwatch() {
    this.watching = false;
    this.bridge.hold(false);
    if (this.retry) clearTimeout(this.retry);
    this.retry = null;
    for (const profile of this.profiles.values()) {
      profile.cancel();
    }
    this.profiles.clear();
  }

  private again() {
    if (!this.watching || this.retry) return;
    const wait = RETRY_MS[Math.min(this.retries, RETRY_MS.length - 1)]!;
    this.retries += 1;
    this.retry = setTimeout(() => {
      this.retry = null;
      void this.open();
    }, wait);
  }

  private async open() {
    if (!this.watching) return;
    let listed: Array<{ id: string; label: string }>;
    try {
      listed = await this.bridge.request<Array<{ id: string; label: string }>>("listProfiles");
      this.daemon = "answering";
    } catch (error) {
      if (error instanceof CallError && error.end.code === UNAVAILABLE && this.bridge.version) {
        this.daemon = "not-running";
      } else {
        this.stopDetail = error instanceof Error ? error.message : String(error);
      }
      this.changed();
      this.again();
      return;
    }
    this.retries = 0;
    const wanted = new Set(listed.map((profile) => profile.id));
    for (const [id, profile] of this.profiles) {
      if (!wanted.has(id)) {
        profile.cancel();
        this.profiles.delete(id);
      }
    }
    for (const { id, label } of listed) {
      if (!this.profiles.has(id)) this.subscribe(id, label);
    }
    this.changed();
  }

  private subscribe(id: string, label: string) {
    const profile: Profile = {
      id,
      label: label || "amux",
      localHost: "",
      agents: [],
      folders: [],
      pendingAgents: [],
      pendingFolders: [],
      cancel: () => {},
    };
    this.profiles.set(id, profile);
    profile.cancel = this.bridge.stream<FleetSnapshot>(
      "subscribeFleet",
      { profile: id },
      (snapshot) => {
        if (this.profiles.get(id) !== profile) return;
        profile.pendingAgents.push(...snapshot.agents);
        profile.pendingFolders.push(...snapshot.folders);
        if (snapshot.more) return;
        profile.localHost = snapshot.localHost;
        profile.agents = profile.pendingAgents;
        profile.folders = profile.pendingFolders;
        profile.pendingAgents = [];
        profile.pendingFolders = [];
        this.changed();
      },
      () => {
        // The stream ended: start the fleet again from a fresh listing.
        if (this.profiles.get(id) === profile) {
          this.profiles.delete(id);
        }
        this.changed();
        this.again();
      },
    );
  }

  folderList(): Folder[] {
    const folders: Folder[] = [];
    for (const profile of this.profiles.values()) {
      folders.push(...profile.folders);
    }
    return folders;
  }

  async agents(): Promise<AgentChoice[]> {
    const all: AgentChoice[] = [];
    for (const profile of this.profiles.values()) {
      all.push(...profile.agents);
    }
    return all;
  }

  /**
   * Sends a tab's review to its destination: creates the agent first when
   * it is a new one, stores each screenshot with the agent, then sends the
   * words with a review of each page and the snippets after them. Answers
   * the name it was sent to. `created` hears a new agent as soon as it
   * exists, so a send that fails after it can be retried to that agent.
   */
  async send(
    destination: Destination,
    review: PendingReview,
    message: string,
    images: Map<string, Image>,
    created: (agent: Destination) => void,
  ): Promise<string> {
    const profile = this.profiles.get(destination.profile);
    if (!profile) throw new Error("That profile is not open any more.");
    let host: string;
    let agent: string;
    if (destination.kind === "new") {
      const made = await this.bridge.request<{ host: string; agent: string }>("createAgent", {
        profile: profile.id,
        cwd: destination.cwd,
        agent: randomHex(16),
      });
      host = made.host;
      agent = made.agent;
      created({ kind: "agent", profile: profile.id, host, agent });
      await this.until(profile, host, agent);
    } else {
      host = destination.host;
      agent = destination.agent;
    }

    const pages = [];
    for (const page of byPage(review.comments)) {
      const comments = [];
      for (const [index, comment] of page.comments.entries()) {
        // Named by its pin's number on its page.
        const name = `region-${index + 1}.png`;
        comments.push(await this.anchored(profile.id, host, agent, comment, images.get(comment.id), name));
      }
      pages.push({ url: page.url, title: page.title, comments });
    }
    const placeholders = "￼".repeat(pages.length + review.snippets.length);
    const words = message.trim();
    const text = words ? `${words}\n\n${placeholders}` : placeholders;
    const verdict = await this.bridge.request<{ accepted: boolean; refusal?: string; detail?: string }>("sendPrompt", {
      profile: profile.id,
      host,
      agent,
      inputId: randomHex(16),
      text,
      pages,
      texts: review.snippets.map(({ name, text }) => ({ name, text })),
    });
    if (!verdict.accepted) {
      throw new Error(verdict.detail || `The agent did not take it (${verdict.refusal ?? "refused"}).`);
    }
    const choices = await this.agents();
    return choices.find((choice) => choice.agent === agent)?.name ?? "the agent";
  }

  /** A comment as the wire carries it, its screenshot stored with the agent first. */
  private async anchored(
    profile: string,
    host: string,
    agent: string,
    comment: PendingReview["comments"][number],
    shot: Image | undefined,
    name: string,
  ) {
    let image = null;
    if (shot) {
      image = await this.bridge.request("putBlob", {
        profile,
        host,
        agent,
        name,
        mime: "image/png",
        bytes: toBase64(shot.png),
      });
    }
    return { text: comment.text, element: comment.element, quote: comment.quote, image };
  }

  /** Waits for a new agent to appear in its profile's fleet. */
  private async until(profile: Profile, host: string, agent: string) {
    const deadline = Date.now() + NEW_AGENT_PATIENCE_MS;
    while (Date.now() < deadline) {
      if (profile.agents.some((choice) => choice.host === host && choice.agent === agent)) return;
      await new Promise((done) => setTimeout(done, 100));
    }
    throw new Error("The new agent did not start in time.");
  }
}
