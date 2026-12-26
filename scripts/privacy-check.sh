#!/usr/bin/env bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
exec python3 - "$@" <<'PY'
import argparse, hashlib, os, pathlib, re, subprocess, sys

parser = argparse.ArgumentParser()
parser.add_argument("--tree", action="store_true", help="check tracked files only")
parser.add_argument("--generic", action="store_true", help="no local terms (CI)")
parser.add_argument("--base", default="origin/main", help="base ref for commit range")
args = parser.parse_args()

def git(*args):
    return subprocess.check_output(["git", *args])

rules = {
    "home-path": r"(?<![\w.])/(?:Users|home)/[\w.@-]+",
    "personal-email": r"[\w.+-]+@(?i:gmail|googlemail|icloud|me|mac|outlook|hotmail|live|yahoo|protonmail|proton|fastmail|qq|hey)\.[a-zA-Z.]{2,}",
    "api-key": r"(?:AIza[\w-]{35}|gh[pousr]_[\w]{30,}|github_pat_[\w]{30,}|sk-(?:proj-|ant-)?[\w-]{20,}|AKIA[A-Z0-9]{16}|xox[baprs]-[\w-]{15,}|-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----)",
}
terms = pathlib.Path(os.environ.get("HENGENTOS_PRIVATE_TERMS",
    "~/Library/Application Support/HengentOS/privacy-terms.txt")).expanduser().resolve()
if not args.generic:
    if terms == pathlib.Path.cwd() or pathlib.Path.cwd() in terms.parents:
        sys.exit("private terms must be outside the repository")
    if terms.is_file():
        values = [re.escape(line.strip()) for line in terms.read_text().splitlines()
                  if line.strip() and not line.lstrip().startswith("#")]
        if values:
            rules["private-term"] = "(?i:" + "|".join(values) + ")"
patterns = {key: re.compile(pattern) for key, pattern in rules.items()}
# Allow only the literal synthetic usernames in these redaction fixtures.
fixtures = {
    "apps/desktop/src/commandCenter.test.ts", "crates/control/tests/privacy.rs",
    *("crates/control/src/" + name + ".rs" for name in
      ["actions","ai_usage","attribution","notes","security","security_detail","services","redact"])
}
findings = set()
def check(data, path="", metadata=False):
    if b"\0" in data[:8192]:
        # Opaque media can contain printable credentials in metadata.
        data = b"\n".join(re.findall(rb"[ -~]{5,}", data))
    text = data.decode("utf-8", "replace")
    errors = set()
    for key, regex in patterns.items():
        for match in regex.finditer(text):
            # Planted key used to exercise mission-note redaction. No other key is exempt.
            if key == "api-key" and path == "crates/control/tests/privacy.rs" and match.group() == "sk-ant-" + "fake000aaaabbbbccccdddd":
                continue
            if key == "home-path":
                value = match.group().lstrip("/")
                if path in fixtures and value == "Users/fakeuser": continue
                # Explicit third-party and Shared path masking tests.
                if path == "crates/control/src/redact.rs" and value in {"Users/other","Users/Shared","home/someone"}: continue
                # Synthetic private guard reason in serialization test.
                if path == "crates/core/src/agentos.rs" and value == "Users/secret": continue
            errors.add((1 if metadata else text.count("\n",0,match.start())+1, key))
            if metadata: break
    return errors

def report(location, path, errors):
    # A filename can itself contain a secret.
    if path and check(path.encode(),metadata=True):
        path = "file-" + hashlib.sha256(path.encode()).hexdigest()[:10]
    name = pathlib.Path(path)
    if name.name in {"subscriptions.json","billing_receipts.json","renewal_delivered.json",
        "renewal_offers.json","renewal_preferences.json","settings.json","codexbar-quotas.json",
        "snapshot.json","portfolio.json","privacy-terms.txt",".env"} or name.suffix.lower() in {
        ".db",".sqlite",".sqlite3",".pem",".key",".har",".p12",".csv",".log",".pdf"
    } or name.name.startswith(".env.") or (path.startswith("config/") and not path.endswith(".example.toml")):
        findings.add((location,"[local data]",1,"private-file"))
    for line, rule in errors:
        findings.add((location, path, line, rule))

def entries(raw):
    for entry in raw.split(b"\0"):
        if not entry: continue
        fields, name = entry.split(b"\t",1)
        yield fields.split(), os.fsdecode(name)

# Worktree and staged versions, including symlink contents without following them.
cache = {}
batch = subprocess.Popen(["git","cat-file","--batch"], stdin=subprocess.PIPE,stdout=subprocess.PIPE)
def blob(oid, path):
    key = (oid, path)
    if key not in cache:
        batch.stdin.write(oid + b"\n")
        batch.stdin.flush()
        size = int(batch.stdout.readline().split()[-1])
        data = batch.stdout.read(size)
        assert batch.stdout.read(1) == b"\n"
        cache[key] = check(data, path)
    return cache[key]

for (mode,oid,stage),path in entries(git("ls-files","--stage","-z")):
    if mode not in {b"100644",b"100755"}: sys.exit("Unexpected non-regular file")
    file = pathlib.Path(path)
    errors = blob(oid,path) | check(os.fsencode(path),metadata=True)
    if file.is_symlink():
        errors |= check(os.fsencode(os.readlink(path)),path)
    elif file.is_file():
        errors |= check(file.read_bytes(),path)
    report("tree",path,errors)

commits = []
if not args.tree:
    base_exists = subprocess.run(["git","rev-parse","--quiet","--verify",args.base+"^{commit}"],
                                 stdout=subprocess.DEVNULL).returncode == 0
    commits = git("rev-list",args.base+"..HEAD" if base_exists else "HEAD").splitlines()
for rev in commits:
    sha = rev.decode()
    loc = sha[:10]
    for field, data in zip(("author","committer","message"),git("show","-s","--format=%ae%x00%ce%x00%B",sha).split(b"\0",2)):
        report(loc,field,check(data,metadata=True))
    # Walk the actual tree, even for merges. Cache results by blob and path.
    for (mode,kind,oid),path in entries(git("ls-tree","-rz",sha)):
        if kind == b"blob":
            report(loc,path,blob(oid,path) | check(os.fsencode(path),metadata=True))
batch.stdin.close()
if batch.wait(): sys.exit("cannot read Git objects")
for loc,path,line,rule in sorted(findings):
    print(f"{loc} {path}:{line} {rule}")
print(f"privacy: tree + {len(commits)} commits, {len(findings)} findings")
sys.exit(bool(findings))
PY
