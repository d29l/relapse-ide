// SPDX-License-Identifier: GPL-3.0-or-later
// Relapse IDE's link to Relapse. The official SDK only exists for Node, so the
// app starts this process and talks to it in JSON lines:
//   in   {"op":"execute","id":1,"clients":["/tmp/relapse-Default.sock"],"name":"a.luau","source":"..."}
//        {"op":"refresh"}
//   out  {"type":"clients","clients":[{"id","profile","ready"}]}   only when something changed
//        {"type":"result","id":1,"client","profile","ok":true}      sent, NOT proof that it ran
//        {"type":"output","profile","level","text"}
// It ends when the app closes stdin.

import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { Client, RelapseError, listClients } from "relapsesdk";
import type { Channel, ClientInfo } from "relapsesdk";
import { luaString } from "./lua.ts";

const OUTPUT_CHANNEL = "relapsegtk.session.v2";
const OUTPUT_KEY = "__relapsegtk_session_v2";
const OUTPUT_SCRIPT = readFileSync(new URL("../luau/session.luau", import.meta.url), "utf8");
const BACKOFF_SECONDS = [1, 2, 5, 10, 30];
const SCAN_MS = 1000;

const directory = process.env.RELAPSE_IDE_SOCKET_DIR || "/tmp";
const shutdown = new AbortController();
const games = new Map<string, Game>();
let lastReport = "";

function emit(message: object) {
  process.stdout.write(JSON.stringify(message) + "\n");
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** One running client: a connection that stays open, and its output channel. */
class Game {
  readonly info: ClientInfo;
  readonly client: Client;
  output: Channel | undefined;
  /** Aborted when the game reloads or goes away; a new one per game session. */
  #life: AbortController | undefined;

  constructor(client: Client) {
    this.client = client;
    this.info = client.info;
    const main = client.mainChannel;
    let game = `${main.ready} ${main.session}`;
    main.on("status", status => {
      const now = `${status.ready} ${status.session}`;
      if (now === game) return;
      game = now;
      this.#follow();
      report();
    });
    main.on("log", entry => this.print(entry.level, entry.text));
    main.on("close", () => {
      this.#life?.abort();
      if (games.get(this.info.socketPath) === this) games.delete(this.info.socketPath);
      report();
    });
    this.#follow();
  }

  get profile(): string { return this.info.profile ?? "Relapse"; }
  get ready(): boolean { return this.client.mainChannel.ready; }

  print(level: string, text: string) {
    emit({ type: "output", profile: this.profile, level, text });
  }

  /** Called when a game arrives, reloads or goes away. */
  #follow() {
    this.#life?.abort();
    this.#life = undefined;
    this.output?.close();
    this.output = undefined;
    if (!this.ready) return;
    this.#life = new AbortController();
    void this.#keepOutput(this.#life.signal);
  }

  /** Relapse can accept a script and lose it while a game starts, so this keeps
   *  sending the output script until its channel answers, and again if it goes away. */
  async #keepOutput(signal: AbortSignal) {
    let attempt = 0;
    while (!signal.aborted) {
      try {
        await this.client.mainChannel.execute(OUTPUT_SCRIPT, { name: "relapsegtk-session.luau", signal });
        const channel = await this.#openOutput(signal);
        attempt = 0;
        const closed = new Promise<void>(resolve => channel.once("close", () => resolve()));
        channel.on("message", message => this.#receive(message));
        await channel.send({ op: "configure", version: 2, redirect: true });
        if (signal.aborted) { channel.close(); return; }
        this.output = channel;
        await closed;
        if (this.output === channel) this.output = undefined;
      } catch {
        // Not reported: it is retried, and scripts still run without it.
      }
      const seconds = BACKOFF_SECONDS[Math.min(attempt++, BACKOFF_SECONDS.length - 1)]!;
      await sleep(seconds * 1000, undefined, { signal }).catch(() => {});
    }
  }

  async #openOutput(signal: AbortSignal): Promise<Channel> {
    const deadline = Date.now() + 5000;
    for (;;) {
      try {
        return await this.client.openChannel(OUTPUT_CHANNEL, { signal });
      } catch (error) {
        const unpublished = error instanceof RelapseError && error.code === "channel_rejected";
        if (!unpublished || Date.now() > deadline) throw error;
        await sleep(250, undefined, { signal });
      }
    }
  }

  #receive(message: unknown) {
    if (typeof message !== "object" || message === null) return;
    const { type, entries, dropped } = message as { type?: unknown; entries?: unknown; dropped?: unknown };
    if (type !== "output" || !Array.isArray(entries)) return;
    for (const entry of entries) {
      if (entry && typeof entry.text === "string") {
        this.print(typeof entry.level === "string" ? entry.level : "print", entry.text);
      }
    }
    if (typeof dropped === "number" && dropped > 0) {
      this.print("warn", `${dropped} messages dropped: output arrived too quickly.`);
    }
  }

  async execute(name: string, source: string) {
    // Through the output script, so prints come back and errors have a trace.
    if (this.output?.connected) {
      await this.client.mainChannel.execute(
        `getgenv().${OUTPUT_KEY}.execute(${luaString(source)}, ${luaString(name)})`,
        { name: "relapsegtk-execute.luau" },
      );
    } else {
      await this.client.mainChannel.execute(source, { name });
    }
  }

  close() {
    this.#life?.abort();
    this.client.close();
  }
}

