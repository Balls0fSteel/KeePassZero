"""Private PTY acceptance tests. Never echo captured terminal contents or paths."""
import argparse
import fcntl
import os
from pathlib import Path
import pty
import select
import shutil
import signal
import struct
import subprocess as sp
import tempfile
import termios
import time
import traceback

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("--qemu", action="store_true", help="run x86-64 on ARM64")
parser.add_argument("--minimal", action="store_true", help="empty bubblewrap root with no library tree")
parser.add_argument("--idle", action="store_true", help="also wait for real reveal and idle deadlines")
args = parser.parse_args()
fixtures = Path(__file__).resolve().parents[2] / "tests/fixtures"
pw = b"demopass"
fast = "k40_aeskdf10_aes_pw.kdbx"
db = "sample.kdbx"
otp = "k40_argon2d64m_aes_pw_totp.kdbx"
legacy = "k3_aeskdf100_keyfile_arbitrary.kdbx"
key = "keyfile_arbitrary128.key"
both = "gen_k41_chacha20_argon2id_nocomp_pw_keyfile_raw32.kdbx"
raw = "gen_keyfile_raw32.key"
secret = b"hunter2"
paste = b"\x1b[200~"
end = b"\x1b[201~"
leave = b"\x1b[?1049l"


def check(ok):
    if not ok:
        raise AssertionError()


def configure(folder):
    global command, env, work
    work = Path(folder)
    for name in (fast, otp, key, legacy, both, raw):
        shutil.copyfile(fixtures / name, work / name)
    shutil.copyfile(work / fast, work / db)
    env = dict(HOME=folder, TERM="xterm-256color", XDG_STATE_HOME=folder + "/state")
    emulator = [shutil.which("qemu-x86_64")] if args.qemu else []
    command = emulator + [str(args.binary.resolve())]
    if args.minimal:
        command = [shutil.which("bwrap"), "--unshare-user", "--unshare-net",
                   "--dev", "/dev", "--proc", "/proc", "--bind", folder, "/work",
                   "--chdir", "/work", "--setenv", "HOME", "/work",
                   "--setenv", "XDG_STATE_HOME", "/work/state",
                   "--ro-bind", str(args.binary.resolve()), "/kpz"]
        if emulator:
            command += ["--ro-bind", emulator[0], "/emu", "/emu"]
        command += ["/kpz"]


def cli(*argv, data=b"", status=0):
    p = sp.run(command + list(argv), input=data, capture_output=True, timeout=30, cwd=work, env=env)
    check(p.returncode == status)
    check(not any(v in p.stderr for v in (pw, secret, db.encode())))
    return p.stdout


def tty():
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


class Session:
    def __init__(self, *argv, interactive=True):
        self.argv = (("tui",) if interactive else ()) + argv

    def __enter__(self):
        self.master, self.slave = pty.openpty()
        self.attrs = termios.tcgetattr(self.slave)
        self.resize(110, 28)
        self.p = sp.Popen(command + list(self.argv), stdin=self.slave, stdout=self.slave,
                          stderr=self.slave, preexec_fn=tty, cwd=work, env=env)
        return self

    def __exit__(self, *exc):
        if self.p.poll() is None:
            os.killpg(self.p.pid, signal.SIGKILL)
            self.p.wait()
        os.close(self.master)
        os.close(self.slave)

    def resize(self, w, h):
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack("HHHH", h, w, 0, 0))

    def wait(self, marker, keys=b"", reveal=False, timeout=15):
        if keys:
            os.write(self.master, keys)
        data = bytearray()
        until = time.monotonic() + timeout
        while marker not in data:
            if time.monotonic() >= until:
                raise TimeoutError()
            if select.select([self.master], [], [], 0.1)[0]:
                data.extend(os.read(self.master, 65536))
            elif self.p.poll() is not None:
                raise ChildProcessError(self.p.returncode)
        check(pw not in data and b"wrong-pass" not in data and b"private-test" not in data)
        check(b"\x1b]52" not in data and b"\x07" not in data)
        if not reveal:
            check(secret not in data)
        return data

    def unlock(self, password=pw):
        self.wait(b"Enter Unlock")
        self.wait(b"Unlocked", password + b"\r")

    def quit(self, keys=b"\x03", status=0):
        self.wait(leave, keys)
        check(self.p.wait(timeout=15) == status)
        check(termios.tcgetattr(self.slave) == self.attrs)


