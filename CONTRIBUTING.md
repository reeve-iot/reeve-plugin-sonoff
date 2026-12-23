# Contributing

## Building

You need Rust with `rustup`. The toolchain is pinned in `rust-toolchain.toml` and installs itself.

```bash
cargo build
```

The crates come from crates.io, and the `reeve-plugin` crate from the
[Reeve SDK repository](https://github.com/reeve-iot/reeve-sdk). No credentials are needed.

The workspace has three packages: `plugin/` is the program, `lan/` the protocol of the devices, and `simulator/` a device
for the tests. See [Architecture](docs/architecture/README.md#structure).

## Testing

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

The tests run against simulated devices on the local network, so multicast must work on the machine. They need no device
and no Reeve backend.

## Things to keep in step

- The `reeve-plugin` crate in `Cargo.toml` and `minSdkVersion` in `reeve-plugin.json` name the same SDK version.
- The `declared` section of `reeve-plugin.json` is written by hand. Its configuration fields match what
  `plugin/src/config.rs` reads.
- The library and the simulator each implement the protocol. A change to it is made twice, never shared.
- `executable` in `reeve-plugin.json` is the name of the package in `plugin/`.

## Third-party code

[SonoffLAN](https://github.com/AlexxIT/SonoffLAN), [sonoff-mqtt](https://github.com/tnxqso/sonoff-mqtt) and pysonofflanr3
are read for the behaviour of devices, and no code is copied from them. The protocol is written from scratch, from the
public documents of Sonoff and eWeLink.
