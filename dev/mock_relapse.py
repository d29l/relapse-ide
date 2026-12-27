#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Stands in for Relapse's sockets, for testing without a game.

    python3 -I dev/mock_relapse.py <socket-dir> [profile[:never|:wait=SECONDS] ...] [--lose N]

Speaks the real wire protocol (u32 big-endian length + JSON). It cannot run
Luau: executing the output script publishes its channel, and print/warn/error
calls with a plain string in a user's script come back as output. `--lose N`
accepts the first N scripts and drops them, like a game that is still starting.
Received user scripts are printed as `ran <profile> <name> <bytes> <sha256>`.
"""
import hashlib, json, os, re, socket, struct, sys, threading, time

CHANNEL = "relapsegtk.session.v2"
CONSOLE = "relapsegtk.console.v3"
LOOKUP = "lapse.datamodel.v1"
# What the fake games hold, by path: class and children.
GAME = {
    ("game",): ("DataModel", {"Workspace": "Workspace", "Players": "Players"}),
    ("workspace",): ("Workspace", {"Baseplate": "Part", "My Car": "Model", "Zombies": "Folder"}),
    ("game", "Workspace"): ("Workspace", {"Baseplate": "Part", "My Car": "Model", "Zombies": "Folder"}),
    ("workspace", "Zombies"): ("Folder", {"Walker": "Model", "Runner": "Model"}),
    ("workspace", "Baseplate"): ("Part", {}),
}


def send(conn, obj):
    body = json.dumps(obj).encode()
    conn.sendall(struct.pack(">I", len(body)) + body)


def read(conn, n):
    data = b""
    while len(data) < n:
        chunk = conn.recv(n - len(data))
        if not chunk:
            raise ConnectionError
        data += chunk
    return data


def recv(conn):
    return json.loads(read(conn, struct.unpack(">I", read(conn, 4))[0]))


def unescape(s):
    return re.sub(r"\\(000|.)", lambda m: {"n": "\n", "r": "\r", "000": "\0"}.get(m[1], m[1]), s, flags=re.S)


STRING = r'"((?:[^"\\]|\\.)*)"'
WRAPPED = re.compile(r"getgenv\(\)\.__relapsegtk_session_v2\.execute\(" + STRING + ", " + STRING + r"\)", re.S)


class Client:
    def __init__(self, directory, spec, lose):
        self.name, _, option = spec.partition(":")
        self.wait = float(option[5:]) if option.startswith("wait=") else 0
        self.ready_at = None  # counted from the first connection, however late that is
        self.never = option == "never"
        self.lose, self.published, self.console, self.lookup, self.peers = lose, False, False, False, []
        self.server = socket.socket(socket.AF_UNIX)
        path = f"{directory}/relapse-{self.name}.sock"
        if os.path.exists(path):
            os.unlink(path)
        self.server.bind(path)
        self.server.listen()
        threading.Thread(target=self.accept, daemon=True).start()

    @property
    def ready(self):
        return not self.never and (not self.wait or (self.ready_at is not None and time.time() >= self.ready_at))

    def accept(self):
        while True:
            conn, _ = self.server.accept()
            threading.Thread(target=self.guard, args=(conn,), daemon=True).start()

    def guard(self, conn):
        try:
            self.serve(conn)
        except (ConnectionError, OSError):
            pass
        finally:
            if conn in self.peers:
                self.peers.remove(conn)
            conn.close()

    def serve(self, conn):
        channel = recv(conn)["channel"]
        if channel == CHANNEL and self.published:
            send(conn, {"ok": True, "version": 1, "max_message_bytes": 8388608})
            while True:
                if recv(conn).get("op") == "configure":
                    self.peers.append(conn)
                    send(conn, {"type": "configured", "version": 2, "redirect": True})
        if channel == CONSOLE and self.console:
            send(conn, {"ok": True, "version": 1, "max_message_bytes": 8388608})
            place = {"type": "place", "placeId": "42", "jobId": "0da8e4ed-0000-4000-8000-000000000001"}
            for message in ({"type": "state", "title": "", "visible": False}, place, {**place, "name": f"Game of {self.name}"}):
                send(conn, message)
            return recv(conn)
        if channel == LOOKUP and self.lookup:
            send(conn, {"ok": True, "version": 1, "max_message_bytes": 8388608})
            while True:
                asked = recv(conn)
                steps = tuple(step["n"] for step in asked["path"])
                print(f"looked {self.name} {'.'.join(steps)}", flush=True)
                class_, children = GAME.get(steps, (None, {}))
                answer = {"ok": True, "class": class_, "children": [{"n": n, "c": c} for n, c in children.items()], "more": 0}
                send(conn, {"type": "resolved", "id": asked["id"], **(answer if class_ else {"ok": False, "error": "not found"})})
        if channel != "@main":
            return send(conn, {"ok": False, "error": "unknown_channel"})
        send(conn, {"ok": True, "version": 1, "max_message_bytes": 8388608})
        self.ready_at = self.ready_at or time.time() + self.wait
        ready = self.ready
        send(conn, {"type": "hello", "ready": ready, "session": int(ready), "pid": 11, "profile": "default"})
        if not ready and not self.never:
            def later():
                time.sleep(max(0, self.ready_at - time.time()))
                try:
                    send(conn, {"type": "status", "ready": True, "session": 1})
                except OSError:
                    pass  # a short probe that has hung up already
            threading.Thread(target=later, daemon=True).start()
        while True:
            msg = recv(conn)
            send(conn, {"type": "exec_result", "script_id": msg["script_id"], "phase": "submitted"})
            self.run(msg.get("name", ""), msg["source"])

    def run(self, name, source):
        if self.lose > 0:
            self.lose -= 1
            return print(f"lost {self.name} {name}", flush=True)
        if "RelapseChannel.new" in source and CHANNEL in source:
            self.published = True
            return print(f"output script {self.name}", flush=True)
        if "RelapseChannel.new" in source and CONSOLE in source:
            self.console = True
            return print(f"console script {self.name}", flush=True)
        if "RelapseChannel.new" in source and LOOKUP in source:
            self.lookup = True
            return print(f"lookup script {self.name}", flush=True)
        wrapped = WRAPPED.fullmatch(source)
        if wrapped:
            source, name = unescape(wrapped[1]), unescape(wrapped[2])
        digest = hashlib.sha256(source.encode()).hexdigest()
        print(f"ran {self.name} {name} {len(source.encode())} {digest}", flush=True)
        for level, text in re.findall(r"\b(print|warn|error)\(" + STRING + r"\)", source)[:200]:
            for peer in list(self.peers):
                send(peer, {"type": "output", "entries": [{"level": level, "text": unescape(text)}], "dropped": 0})


args, lose = sys.argv[1:], 0
if "--lose" in args:
    i = args.index("--lose")
    lose = int(args[i + 1])
    del args[i:i + 2]
clients = [Client(args[0], spec, lose) for spec in args[1:]]
print("mock up", flush=True)
threading.Event().wait()
