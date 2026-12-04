#!/usr/bin/env python3
"""Benchmark of makit-statusline against its budget (#340).

The helper runs after every assistant message and Claude Code waits for it, so its cost is a hard budget, measured, not
assumed. Budget (agreed 2026-12-05):

  * the extra time makit adds to one refresh is at most 20 ms at p95:
        p95(helper forwarding to a user script) - p95(the same user script run directly) <= 20 ms
  * with no user script (makit prints its own line), p95 <= 20 ms
  * with nobody listening on hook.sock, the same budget holds (the send is dropped, never waited for)
  * a user script slower than the 300 ms deadline is cut off: the run ends within 450 ms and prints the cached output
  * a user script that floods stdout is cut off the same way

Groups, 100 sequential runs each by default, with the real captured JSON on stdin:
  A  `sh -c <user script>`                  (what Claude Code would run without makit; the control group)
  B  makit-statusline -> user script, hook.sock listening
  C  makit-statusline -> user script, hook.sock missing
  D  makit-statusline, no user script

Run it on the machine the budget is about (Intel i7 Mac), against the binary being judged:

    python3 native/scripts/bench-statusline.py --bin path/to/makit-statusline [--n 100] [--json out.json]

Exit code 0 only when every check holds; paste the printed table into docs (TRD #340, section 8.3).
"""
import argparse
import json
import os
import pathlib
import socket
import subprocess
import sys
import tempfile
import threading
import time

BUDGET_MS = 20.0
DEADLINE_MS = 300.0
DEADLINE_SLACK_MS = 150.0  # the run may take up to deadline + this (process start, kill, cache read)


def pct(values, p):
    s = sorted(values)
    return s[max(0, min(len(s) - 1, int(len(s) * p / 100.0 + 0.999999) - 1))]


