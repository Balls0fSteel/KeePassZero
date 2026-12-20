"""Run three isolated Linux terminal clients locally or via configured SSH aliases."""
import argparse
import base64
import contextlib
from pathlib import Path
import re
import select
import subprocess as sp
import sys

parser = argparse.ArgumentParser(description=__doc__)
target = parser.add_mutually_exclusive_group(required=True)
target.add_argument("--local", type=Path, metavar="BINARY")
target.add_argument("--ssh", nargs=3, metavar="ALIAS", help="hosts with a staged kpz-lab directory")
parser.add_argument("--ssh-config", type=Path, help="optional isolated SSH configuration")
args = parser.parse_args()


def command(i, role):
    if args.local:
        return [sys.executable, str(Path(__file__).with_name("test-terminal.py")),
                str(args.local.resolve()), "--replica", role]
    host = args.ssh[i]
    if not re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9.-]*", host):
        parser.error("use an SSH host alias")
    config = ["-F", str(args.ssh_config)] if args.ssh_config else []
    return ["ssh", *config, "-T", "-oBatchMode=yes", "-oForwardAgent=no", "-oConnectTimeout=15", host,
            'cd kpz-lab && exec nice -n 19 "$HOME/.venv-linux/bin/python" '
            'tools/linux/test-terminal.py ./kpz --replica ' + role]


def receive(p):
    if not select.select([p.stdout], [], [], 60)[0]:
        raise TimeoutError("replica stalled")
    line = p.stdout.readline(65536)
    if not line.endswith(b"\n") or not base64.b64decode(line[:-1], validate=True).startswith(
            bytes.fromhex("03d9a29a67fb4bb5")):
        raise RuntimeError("expected an encrypted fixture")
    return line


with contextlib.ExitStack() as stack:
    peers = []
    try:
        for i, role in enumerate("ABC"):
            peers.append(stack.enter_context(sp.Popen(command(i, role), stdin=sp.PIPE, stdout=sp.PIPE)))
        for phase in ("divergent edits", "pairwise merges", "conflict copies", "stable replay"):
            revisions = [receive(p) for p in peers]
            if phase == "stable replay":
                if len(set(revisions)) != 1:
                    raise RuntimeError("replicas did not converge")
                deliveries = [base64.b64encode(b"done")+b"\n"] * 3
            elif phase == "conflict copies":
                deliveries = [revisions[0]] * 3
            else:
                deliveries = revisions[1:] + revisions[:1]
            for p, line in zip(peers, deliveries):
                p.stdin.write(line)
                p.stdin.flush()
            print(phase, "passed", flush=True)
        for p in peers:
            if p.wait(timeout=15):
                raise RuntimeError("replica failed")
    finally:
        for p in peers:
            if p.poll() is None:
                p.kill()
