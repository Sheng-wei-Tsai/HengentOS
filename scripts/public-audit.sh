#!/usr/bin/env bash
# Run against an index populated from the candidate commit, with trusted scripts.
set -euo pipefail
scanner=${1:-scripts/privacy-check.sh}
bash "$scanner" --generic --base refs/privacy/full-history
python3 - <<'PY'
import re
import subprocess

def git(*args):
    return subprocess.check_output(["git", *args])

# Existing graphics were reviewed manually. Treat any new binary as private
# until the maintainer has checked pixels and metadata and updated the baseline.
baseline = git("rev-list", "--max-parents=0", "HEAD").splitlines()
if len(baseline) != 1:
    raise SystemExit("Unexpected history")
def files(rev):
    for entry in git("ls-tree", "-rz", rev).split(b"\0"):
        if entry:
            info, name = entry.split(b"\t", 1)
            mode, kind, oid = info.split()
            if kind != b"blob" or mode not in (b"100644", b"100755"):
                raise SystemExit("Unexpected file type")
            yield name, oid

original = dict(files(baseline[0]))
def check_contacts(data):
    data = data.replace(b"pw@" + b"greenhouse.io/x", b"")
    if re.search(rb"(?i)(?:linkedin[.]com/in/|mailto[:]|[a-z0-9._+-]+@(?!example[.]com\b)[a-z0-9-]+(?:[.][a-z-]+)*[.](?:edu|au|org|net|io|com|dev|co)\b)", data):
        raise SystemExit("Review contact details")

seen = set()
for sha in git("rev-list", "HEAD").splitlines():
    check_contacts(git("show", "-s", "--format=%B", sha))
    identity = git("show", "-s", "--format=%an%x00%ae%x00%cn%x00%ce", sha).rstrip(b"\n")
    if identity.split(b"\0") != [b"HengentOS", b"maintainer@hengentos.invalid"] * 2:
        raise SystemExit("Use the project's anonymous commit identity")
    for name, oid in files(sha):
        if original.get(name) == oid or (name, oid) in seen:
            continue
        seen.add((name, oid))
        content = git("cat-file", "blob", oid)
        if b"\0" in content or name.lower().endswith((
            b".png", b".jpg", b".jpeg", b".gif", b".svg", b".webp", b".heic",
            b".zip", b".mov", b".mp4", b".map", b".jsonl", b".sqlite-wal"
        )):
            raise SystemExit("New media or local data requires review")
        content.decode("utf-8")
        check_contacts(name + b"\n" + content)
PY