function report(force = false) {
  const clients = [...games.values()]
    .map(game => ({ id: game.info.socketPath, profile: game.profile, ready: game.ready }))
    .sort((a, b) => a.profile.localeCompare(b.profile));
  const text = JSON.stringify(clients);
  if (!force && text === lastReport) return;
  lastReport = text;
  emit({ type: "clients", clients });
}

let scanning: Promise<void> | undefined;

/** Connects to clients we don't know yet. Dead sockets are skipped by the SDK. */
function scan(): Promise<void> {
  scanning ??= (async () => {
    for (const info of await listClients({ directory, signal: shutdown.signal })) {
      if (games.has(info.socketPath)) continue;
      const client = await Client.connect({ socketPath: info.socketPath, signal: shutdown.signal }).catch(() => undefined);
      if (client) games.set(info.socketPath, new Game(client));
    }
  })().catch(() => {}).finally(() => { scanning = undefined; });
  return scanning;
}

type Request =
  | { op: "refresh" }
  | { op: "execute"; id: number; clients: string[]; name: string; source: string };

async function handle(request: Request) {
  if (request.op === "refresh") {
    await scan();
    report(true);
    return;
  }
  if (request.op !== "execute") return;
  await Promise.all(request.clients.map(async id => {
    const game = games.get(id);
    const result = { type: "result", id: request.id, client: id, profile: game?.profile ?? "" };
    if (!game) return emit({ ...result, ok: false, detail: "The client is gone." });
    try {
      await game.execute(request.name, request.source);
      emit({ ...result, ok: true });
    } catch (error) {
      emit({ ...result, ok: false, detail: errorText(error) });
    }
  }));
}

function stop() {
  if (shutdown.signal.aborted) return;
  shutdown.abort();
  for (const game of games.values()) game.close();
  setTimeout(() => process.exit(0), 100).unref();
}

const input = createInterface({ input: process.stdin });
input.on("line", line => {
  let request: Request;
  try { request = JSON.parse(line); } catch { return; }
  void handle(request);
});
input.on("close", stop);
process.once("SIGTERM", stop);
process.once("SIGINT", stop);
process.stdout.on("error", stop);

report(true);
while (!shutdown.signal.aborted) {
  await scan();
  report();
  await sleep(SCAN_MS, undefined, { signal: shutdown.signal }).catch(() => {});
}
