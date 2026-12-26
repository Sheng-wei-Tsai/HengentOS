"""Deliver due HengentOS reminders locally, once per reminder key."""
import datetime as dt
import fcntl
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path.home() / "Library/Application Support/HengentOS"
STATE = ROOT / "renewal_delivered.json"
CHECK = ROOT / "bin/hengentos-renewal-check"

# Pass values as argv, never insert receipt or provider text into AppleScript.
SCRIPT = """on run args
display notification (item 2 of args) with title (item 1 of args)
end run"""


def deliver(row):
    subprocess.run(
        ["/usr/bin/osascript", "-e", SCRIPT, "--", row["title"], row["body"]],
        check=True, timeout=15, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )


def persist(state, sent):
    with tempfile.NamedTemporaryFile(mode="w", dir=state.parent, delete=False) as out:
        json.dump(sent, out)
    os.replace(out.name, state)


def dispatch(rows, now, state, send):
    if not 9 <= now.hour < 21:
        return
    sent = json.loads(state.read_text()) if state.exists() else {}
    cutoff = (now.date() - dt.timedelta(days=400)).isoformat()
    sent = {key: value for key, value in sent.items() if value >= cutoff}
    failed = False
    for row in rows:
        key = row["key"]
        if not key or key in sent:
            continue
        try:
            send(row)
        except (OSError, subprocess.SubprocessError):
            failed = True
            continue
        sent[key] = now.date().isoformat()
        persist(state, sent)
    if failed:
        raise SystemExit(1)


def main():
    os.umask(0o077)
    if not 9 <= dt.datetime.now().hour < 21:
        return
    with (ROOT / ".renewal.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        data = subprocess.check_output([CHECK], timeout=30)
        dispatch(json.loads(data), dt.datetime.now(), STATE, deliver)


if __name__ == "__main__":
    main()