def test_cli():
    check(b"tui" in cli("--help"))
    with Session("verify", db, interactive=False) as s:
        s.wait(b"Password:")
        s.wait(b"ok", pw+b"\r")
        check(s.p.wait(timeout=10) == 0)
        check(termios.tcgetattr(s.slave) == s.attrs)
    with Session("verify", db, interactive=False) as s:
        s.wait(b"Password:")
        os.write(s.master,b"\x03")
        check(s.p.wait(timeout=10) != 0)
        check(termios.tcgetattr(s.slave) == s.attrs)
    with Session("create", "created.kdbx", "--kdf", "aes:100", interactive=False) as s:
        s.wait(b"New password:")
        s.wait(b"Repeat:", pw+b"\r")
        os.write(s.master,pw+b"\r")
        check(s.p.wait(timeout=15) == 0)
        check(termios.tcgetattr(s.slave) == s.attrs)
    cli("verify", "created.kdbx", "--password-stdin", data=pw+b"\n")
    # A piped edit script must stay separate from the controlling terminal.
    master, slave = pty.openpty()
    attrs = termios.tcgetattr(slave)
    def pipe_tty():
        os.setsid()
        fcntl.ioctl(2, termios.TIOCSCTTY, 0)
    try:
        with sp.Popen(command+["edit","created.kdbx"], stdin=sp.PIPE, stdout=sp.PIPE,
                      stderr=slave, preexec_fn=pipe_tty, cwd=work, env=env) as proc:
            try:
                check(select.select([master], [], [], 10)[0])
                check(b"Password:" in os.read(master,65536))
                check(not termios.tcgetattr(slave)[3] & termios.ECHO)
                os.write(master,pw+b"\r")
                out,_ = proc.communicate(b"add-entry\t/\tSeparateInput\n", timeout=15)
                check(proc.returncode==0 and b"entry" in out and pw not in out)
                check(termios.tcgetattr(slave) == attrs)
            finally:
                if proc.poll() is None:
                    os.killpg(proc.pid,signal.SIGKILL)
    finally:
        os.close(master)
        os.close(slave)
    check(b"SeparateInput" in cli("ls","created.kdbx","--password-stdin",data=pw+b"\n"))
    cli(status=1)
    cli("tui", db, status=1)
    cli("tui", "--password-stdin", status=1)
    cli("ls", db, "--hwkey-fake", status=1)
    cli("verify", db, "--password-stdin", data=b"wrong-pass\n", status=2)
    check(b"ok" in cli("verify", db, "--password-stdin", data=pw+b"\n"))
    check(secret not in cli("ls", db, "--password-stdin", data=pw+b"\n"))


def test_reader():
    with Session(db) as s:
        s.wait(b"Enter Unlock")
        s.wait(b"Cannot unlock", b"wrong-pass\r")
        s.wait(b"Unlocked", pw+b"\r")
        s.wait(b"Shortcuts", b"?")
        s.wait(b"Search", b" ")
        s.resize(20, 6)
        s.wait(b"Resize to")
        s.resize(45, 16)
        s.wait(b"ENTRIES")
        s.wait(b"No entries", b"/zzz")
        s.wait(b"test entry", b"\x15jdoe\r")
        s.wait(b"GROUPS", b"\t")
        s.wait(b"ENTRIES", b"\t")
        s.wait(secret, b"p", reveal=True)
        s.wait(b"Locked", b"\x0c")
        s.quit()
    check((work / db).read_bytes() == (work / fast).read_bytes())


