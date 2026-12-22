"""Passes one database between an Android device, kpz and KeePassXC, each editing it in turn.

    ~/venv/bin/python tools/android-relay.py <serial>

Also plays a cloud app that puts an old version back after the phone saved. Needs the debug
test package of :core (see tools/android-test.sh), target/debug/kpz and keepassxc-cli.
"""
import os
import re
import subprocess as sp
import sys
import tempfile
import time
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PASSWORD = "demopass"
PACKAGE = "app.keepasszero.core.test"
KPZ = ROOT / "target/debug/kpz"
APK = ROOT / "target/android/core/outputs/apk/androidTest/debug/core-debug-androidTest.apk"
sdk = os.environ.get("ANDROID_HOME") or re.search(
    r"^sdk\.dir=(.*)$", (ROOT / "android/local.properties").read_text(), re.M)[1]
adb = [f"{sdk}/platform-tools/adb", "-s", sys.argv[1]]


def run(*command, stdin=b""):
    done = sp.run([str(c) for c in command], input=stdin, stdout=sp.PIPE, stderr=sp.STDOUT)
    if done.returncode:
        sys.exit(f"{Path(str(command[0])).name} failed: {done.stdout.decode(errors='replace')[-1500:]}")
    return done.stdout


def push(data):
    run(*adb, "shell", f"run-as {PACKAGE} sh -c 'mkdir -p files && cat > files/relay.kdbx'", stdin=data)


def pull():
    return run(*adb, "exec-out", f"run-as {PACKAGE} cat files/relay.kdbx")


def phone(round_, data, expected):
    push(data)
    out = run(*adb, "shell", "am", "instrument", "-w", "-e", "class", "app.keepasszero.core.RelayTest",
              "-e", "relay", round_, "-e", "expected", ",".join(sorted(expected)),
              f"{PACKAGE}/androidx.test.runner.AndroidJUnitRunner").decode()
    if "OK (1 test)" not in out:
        sys.exit(f"phone round {round_} failed:\n{out}")
    expected.add(f"Android-{round_}")
    return pull()


with tempfile.TemporaryDirectory() as folder:
    file = Path(folder, "relay.kdbx")

    def kpz(data, script, command="edit"):
        if data is not None:
            file.write_bytes(data)
        run(KPZ, command, file, "--password-stdin", *(["--script"] if command == "create" else []),
            stdin=f"{PASSWORD}\n{script}".encode())
        run(KPZ, "verify", file, "--password-stdin", stdin=f"{PASSWORD}\n".encode())
        return file.read_bytes()

    def keepassxc(data, *command, more=""):
        file.write_bytes(data)
        run("keepassxc-cli", command[0], "-q", file, *command[1:], stdin=f"{PASSWORD}\n{more}".encode())
        time.sleep(1.1)  # KDBX keeps whole seconds
        return file.read_bytes()

    run(*adb, "install", "-r", "-t", APK)
    titles = {"Shared"}
    db = kpz(None, "add-entry\t/\tShared\nset\tShared\tNotes\tfirst\nset-protected\tShared\tPassword\tone two\n",
             "create")
    time.sleep(1.1)

    db = phone("1", db, titles)
    db = keepassxc(db, "add", "-u", "xc", "-p", "XC-1", more="xc pass\nxc pass\n")
    db = keepassxc(db, "edit", "-u", "renamed by xc", "Shared")
    titles.add("XC-1")
    db = kpz(db, "add-entry\t/\tDesk-1\nset\tShared\tURL\thttps://example.org\n")
    titles.add("Desk-1")
    time.sleep(1.1)
    print("phone, KeePassXC and kpz in turn: passed", flush=True)

    before = db
    time.sleep(1.1)
    phone("2", db, titles)
    # The cloud lost the phone's save, and the desktop went on from the version before it.
    db = kpz(before, "add-entry\t/\tDesk-2\nset\tShared\tDesk\tlate\n")
    titles.add("Desk-2")
    time.sleep(1.1)
    db = phone("3", db, titles)
    print("a lost save comes back and both sides' changes stay: passed", flush=True)

    # Two copies edited apart, merged by KeePassXC, as after a conflict copy.
    ours = kpz(db, "add-entry\t/\tDesk-3\n")
    time.sleep(1.1)
    theirs = phone("4", db, titles)
    titles.add("Desk-3")
    other = Path(folder, "other.kdbx")
    other.write_bytes(theirs)
    file.write_bytes(ours)
    run("keepassxc-cli", "merge", "-q", "-s", file, other, stdin=f"{PASSWORD}\n".encode())
    time.sleep(1.1)
    db = phone("5", file.read_bytes(), titles)
    print("copies merged by KeePassXC: passed", flush=True)

    file.write_bytes(db)
    run(KPZ, "verify", file, "--password-stdin", stdin=f"{PASSWORD}\n".encode())
    tree = ET.fromstring(run("keepassxc-cli", "export", "-q", "-f", "xml", file, stdin=f"{PASSWORD}\n".encode()))
    entries = {}
    for group in tree.find("Root").iter("Group"):
        for entry in group.findall("Entry"):
            fields = {s.findtext("Key"): s.findtext("Value") for s in entry.findall("String")}
            fields["files"] = [b.findtext("Key") for b in entry.findall("Binary")]
            assert fields["Title"] not in entries, "an entry is there twice"
            entries[fields["Title"]] = fields
    assert set(entries) == titles, (sorted(titles), sorted(entries))
    shared = entries["Shared"]
    wanted = {"Notes": "first", "Password": "one two", "UserName": "renamed by xc", "URL": "https://example.org",
              "Desk": "late", **{f"Android{n}": f"from the phone {n}" for n in (1, 2, 3, 4, 5)}}
    lost = {k: v for k, v in wanted.items() if shared.get(k) != v}
    print("fields of the shared entry:", "all there" if not lost else f"only in its history: {sorted(lost)}")
    for n in range(1, 6):
        assert entries[f"Android-{n}"]["Password"] == f"árvíztűrő {n}"
        assert entries[f"Android-{n}"]["files"] == ["note.txt"]
    history = {s.findtext("Value") for h in tree.iter("History") for s in h.iter("String")}
    assert all(v in history for v in lost.values()), "a value is nowhere"
    print("every entry, attachment and value is in the final file: passed")
run(*adb, "uninstall", PACKAGE)
