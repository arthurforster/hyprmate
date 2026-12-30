# Contributing

Bug reports and small, focused pull requests are welcome. For larger changes please open an issue first.

| Folder | Content |
|---|---|
| `plugin/` | the Hyprland plugin, C++ |
| `driver/` | the program `hyprmate`: MCP server, viewer, recorder, command line, Rust |
| `tests/` | end-to-end tests in a real Hyprland session, Python |
| `docs/` | [protocol](docs/protocol.md) between plugin and driver, [testing](docs/testing.md), translations of the README in `i18n/` |
| `packaging/` | Arch package |

## Build

On Arch Linux: `sudo pacman -S --needed base-devel git rust hyprland`, for the checks below also
`clang cargo-deny ruff`

```sh
make -C plugin                                              # plugin/build/hyprmate.so
cargo build --release --manifest-path driver/Cargo.toml     # driver/target/release/hyprmate
```

Try a plugin in a virtual machine first, not in the session you work in: a mistake crashes the whole session.

## Before a pull request

These checks also run in CI, see [ci.yml](.github/workflows/ci.yml):

```sh
make -C plugin CXXFLAGS="-O2 -Werror"
clang-format -i plugin/src/*
cd driver
cargo fmt
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo deny check
cd ..
ruff check && ruff format --check
python tests/translations.py
```

CI also runs clang-tidy, shellcheck and actionlint. The [end-to-end tests](docs/testing.md) need a real
Hyprland session, so please run them yourself when you change the plugin, and say so in the pull request.

A change to the messages between plugin and driver also belongs in [docs/protocol.md](docs/protocol.md), a
change users notice in [CHANGELOG.md](CHANGELOG.md). Your contribution is published under the
[MIT license](LICENSE).

## Releases

Every version gets its own section with the date in [CHANGELOG.md](CHANGELOG.md), and that section is the text of
the release on GitHub. Changes since the last version are collected under "Unreleased".

## Translations

English is the main language of the project: code, messages, issues and documentation. The README also
exists in other languages in `docs/i18n/`. If you change [README.md](README.md), change the translations
too where you can; `python tests/translations.py` tells you when structure, commands or links no longer
match. Corrections by native speakers are very welcome, and so are new languages: copy a file, translate
it and add it to the language bar at the top of every version.
