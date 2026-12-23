# Reeve Sonoff

A [Reeve](https://github.com/reeve-iot/reeve) plugin for Sonoff and other eWeLink switches, plugs and dimmers. It controls
them directly over your home network, without the eWeLink cloud.

Documentation and the product overview: [reeve-iot.dev](https://reeve-iot.dev).

A device keeps its original firmware and stays in the eWeLink app. Changes made at the button or in the app show up in
Reeve as well. The plugin talks to a device in one of two modes:

| Mode | What you need | What it means for the device |
|---|---|---|
| LAN mode | the device key, see [device keys](docs/operations/README.md#device-keys) | It stays paired with the eWeLink app, and encrypts its messages with the key |
| DIY mode | nothing | It leaves the eWeLink app and answers anyone on the network, without encryption |

## Supported devices

A device is recognised by the type it announces on the network. Which model announces which type is taken from public
descriptions of the protocol, and models with other firmware can differ. The plugin is tested against a simulator that
speaks the protocol, not against every model.

| Devices | Type on the network | In Reeve |
|---|---|---|
| BASICR3, RFR3, MINIR2, MINIR3 in DIY mode | `diy_plug` | switch |
| S40, S60, POWR316D, POWR320D, MINI-1GSP, MINI-DIM and other recent models | `plug` | switch; outlet when it measures; light when it dims |
| POW R2, POWR3 | `enhanced_plug` | outlet with power, voltage and current |
| TH10, TH16, THR316D, THR320D | `th_plug` | switch, and a sensor with temperature and humidity |
| 4CHPROR3 and other devices with several relays | `strip` | switch with up to four channels |
| DUALR3 with two relays | `multifun_switch` | outlet with two channels and the power of each |
| Micro USB switch adapter | `switch_radar` | switch |
| D1 dimmer | `diylight`, `light` | light with brightness |
| B02, B05 bulbs | `diy_light` | light when it reports a brightness, otherwise switch; no colour |

Not supported: the RF Bridge (`rf`), the iFan (`fan_light`), the SPM meter (`meter`), curtain motors, which includes a
DUALR3 set to motor mode, battery devices, and Zigbee devices behind a Sonoff bridge. Users of other software report
that the S61 and the BASIC-1GSP do not answer commands over the local network.

## Requirements

- A Reeve host with Reeve SDK 1.14.0 support, on x86-64 or arm64.
- The devices and Reeve on the same network. When multicast does not reach Reeve, as behind a VLAN or in Kubernetes, the
  plugin needs the address of each device and finds no new ones; see
  [what is lost](docs/operations/README.md#when-announcements-do-not-reach-reeve).
- For LAN mode, up-to-date firmware, and *LAN control* turned on in the device's settings in the eWeLink app where the
  app has that switch.

## Installation

Install **Sonoff** from the plugin marketplace in Reeve, then add an instance under Integrations. One instance serves all
devices. To add the repository by hand, use the OCI reference `ghcr.io/reeve-iot/reeve-plugin-sonoff`.

Devices in DIY mode need no configuration: they appear within a minute.

A device in LAN mode needs its key. Add the instance without any configuration first. Its health then lists the ids of
the encrypted devices it hears, and each of them needs a line in the field **Device keys**. How to get a key is described
under [device keys](docs/operations/README.md#device-keys).

## Trying it without a device

With Rust installed through `rustup`:

```bash
cargo run -p sonoff-simulator -- --kind strip
```

This plays a device in DIY mode with four relays, which an instance of the plugin on the same network finds by itself.

## Documentation

- [Operations](docs/operations/README.md): device keys, configuration, networks without multicast, health, upgrades.
- [FAQ](docs/faq.md): known problems and common questions.
- [Architecture](docs/architecture/README.md): how the plugin and the protocol work.
- [Contributing](CONTRIBUTING.md): building, testing and releasing.

## Licence

MIT, see [LICENSE](LICENSE). The released artifact carries the notices of the third-party packages it contains, see
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
