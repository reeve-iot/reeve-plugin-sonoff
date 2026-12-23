# CLAUDE.md

This file guides Claude Code and contributors working in this repository. [README.md](README.md) introduces the plugin,
[CONTRIBUTING.md](CONTRIBUTING.md) covers building, testing, pull requests and releases, and
[docs/README.md](docs/README.md) indexes the documentation.

## What this repository is

The Sonoff plugin for Reeve, a native program in Rust that controls Sonoff and other eWeLink devices over the local
network. It is built and released independently of the platform ([reeve-iot/reeve](https://github.com/reeve-iot/reeve))
as one signed OCI artifact for x86-64 and arm64. It builds against the `reeve-plugin` crate of the Reeve SDK, never the
platform source tree; a cross-repository problem is fixed by releasing the SDK or raising a minimum version.

## Build and test

```bash
cargo build
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

The tests need no device and no Reeve backend, but multicast must work on the machine.

## Rules to read before changing code

[CONTRIBUTING.md](CONTRIBUTING.md#things-to-keep-in-step) lists what has to stay in step and
[docs/architecture/README.md](docs/architecture/README.md#rules-for-contributors) holds the rules. The most important
one: the library and the simulator share no code that interprets messages, or a mistake would confirm itself in the tests.
Other software for these devices is read for behaviour only, and no code is copied from it; see
[Third-party code](CONTRIBUTING.md#third-party-code).

## Engineering principles

Refuse rare cases instead of building mechanisms for them. The code does not have to survive every misuse: whoever
sets out to break an installation will manage it, and what matters is that the damage is noticed early and named in
plain words. Before adding a fallback, recovery path, retry, second check, compatibility shim or tolerant reader, ask
how often the case really occurs. If it is extremely rare, or only hand-crafted input reaches it, detect it, refuse it
with a clear error that says what the operator can do, and document the refusal. Stopping is a valid outcome; the
system does not have to recover from everything. When the choice is between a cheap detection with a refusal and heavy
machinery or a hopeful rescue, choose the refusal.

Source code carries no comments. Do not add any, including the explanatory comments a generated change tends to carry:
names, types and tests carry the meaning, and the documentation carries what code cannot show. The exceptions are tool
and compiler directives, doc comments on the public API of published packages, and licence headers of vendored files.

When review finds a serious defect, fix its cause and every other place that relies on the same assumption, not only the
line that showed it. When a plan disagrees with the code, the code wins.

Never claim a build or a test passed without the output that shows it. If you could not run something, say so.

## Tests

A test proves behaviour, never a value: assert what the code does, not that a constant holds its literal or that a file
contains a line. Never write a test that reads source or project files and matches a pattern. No fixed sleeps and no
wall-clock assertions; wait for a signal. The tests run the plugin and the library against the simulator.

## Documentation

Update the documentation a change affects in the same pull request. Describe the system as it is now, without history.
Use no internal hostnames, private addresses, home paths or credentials, in docs or anywhere else in a diff. Do not
commit plans, task lists, notes or scratch files.

## Pull requests

Open a pull request against `main` when the branch is finished and its tests pass. Use Conventional Commits and push
follow-up commits rather than force-pushing during review. Leave the Claude Code session link out of pull request
descriptions, comments and reviews, and end a description written by Claude with:

`🤖 Generated with [Claude Code](https://claude.com/claude-code)`
