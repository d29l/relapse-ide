#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Runs the helper against dev/mock_relapse.py. No game, no real sockets."""
import concurrent.futures, hashlib, json, os, queue, socket, subprocess, sys, tempfile, threading, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def lines(proc):
    q = queue.Queue()
    threading.Thread(target=lambda: [q.put(l.rstrip("\n")) for l in proc.stdout], daemon=True).start()
    return q


def until(q, want, seconds=8):
    end = time.time() + seconds
    while time.time() < end:
        try:
            line = q.get(timeout=max(0.01, end - time.time()))
        except queue.Empty:
            break
        if want(line):
            return line
    raise AssertionError("timed out")


def run(clients, body, extra=()):
    with tempfile.TemporaryDirectory(dir=os.environ["XDG_RUNTIME_DIR"]) as d:
        dead = socket.socket(socket.AF_UNIX)  # left by a launcher that exited
        dead.bind(f"{d}/relapse-Dead.sock")
        dead.close()
        mock = subprocess.Popen([sys.executable, "-I", f"{ROOT}/dev/mock_relapse.py", d, *clients, *extra], stdout=subprocess.PIPE, text=True)
        mock_out = lines(mock)
        until(mock_out, lambda l: l == "mock up")
        app = subprocess.Popen(["node", f"{ROOT}/helper/src/main.ts"], env={**os.environ, "RELAPSE_IDE_SOCKET_DIR": d},
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
        q = lines(app)
        send = lambda m: (app.stdin.write(json.dumps(m) + "\n"), app.stdin.flush())
        try:
            body(d, send, lambda want, s=8: json.loads(until(q, lambda l: want(json.loads(l)), s)), lambda want, s=8: until(mock_out, want, s), q)
            app.stdin.close()
            assert app.wait(3) == 0, "helper did not end with the app"
        finally:
            app.kill(); mock.kill()


def named(m, *names):
    return m["type"] == "clients" and [(c["profile"], c["ready"]) for c in m["clients"]] == list(names)


def several(d, send, app, mock, q):
    app(lambda m: named(m, ("Alt", True), ("Default", True), ("Stuck", False)))
    mock(lambda l: l == "output script Default"); time.sleep(0.8)
    source = 'print("hi \\"there\\"")\n-- \\ ]] é 🦅 \r\n\twarn("careful")\n'
    send({"op": "execute", "id": 1, "clients": [f"{d}/relapse-Default.sock"], "name": 'a "b".luau', "source": source})
    digest = hashlib.sha256(source.encode()).hexdigest()
    mock(lambda l: l.endswith(digest) and l.startswith("ran Default"))
    app(lambda m: m["type"] == "output" and m["level"] == "print" and m["text"] == 'hi "there"')
    app(lambda m: m["type"] == "output" and m["level"] == "warn" and m["text"] == "careful")
    send({"op": "execute", "id": 2, "clients": [f"{d}/relapse-Stuck.sock"], "name": "b", "source": "x()"})
    assert app(lambda m: m["type"] == "result" and m["id"] == 2)["ok"] is False
    send({"op": "execute", "id": 3, "clients": [f"{d}/relapse-Gone.sock"], "name": "b", "source": "x()"})
    assert app(lambda m: m["type"] == "result" and m["id"] == 3)["ok"] is False
    while not q.empty(): q.get()
    time.sleep(3.5)
    assert q.empty(), f"not quiet while idle: {q.get()}"


def none(d, send, app, mock, q):
    app(lambda m: named(m))
    send({"op": "refresh"})
    app(lambda m: named(m))


def late(d, send, app, mock, q):
    app(lambda m: named(m, ("Default", False)))
    app(lambda m: named(m, ("Default", True)))


def lossy(d, send, app, mock, q):
    mock(lambda l: l.startswith("lost")); mock(lambda l: l == "output script Default", 20); time.sleep(1)
    send({"op": "execute", "id": 1, "clients": [f"{d}/relapse-Default.sock"], "name": "a", "source": 'print("back")'})
    app(lambda m: m["type"] == "output" and m["text"] == "back")


TESTS = {"no client": ([], none), "several, one stuck, idle": (["Default", "Alt", "Stuck:never"], several),
         "becomes ready": (["Default:wait=3"], late), "lost output script": (["Default"], lossy, ("--lose", "1"))}
# Each has its own folder and sockets, so they run at the same time.
with concurrent.futures.ThreadPoolExecutor() as pool:
    running = {name: pool.submit(run, *test) for name, test in TESTS.items()}
failed = [name for name, test in running.items() if test.exception()]
for name, test in running.items():
    print("FAIL" if name in failed else "ok  ", name, repr(test.exception()) if name in failed else "")
sys.exit(bool(failed))
