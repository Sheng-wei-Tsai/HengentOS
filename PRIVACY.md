# Privacy and data sources

## Browser demo

The repository includes fictional examples and screenshots generated from the browser demo. The demo does not need access to a Mac profile, a mailbox or a billing account. Interface preferences such as language may be saved in browser storage.

## Browser connection

The optional extension stores saved windows, including full URLs and titles, in the browser profile. Automatic snapshots are off by default. Pairing shares normal window details with the desktop app in memory over authenticated loopback on port 43879. Keep the generated extension directory and pairing keys private. Restoring a tab visits the saved URL and cannot recover unsaved form input.

## Desktop

- HengentOS uses the current macOS home directory. Settings and plan records live under `~/Library/Application Support/HengentOS/`. The main profile is `config/learnforge.toml` within that directory. Older learning tools may use `~/Library/Application Support/LearnForge/`. Native actions can write an audit log under `~/.local/state/hengentos/`.
- An existing profile on the same Mac can be reused. A different application identifier alone does not isolate those files. For a completely separate test profile, use a different macOS user.
- Local inspection can reveal process names, network peers, project names and usage history. Avoid sharing screenshots taken from a personal workspace.
- The repository contains example configuration only. The subscription directory can read local records and an opted-in ledger. It does not ship a mailbox integration, someone else's receipts, personal scheduled tasks or provider credentials.
- Optional actions can contact external services. Examples include GitHub repository lookup, fetching learning material, cloud model calls, CodexBar provider refreshes and opening billing portals. Review enabled tools and their data policies. The example configuration disables automatic fallback to cloud inference. Use macOS Keychain or environment variables for credentials.
- Review proposed system changes before confirming. Changing a local subscription record does not change a provider contract.

## Before sharing a fork

Keep local data, environment files, logs and exports outside the repository. To install the optional Git check for this clone, run `git config --local core.hooksPath scripts` only if you have no existing Git hooks to preserve. Use `HENGENTOS_PRIVATE_TERMS` to point to a local text file outside this repository with one private term per line. Run `bash scripts/privacy-check.sh --tree` before committing. The scanner is a safeguard with limited patterns. Review images and commit metadata manually too. Never attach personal logs to a public issue.

## Publishing changes

The public repository checks Git objects on pushes and pull requests. The check reads the scanner from the default branch, inspects commit history and rejects personal author details, common contact patterns and unreviewed new media. It suppresses match details in CI logs. Maintainer releases use the local Git identity `HengentOS <maintainer@hengentos.invalid>` for both author and committer.

Run `bash scripts/public-audit.sh` after committing and before pushing. Keep the private-term check enabled on the publishing machine. GitHub Actions runs after objects reach GitHub, so it cannot prevent a sensitive branch from being uploaded. Never use real data in a branch, issue, pull request or screenshot.