def timed(cmd, env, stdin, n):
    out = []
    for _ in range(n):
        t0 = time.perf_counter()
        subprocess.run(cmd, input=stdin, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
        out.append((time.perf_counter() - t0) * 1000.0)
    return out


def once(cmd, env, stdin):
    t0 = time.perf_counter()
    r = subprocess.run(cmd, input=stdin, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env)
    return (time.perf_counter() - t0) * 1000.0, r.stdout


def write_settings(home, command):
    p = pathlib.Path(home) / ".claude" / "settings.json"
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(json.dumps({"statusLine": {"type": "command", "command": command}}))


def write_script(path, body):
    path.write_text("#!/bin/sh\n" + body + "\n")
    path.chmod(0o755)


class Listener:
    """A stand-in for makit's hook.sock: accepts connections and reads them to the end."""

    def __init__(self, path):
        pathlib.Path(path).parent.mkdir(parents=True, exist_ok=True)
        self.srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.srv.bind(str(path))
        self.srv.listen(128)
        self.count = 0
        threading.Thread(target=self._loop, daemon=True).start()

    def _loop(self):
        while True:
            try:
                c, _ = self.srv.accept()
            except OSError:
                return
            try:
                while c.recv(65536):
                    pass
            finally:
                c.close()
                self.count += 1


def row(name, v):
    return {"group": name, "n": len(v), "p50": round(pct(v, 50), 1), "p95": round(pct(v, 95), 1), "max": round(max(v), 1), "min": round(min(v), 1)}


def main():
    here = pathlib.Path(__file__).resolve()
    sample_default = here.parents[2] / "statusline" / "tests" / "fixtures" / "sample-2-after-first-response.json"
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True, help="path to makit-statusline")
    ap.add_argument("--n", type=int, default=100)
    ap.add_argument("--sample", default=str(sample_default))
    ap.add_argument("--json", help="also write the results here")
    args = ap.parse_args()

    stdin = pathlib.Path(args.sample).read_bytes()
    binary = os.path.abspath(args.bin)
    root = pathlib.Path(tempfile.mkdtemp(prefix="makit-sl-bench-"))
    user = root / "user.sh"
    write_script(user, "cat >/dev/null\nprintf 'USER LINE'")

    def env_for(home):
        return {"HOME": str(home), "PATH": "/usr/bin:/bin"}

    home_b, home_c, home_d = root / "hb", root / "hc", root / "hd"
    for h in (home_b, home_c, home_d):
        h.mkdir()
    write_settings(home_b, str(user))
    write_settings(home_c, str(user))
    listener = Listener(home_b / ".claude" / "makit" / "hook.sock")

    # warm the disk cache of the binary and of `sh` so the first run is not an outlier
    for _ in range(3):
        subprocess.run([binary], input=stdin, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env_for(home_d))
        subprocess.run(["sh", "-c", str(user)], input=stdin, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env_for(home_b))
    load = os.getloadavg()[0]
    print("load average (1 min): %.2f%s" % (load, "   <-- busy machine, numbers will be noisy; rerun when idle" if load > 2.0 else ""))

    a = timed(["sh", "-c", str(user)], env_for(home_b), stdin, args.n)
    b = timed([binary], env_for(home_b), stdin, args.n)
    c = timed([binary], env_for(home_c), stdin, args.n)
    d = timed([binary], env_for(home_d), stdin, args.n)
    time.sleep(0.2)

    rows = [row("A  direct user script (control)", a), row("B  helper -> user script, socket up", b),
            row("C  helper -> user script, no socket", c), row("D  helper, no user script", d)]
    checks = []
    pa = pct(a, 95)
    checks.append(("B - A at p95 <= %.0f ms" % BUDGET_MS, pct(b, 95) - pa, BUDGET_MS))
    checks.append(("C - A at p95 <= %.0f ms" % BUDGET_MS, pct(c, 95) - pa, BUDGET_MS))
    checks.append(("D at p95 <= %.0f ms" % BUDGET_MS, pct(d, 95), BUDGET_MS))

    # deadline: prime the cache with a good run, then make the user script slow
    once([binary], env_for(home_b), stdin)
    write_script(user, "cat >/dev/null\nsleep 2\nprintf 'SLOW'")
    t, out = once([binary], env_for(home_b), stdin)
    checks.append(("slow script: run ends within %.0f ms" % (DEADLINE_MS + DEADLINE_SLACK_MS), t, DEADLINE_MS + DEADLINE_SLACK_MS))
    cached_ok = out == b"USER LINE"
    checks.append(("slow script: prints the cached output", 0.0 if cached_ok else 1.0, 0.5))

    write_script(user, "cat >/dev/null\nhead -c 3000000 /dev/zero | tr '\\0' 'x'")
    t, out = once([binary], env_for(home_b), stdin)
    checks.append(("flooding script: run ends within %.0f ms" % (DEADLINE_MS + DEADLINE_SLACK_MS), t, DEADLINE_MS + DEADLINE_SLACK_MS))
    checks.append(("flooding script: output stays small", 0.0 if len(out) < 1000 else 1.0, 0.5))

    print("%-40s %5s %8s %8s %8s %8s" % ("group (ms)", "n", "p50", "p95", "max", "min"))
    for r in rows:
        print("%-40s %5d %8.1f %8.1f %8.1f %8.1f" % (r["group"], r["n"], r["p50"], r["p95"], r["max"], r["min"]))
    print("(hook.sock messages received by the stand-in listener: %d of %d runs in group B)" % (listener.count, args.n))
    print()
    failed = 0
    for name, value, limit in checks:
        ok = value <= limit
        failed += 0 if ok else 1
        print("%-4s %-52s %8.1f (limit %.1f)" % ("PASS" if ok else "FAIL", name, value, limit))
    if args.json:
        pathlib.Path(args.json).write_text(json.dumps({"rows": rows, "checks": [{"name": n, "value": round(v, 1), "limit": l, "ok": v <= l} for n, v, l in checks]}, indent=2))
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