def test_editor():
    with Session(db) as s:
        s.unlock()
        s.wait(b"Edit entry", b"e")
        s.wait(b"Input rejected", paste+b"bad\x07"+end)
        s.wait(b"Discard unsaved", b"abc\x1b")
        s.wait(b"ENTRIES", b"y")
        title = "Café 東京".encode()
        s.wait(title, b"n"+paste+title+end)
        s.wait(b"Saved and verified", b"\tme\t\tprivate-test\x13")
        result = cli("ls", db, "--password-stdin", data=pw+b"\n")
        check(title in result and b"private-test" not in result)
        backups = list(work.glob("state/**/kpz-backup-*.bak"))
        check(len(backups) == 2 and any(b.read_bytes() == (work / fast).read_bytes() for b in backups))
        check(all(b.stat().st_mode & 0o077 == 0 for b in backups))
        s.wait(b"Encrypted draft kept", b"nDraftEntry\x0c")
        s.wait(b"Copies", b"\x12")
        s.wait(b"Supply original", b"\r")
        s.wait(b"DraftEntry", pw+b"\r")
        s.wait(b"Read only. Use x", b"e")
        s.wait(b"Cannot restore", b"xsample.kdbx\r")
        s.wait(b"Recovered to a new file", b"\x15restored.kdbx\r")
        s.quit(b"q")
    check(b"DraftEntry" in cli("ls", "restored.kdbx", "--password-stdin", data=pw+b"\n"))
    check(b"DraftEntry" not in cli("ls", db, "--password-stdin", data=pw+b"\n"))


def test_legacy_and_key():
    with Session(both, "--key-file", raw) as s:
        s.unlock(b"fixturepass")
        s.quit(b"q")
    with Session(legacy, "--key-file", key) as s:
        s.unlock(b"")
        s.wait(b"Save and upgrade", b"nConverted\x13")
        s.wait(b"New entry", b"n")
        check((work / legacy).read_bytes() == (fixtures / legacy).read_bytes())
        s.wait(b"Saved and verified", b"\x13y")
        s.quit()
    check(b"KDBX 4.1" in cli("info", legacy))
    cli("verify", legacy, "--key-file", key, "--no-password")


def test_merge():
    with Session(db) as s:
        s.unlock()
        s.wait(b"New entry", b"n")
        cli("edit", db, "--password-stdin", data=pw+b"\nadd-entry\t/\tOther\n")
        s.wait(b"Merged outside changes", b"Local\x13")
        s.wait(b"Delete selected", b"d")
        s.resize(20, 6)
        s.wait(b"Resize to")
        os.write(s.master,b"y")
        time.sleep(0.15)
        s.resize(110, 28)
        s.wait(b"Delete selected")
        s.wait(b"ENTRIES", b"n")
        s.quit()
    listing = cli("ls", db, "--password-stdin", data=pw+b"\n")
    check(b"Local" in listing and b"Other" in listing)
    original = (work / db).read_bytes()
    with Session(db) as s:
        s.unlock()
        (work / db).chmod(0o400)
        s.wait(b"Save not confirmed", b"nPending\x13")
        s.quit(status=5)
        (work / db).chmod(0o600)
    check((work / db).read_bytes() == original)


def test_events():
    with Session(otp) as s:
        s.wait(b"Enter Unlock")
        s.wait(b"Locked", b"test\r\x0c")
        time.sleep(0.6)
        s.quit()
    with Session(otp) as s:
        s.unlock(b"test")
        s.wait(b"refresh in", b"\tj\rt")
        s.quit()
    if not args.minimal:
        with Session(db) as s:
            s.unlock()
            s.wait(leave, b"\x1a")
            time.sleep(0.2)
            check(termios.tcgetattr(s.slave) == s.attrs)
            os.kill(s.p.pid, signal.SIGCONT)
            s.wait(b"Locked")
            os.kill(s.p.pid, signal.SIGTERM)
            s.quit(b"")


