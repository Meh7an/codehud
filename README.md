# CodeHUD

A desktop overlay and game-style HUD for Claude Code. It shows the state of every running
Claude Code chat (running, needs an answer, done) and lets you answer from a game controller
or the keyboard, over work apps and inside games.

CodeHUD is in early development. There is nothing to install yet.

## Building

The Rust version is pinned in `rust-toolchain.toml`; rustup installs it on first use.

```sh
cargo build
cargo test
cargo fmt --check
cargo lint
```

`cargo lint` runs clippy on the whole workspace with warnings as errors.

## Workspace

| Folder | Package | Kind |
|---|---|---|
| `shared/` | `codehud-shared` | Types and protocols shared by the app and the hook |
| `core/` | `codehud-core` | Sessions, answers, input and game policy, with no UI or platform code |
| `theme/` | `codehud-theme` | Design values as Rust constants, generated from `design/` |
| `app/` | `codehud` | The desktop app (binary `codehud`) |
| `hook/` | `codehud-hook` | The Claude Code hook binary (binary `codehud-hook`) |

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
