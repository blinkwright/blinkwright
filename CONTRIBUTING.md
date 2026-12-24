# Contributing

Help with firmware, debugging, build systems, the window, documents and tests on real boards is welcome. English is used everywhere in the repository.

## Before you start

- [AGENTS.md](AGENTS.md) has the rules for code and documents, for people and AI assistants alike.
- [docs/status.md](docs/status.md) tells what was tried, what comes next, and the known problems.
- [docs/features.md](docs/features.md) lists every function with its state.
- For a large change, open an issue first, so that nobody works for nothing.

## Changes

1. Install Rust with [rustup](https://rustup.rs). The right version is chosen by `rust-toolchain.toml`.
2. Make one change per pull request. A bug gets a test that fails without the fix.
3. Run all checks:

   ```bash
   cargo xtask check
   ```

   Tests with the emulated chip are skipped without QEMU.
4. After a change of `features.toml` or `hardware.toml`, run `cargo xtask features` or `cargo xtask hardware`. Do not edit the generated pages.
5. Say in the pull request what you tested, and what you did not.

You may use AI tools. You are responsible for what you send in, and you must understand it.

## Tests on real boards

Tests on boards that are not in [docs/hardware.md](docs/hardware.md) help the most. That page explains the procedure. **The test replaces the program on the chip.** Never write that something works on a chip or probe that was not tested.

## Bugs

Tell the version, the operating system, the chip, the probe, what you did and what happened. Remove secrets, serial numbers and private code from logs. Report a security problem as described in [SECURITY.md](SECURITY.md), not in a public issue.

## Licence

Unless you say otherwise, whatever you send in for this project is under both [MIT](LICENSE-MIT) and [Apache-2.0](LICENSE-APACHE), as the Apache-2.0 licence defines it, without other conditions. Only add files of others if their licence allows it, and keep their licence text beside them.