def test_edit_fields():
    with Session(db) as s:
        s.unlock()
        s.wait(b"New group", b"g")
        s.wait(b"Saved and verified", b"ExampleGroup\x13")
        s.wait(b"ExampleGroup", b"\t\x1b[F")
        s.wait(b"Rename group", b"r")
        s.wait(b"Saved and verified", b"\x15Renamed\x13")
        s.wait(b"New entry", b"n")
        s.wait(b"Saved and verified", b"Temporary\t\t\tprivate-test\tLine1\nLine2\x13")
        s.wait(b"Edit entry", b"e")
        s.wait(b"Saved and verified", b"\tUser\x13")
        def read():
            return cli("show", db, "Temporary", "--reveal", "--password-stdin", data=pw+b"\n")
        output = read()
        check(b"private-test" in output and b"Line1\n\t\tLine2" in output and b"User" in output)
        s.wait(b"remove value", b"e\t\t\t\x04")
        s.wait(b"Saved and verified", b"\x13")
        check(b"private-test" not in read())
        s.wait(b"Delete selected", b"d")
        s.wait(b"Saved and verified", b"y")
        s.quit()
    check(b"Temporary" not in cli("ls", db, "--password-stdin", data=pw+b"\n"))


def test_storage():
    original = (work / db).read_bytes()
    state = work / "state/keepasszero/recovery"
    change = pw+b"\nadd-entry\t/\tOtherData\n"
    with Session(db) as s:
        s.unlock()
        state.chmod(0o755)
        cli("edit", db, "--password-stdin", data=change, status=5)
        s.wait(b"Could not save", b"nunsaved\x13")
        s.wait(b"Could not keep", b"\x0c")
        s.quit(status=5)
        state.chmod(0o700)
    check((work / db).read_bytes() == original)
    folders = [p for p in state.iterdir() if p.is_dir()]
    for path in folders:
        handle = os.open(path, os.O_RDONLY)
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
            # All vaults sharing this private state use per-path directory locks.
            if len(list(path.glob("kpz-backup-*.bak"))) >= 3:
                cli("edit", db, "--password-stdin", data=change, status=5)
                with Session(db) as s:
                    s.wait(b"Enter Unlock")
                    s.wait(b"Automatic sync paused", pw+b"\r")
                    s.wait(b"Save not confirmed", b"nAnother\x13")
                    s.quit(status=5)
                break
        finally:
            os.close(handle)
    else:
        raise AssertionError()
    check((work / db).read_bytes() == original)
    for i in range(11):
        cli("edit", db, "--password-stdin", data=pw+b"\nadd-entry\t/\tCopy%d\n" % i)
    check(len(list(path.glob("kpz-backup-*.bak"))) == 10)
    cli("verify", db, "--password-stdin", data=pw+b"\n")
    for item in path.glob("*.bak"):
        check(b"private-test" not in item.read_bytes())
        cli("verify", str(item.relative_to(work)), "--password-stdin", data=pw+b"\n")


