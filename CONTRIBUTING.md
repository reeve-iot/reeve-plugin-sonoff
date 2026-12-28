# Contributing

## Building

You need Rust with `rustup`. The toolchain is pinned in `rust-toolchain.toml` and installs itself.

```bash
cargo build
```

The crates come from crates.io. No credentials are needed.

The workspace has three packages: `plugin/` is the program, `lan/` the protocol of the devices, and `simulator/` a
device for the tests. See [Architecture](docs/architecture/README.md#structure).

### Packing

`reeve-plugindev`, the tool of the Reeve SDK, packs the plugin. It is a .NET tool and needs the .NET 11 SDK:

```bash
dotnet tool install --global Reeve.PluginDev --version 1.14.1
```

```bash
cargo build --release
mkdir -p build/linux-x64
cp target/release/sonoff build/linux-x64/
reeve-plugindev pack --build linux-x64=build/linux-x64 --manifest reeve-plugin.json \
    --out pack-out --version 1.0.0 --unsigned
```

## Testing

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

The tests run against simulated devices on the local network, so multicast must work on the machine. They need no
device and no Reeve backend.

## Things to keep in step

- The `reeve-plugin` crate in `Cargo.toml` and `minSdkVersion` in `reeve-plugin.json` name the same SDK version.
- The `declared` section of `reeve-plugin.json` is written by hand. Its configuration fields match what
  `plugin/src/config.rs` reads.
- `PLUGINDEV_VERSION` in both workflows is the version of the tool that packs the plugin. It is at least the SDK
  version of the plugin.
- The library and the simulator each implement the protocol. A change to it is made twice, never shared.
- `executable` in `reeve-plugin.json` is the name of the package in `plugin/`.

## Third-party code

[SonoffLAN](https://github.com/AlexxIT/SonoffLAN), [sonoff-mqtt](https://github.com/tnxqso/sonoff-mqtt) and
pysonofflanr3 are read for the behaviour of devices, and no code is copied from them. The protocol is written from
scratch, from the public documents of Sonoff and eWeLink.

## Pull requests

Open pull requests against `main`. The CI workflow (`.github/workflows/ci.yml`) checks every pull request and every
push to `main`: it tests and builds the program on an x86-64 and an arm64 runner, then packs the plugin without a
signature. A change to documentation, `renovate.json` or `.coderabbit.yaml` alone starts no run. Add a CHANGELOG entry
for user-visible changes.

CodeRabbit reviews a pull request once, when it is opened. Comment `@coderabbitai review` to review the commits since
then. Its settings live in `.coderabbit.yaml`.

SonarCloud analyses the code and its test coverage when the repository has the secret `SONAR_TOKEN`. Without it the job is
green too, and a notice in the run says that nothing was analysed. With it the job uploads the source to SonarCloud. The
project is described in `sonar-project.properties`.

Renovate keeps the crates and the GitHub Actions up to date. The Reeve SDK, the Rust toolchain in
`rust-toolchain.toml`, and the versions of `cargo-about`, `cargo-llvm-cov`, `Reeve.PluginDev` and oras in the workflows
are moved by hand.

## Releasing

1. Move the changes under a new version heading in `CHANGELOG.md`.
2. Merge to `main`, then push the tag `vX.Y.Z`, or `vX.Y.Z-rc.N` for a prerelease. The tag sets the version of the
   plugin.

The Release workflow (`.github/workflows/release.yml`) runs CI and packs the two programs that CI tested, so a release
never contains a build that was not tested. It signs them with the `REEVE_PLUGIN_SIGNING_KEY` secret of the GitHub
Environment `release` under the `reeve` signer label. The secret must hold the Reeve publisher key; the workflow
checks its public half. It then pushes the plugin to `ghcr.io/reeve-iot/reeve-plugin-sonoff:X.Y.Z` and creates the
GitHub Release with that version's `CHANGELOG.md` section as its notes. A version that is already on ghcr is not
pushed again, so do not move a published tag; to correct a bad release, publish the next version.

After the first release a maintainer makes the package public in the organisation's package settings and runs the last
job again.

The signing key is an environment secret only, with no repository-level copy. A maintainer creates the `release`
environment once, with the secret and a deployment rule that admits only release tags (`v*`), as a tag rule rather
than a branch rule, so no other workflow or branch can read the key.
