#!/usr/bin/env python3
"""Makes the demo database for screenshots and trials. Everything in it is invented.

    cargo build -p kpz-cli
    python3 tools/demo-db.py demo.kdbx [--count N]

The master password is "demo". --count adds N more invented logins, to try long lists.
The passwords are new at every run. The file stays out of the repository (.gitignore).
"""

import argparse
import base64
import datetime
import os
import pathlib
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
KPZ = os.environ.get("KPZ", str(ROOT / "target" / "debug" / "kpz"))
PASSWORD = "demo"
USER = "alex@example.com"

# group, title, user, address, password (None: a strong one), tags, favorite
LOGINS = [
    ("Personal", "Example Mail", USER, "https://mail.example.com/login", None, "email", True),
    ("Personal", "Photo Library", USER, "https://photos.example.com", None, "", False),
    ("Personal", "Lakeside Library", "20481632", "https://library.example.org/account", "lakeside", "", False),
    ("Personal", "City Transit", USER, "https://transit.example.net", None, "travel", False),
    ("Personal", "Museum Membership", "alex.example", "https://museum.example.org/members", None, "", False),
    ("Personal/Finance", "Northwind Bank", "7734 9921", "https://online.northwind.example", None, "money", True),
    ("Personal/Finance", "Pension Portal", "alex.example", "https://pension.example.com", None, "money", False),
    ("Personal/Finance", "Tax Office", "AX-203-771", "https://tax.example.gov/sign-in", None, "money;yearly", False),
    ("Personal/Finance", "Health Insurance", USER, "https://members.health.example", None, "", False),
    ("Personal/Shopping", "Corner Grocer", USER, "https://shop.grocer.example", "Summer2024!", "", False),
    ("Personal/Shopping", "Bookshop", USER, "https://books.example.com/signin", "Summer2024!", "", False),
    ("Personal/Shopping", "Garden Supplies", USER, "https://garden.example.net", None, "", False),
    ("Personal/Travel", "Airline Miles", "EX4471902", "https://miles.airline.example", None, "travel", False),
    ("Personal/Travel", "Hotel Rewards", USER, "https://rewards.hotel.example", None, "travel", False),
    ("Personal/Travel", "Rail Pass", USER, "https://rail.example.eu", "rail1234", "travel", False),
    ("Work", "Company Sign-In", "a.example", "https://login.work.example", None, "", True),
    ("Work", "Code Hosting", "alex-example", "https://code.example.com/login", None, "dev", True),
    ("Work", "Issue Tracker", "a.example", "https://issues.work.example", None, "dev", False),
    ("Work", "Design Board", "a.example", "https://design.work.example/boards", None, "", False),
    ("Work", "Payroll", "10024", "https://payroll.work.example", None, "money", False),
    ("Work/Servers", "Build Server", "admin", "https://build.work.example:8443", None, "dev", False),
    ("Work/Servers", "Staging Database", "app_staging", "postgres://db.staging.work.example:5432/app", None, "dev", False),
    ("Work/Servers", "Backup Storage", "backup", "https://backup.work.example", None, "dev", False),
    ("Home", "Wi-Fi Router", "admin", "http://192.0.2.1", None, "", False),
    ("Home", "Thermostat", USER, "https://climate.home.example", None, "", False),
    ("Home", "Media Server", "alex", "http://media.home.example:8096", None, "", False),
    ("Home", "Energy Provider", "5519-2207", "https://energy.example.com", None, "money", False),
]
OTP = ["Example Mail", "Northwind Bank", "Code Hosting", "Company Sign-In"]
NOTES = {
    "Example Mail": "Recovery address: the one of the other mailbox.\nRecovery codes are in the attached file.",
    "Northwind Bank": "Card PIN is a separate entry.\nBranch phone: 555 0100, weekdays 9 to 17.",
    "Wi-Fi Router": "Guest network: turned off since the last firmware update.",
}


def run(*args: str, stdin: str = "") -> str:
    done = subprocess.run([KPZ, *args], input=stdin, text=True, capture_output=True, check=False)
    if done.returncode:
        sys.exit(f"kpz {args[0]} failed: {done.stderr.strip()}")
    return done.stdout


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("file", type=pathlib.Path)
    parser.add_argument("--count", type=int, default=0)
    args = parser.parse_args()
    today = datetime.datetime.now(datetime.UTC).date()
    day = datetime.timedelta(days=1)
    lines: list[tuple[str, ...]] = [
        ("setting", "name", "Demo"),
        ("setting", "description", "Invented logins to try the app with"),
        ("setting", "default-user-name", USER),
    ]
    for group in ("Personal", "Work", "Home"):
        lines.append(("add-group", "/", group))
    for parent, name in (("Personal", "Finance"), ("Personal", "Shopping"), ("Personal", "Travel"), ("Work", "Servers")):
        lines.append(("add-group", parent, name))
    logins = LOGINS + [
        ("Personal/Shopping", f"Shop {n:04}", USER, f"https://shop{n:04}.example.com", None, "", False)
        for n in range(1, args.count + 1)
    ]
    for group, title, user, url, password, tags, favorite in logins:
        entry = f"{group}/{title}"
        lines += [
            ("add-entry", group, title),
            ("set", entry, "UserName", user),
            ("set", entry, "URL", url),
            ("set-protected", entry, "Password", password or run("generate", "--length", "20").strip()),
        ]
        if title in NOTES:
            lines.append(("set", entry, "Notes", NOTES[title]))
        if tags:
            lines.append(("tags", entry, tags))
        if favorite:
            lines.append(("favorite", entry, "yes"))
        if title in OTP:
            key = base64.b32encode(title.encode().ljust(20, b"-")[:20]).decode()
            name = title.replace(" ", "%20")
            lines.append(("set-otp", entry, f"otpauth://totp/{name}:alex?secret={key}&issuer={name}"))
    bank = "Personal/Finance/Northwind Bank"
    with tempfile.TemporaryDirectory() as folder:
        codes = pathlib.Path(folder) / "recovery-codes.txt"
        codes.write_text("".join(f"{n:02}  demo-code-{n * 7919 % 9973:04}\n" for n in range(1, 11)))
        lines += [
            ("set", bank, "Customer number", "4471-0098"),
            ("set-protected", bank, "Telephone PIN", "904417"),
            ("attach", "Personal/Example Mail", "recovery-codes.txt", str(codes)),
            ("expires", "Work/Company Sign-In", str(today + 12 * day)),
            ("expires", "Personal/Travel/Rail Pass", str(today - 20 * day)),
        ]
        script = "".join("\t".join(p.replace("\\", "\\\\").replace("\n", "\\n") for p in line) + "\n" for line in lines)
        run("create", str(args.file), "--password-stdin", "--script", stdin=f"{PASSWORD}\n{script}")
    # A second change a moment later gives one entry a history and fills the recycle bin.
    time.sleep(1.1)
    new = run("generate", "--length", "24").strip().replace("\\", "\\\\")
    later = f"set-protected\t{bank}\tPassword\t{new}\nadd-entry\tHome\tOld Doorbell\ndelete-entry\tHome/Old Doorbell\n"
    run("edit", str(args.file), "--password-stdin", stdin=f"{PASSWORD}\n{later}")


if __name__ == "__main__":
    main()
