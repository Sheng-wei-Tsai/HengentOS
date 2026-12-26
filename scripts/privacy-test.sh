#!/usr/bin/env bash
# Exercise the scanner against a disposable repository, including removed content.
set -euo pipefail
check="$(cd "$(dirname "$0")" && pwd)/privacy-check.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp" GIT_CONFIG_NOSYSTEM=1
unset GIT_DIR GIT_INDEX_FILE GIT_WORK_TREE GIT_AUTHOR_EMAIL GIT_COMMITTER_EMAIL GIT_AUTHOR_NAME GIT_COMMITTER_NAME
export HENGENTOS_PRIVATE_TERMS="$tmp/terms"
echo "synthetic-copper-owl" > "$tmp/terms"
git init -q -b main "$tmp/repo"
cd "$tmp/repo"
git config user.name Example
git config user.email test@example.invalid
git commit -qm base --allow-empty
git update-ref refs/remotes/origin/main HEAD
"$check"
reject() {
    if "$check" > "$tmp/output"; then echo "Missed $1"; exit 1; fi
    grep -Fq "$1" "$tmp/output"
    if grep -Eq 'copper-owl|example-probe|specimen|@gmail' "$tmp/output"; then
        echo "Scanner disclosed input"; exit 1
    fi
    printf 'blocked %s\n' "$1"
}
printf '/%s/%s/file\n' Users example-probe > note
git add note
reject "tree note:1 home-path"
git commit -qm example
git rm -q note
git commit -qm cleanup
reject "note:1 home-path"
git commit -qm synthetic-copper-owl --allow-empty
reject "message:1 private-term"
mail=specimen@'gmail.com'
GIT_AUTHOR_EMAIL="$mail" git commit -qm author --allow-empty
reject "author:1 personal-email"
GIT_COMMITTER_EMAIL="$mail" git commit -qm committer --allow-empty
reject "committer:1 personal-email"
printf 'ghp_%040d\n' 1 > note
git add note
reject "tree note:1 api-key"

git restore --staged note
printf '[]' > subscriptions.json
git add -f subscriptions.json
reject "private-file"
