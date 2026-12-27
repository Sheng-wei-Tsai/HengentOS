# HengentOS

A macOS command center for developers. See what needs attention across your Mac, local projects, AI plans and subscriptions. Try the interactive browser demo in English or Traditional Chinese before connecting any tools.

**[Live demo · 線上展示](https://hengentos.vercel.app/)** · [繁體中文](docs/zh-TW.md) · [Privacy and data sources](PRIVACY.md)

![HengentOS command center showing a fictional workspace](docs/command-center.png)

## Browser history and window restore · 1.5.0

Open **Mac → Browsers** in the demo to search sample windows, expand a saved session or preview smart groups. The website cannot read or change your tabs.

On macOS, open **Mac → Browsers → Connections** and prepare the Chrome folder. Load that folder as an unpacked extension in Chrome. Keep the folder private. It contains a local pairing key. When upgrading, keep the same profile and extension ID to preserve history. Review the [setup and recovery guide](apps/chrome-tab-library/README.md) before closing windows. Other browser integrations are experimental.

## Try the demo

Fork this repository, clone your fork and open the checkout in a terminal. Use Node 22.12 or newer and pnpm 12. The browser demo uses synthetic records and requires no API key or sign-in.

```sh
pnpm install --frozen-lockfile
pnpm dev
```

Open [localhost:1420](http://localhost:1420). Try a subscription search, inspect a sample network connection or switch the interface language. Native system actions and billing links are disabled in the demo.

## Run on your Mac

Install the Xcode Command Line Tools and a current stable Rust toolchain with edition 2024 support. After the JavaScript dependencies above are installed, stop the demo server and run one of these commands.

```sh
# Desktop development with live reload
pnpm --dir apps/desktop tauri dev

# Build your own local macOS application
pnpm --dir apps/desktop tauri build --bundles app
```

The default build output is `apps/desktop/src-tauri/target/release/bundle/macos/HengentOS.app`. This is a source distribution. Local builds have no published signing or notarization guarantee.

On first launch, choose your language. All profile fields are optional. Leave paths blank for defaults or select absolute paths on your Mac. An existing HengentOS configuration is reused. Avoid overwriting a previous installation or testing against a profile you want to keep separate.

## What to explore

| Area | What it does |
| --- | --- |
| Command Center | Review priorities, project activity, developer services and machine health. |
| Mac | Inspect applications, storage, launch agents and resource usage. Preview changes on your own Mac. |
| Network | Inspect local connections and the processes that own them. |
| AI usage | Refresh supported quota windows with an optional local CodexBar installation. |
| Subscriptions | Track plans, review renewals and compare recorded payments with estimates. Open supported providers to confirm changes yourself. |
| Learning | Organize notes, courses and spaced reviews. Optional tools enable additional workflows. |

![Sample subscription directory with fictional payments and disabled actions](docs/subscriptions.png)

The demo works without third-party services. Some native cards require optional local data sources or tools and can be empty on a new Mac. LearnForge remains the internal Rust workspace and CLI name for compatibility.

## Development checks

```sh
pnpm test
pnpm build
cargo test --workspace --locked
cargo test --manifest-path apps/desktop/src-tauri/Cargo.toml --locked
python3 -B -m unittest discover -s scripts -p test_renewal_notice.py
bash scripts/privacy-test.sh
bash scripts/privacy-check.sh --tree
```

You may fork this project, run it locally and adapt it for your own use. Keep your private configuration and data outside the checkout.