def test_sync():
    # Build independent revisions from the same synthetic baseline. Delivery
    # uses replacement, not a local writer sharing the monitored checkpoint.
    primary = work / "sync.kdbx"
    sibling = work / "sync-DESKTOP-X1.kdbx"
    shutil.copyfile(work / fast, primary)

    def branch(title):
        scratch = work / (title + ".kdbx")
        shutil.copyfile(work / fast, scratch)
        cli("edit", scratch.name, "--password-stdin",
            data=pw+b"\nadd-entry\t/\t"+title.encode()+b"\n")
        return scratch

    def includes(*titles):
        out = cli("ls", primary.name, "--password-stdin", data=pw+b"\n")
        check(all(out.count(t.encode()) == 1 for t in titles))

    remote = branch("FirstRemote")
    incoming = remote.read_bytes()
    with Session(primary.name) as s:
        s.unlock()
        s.wait(b"Saved and verified", b"nLocalEntry\x13")
        local = primary.read_bytes()
        remote.replace(primary)
        s.wait(b"Merged changes from disk")
        includes("LocalEntry", "FirstRemote")
        backups = list(work.glob("state/**/kpz-backup-*.bak"))
        check(all(any(f.read_bytes() == prior for f in backups) for prior in (incoming, local)))
        branch("FromSibling").replace(sibling)
        original = sibling.read_bytes()
        s.wait(b"Merged conflict copies")
        includes("LocalEntry", "FirstRemote", "FromSibling")
        check(sibling.read_bytes() == original)
        s.wait(b"Locked", b"\x0c")
        branch("WhileLocked").replace(primary)
        s.wait(b"Merged changes from disk", pw+b"\r")
        includes("LocalEntry", "FirstRemote", "FromSibling", "WhileLocked")
        s.quit(b"q")
    branch("WhileClosed").replace(primary)
    branch("ExtraCopy").replace(sibling)
    with Session(primary.name) as s:
        s.wait(b"Enter Unlock")
        s.wait(b"Merged conflict copies", pw+b"\r")
        s.quit(b"q")
    includes("LocalEntry", "FirstRemote", "FromSibling", "WhileLocked", "WhileClosed", "ExtraCopy")
    merged = primary.read_bytes()
    with Session(primary.name) as s:
        s.unlock()
        check(primary.read_bytes() == merged)
        # A same-password database with another root must never be imported.
        unrelated = work / "sync-PC3.kdbx"
        cli("create", unrelated.name, "--password-stdin", "--kdf", "aes:100", data=pw+b"\n")
        s.wait(b"could not be merged")
        check(primary.read_bytes() == merged)
        unrelated.replace(primary)
        replacement = primary.read_bytes()
        s.wait(b"Cannot reconcile")
        check(primary.read_bytes() == replacement)
        s.quit()
    # Noninteractive reads leave disk untouched. A mutating command
    # reconciles the previous checkpoint and another compatible sibling.
    scripted = branch("ScriptLocal")
    branch("ScriptRemote").replace(scripted)
    branch("ScriptCopy").replace(work / "ScriptLocal-PC4.kdbx")
    before = scripted.read_bytes()
    cli("verify", scripted.name, "--password-stdin", data=pw+b"\n")
    check(scripted.read_bytes() == before)
    cli("edit", scripted.name, "--password-stdin", data=pw+b"\nadd-entry\t/\tScriptEdit\n")
    out = cli("ls", scripted.name, "--password-stdin", data=pw+b"\n")
    check(all(name in out for name in (b"ScriptEdit", b"ScriptLocal", b"ScriptRemote", b"ScriptCopy")))


def test_deadlines():
    with Session(fast) as s:
        s.unlock()
        s.wait(secret, b"p", reveal=True)
        time.sleep(11)
        data = bytearray()
        while select.select([s.master], [], [], 0.1)[0]:
            data.extend(os.read(s.master, 65536))
        frame = data.split(b"\x1b[2J")[-1]
        check(secret not in frame and b"DETAILS" in frame)
        s.wait(b"Locked after inactivity", timeout=305)
        s.quit()


with tempfile.TemporaryDirectory() as folder:
    try:
        configure(folder)
        for test in (test_cli, test_reader, test_editor, test_legacy_and_key, test_merge, test_events,
                     test_edit_fields, test_storage, test_sync):
            test()
            print(test.__name__, "passed", flush=True)
        if args.idle:
            test_deadlines()
            print("test_deadlines passed")
    except Exception as error:
        print(type(error).__name__, "at lines", [f.lineno for f in traceback.extract_tb(error.__traceback__)])
        raise SystemExit(1) from None
