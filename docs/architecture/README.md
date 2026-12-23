# Architecture

The plugin turns Sonoff and other eWeLink devices on the local network into ordinary Reeve devices. Supported devices are
in the [README](../../README.md#supported-devices), configuration and health in [Operations](../operations/README.md).

## Structure

The plugin is a native program written in Rust with the
[`reeve-plugin`](https://github.com/reeve-iot/reeve-sdk) crate. Its artifact holds one executable for `linux-x64` and
one for `linux-arm64`, and Reeve runs it in a process of its own. The Cargo workspace has three packages:

| Package | Role |
|---|---|
| `plugin` | the executable `sonoff`: configuration, device descriptions and states, commands, health |
| `lan` | the eWeLink LAN protocol: discovery, encryption, requests, and the state of each device. It knows nothing about Reeve |
| `simulator` | a device for the tests, also a program to try the plugin without hardware. It has its own implementation of the protocol, so that a misreading in one of the two shows as a failed test |

Reeve starts the program with the configuration of an instance. The program finds the devices, describes them to Reeve in
the canonical device model, reports their state and availability, and carries out commands. It links the host's library
`libreeve.so.1`, which Reeve puts beside the program and which the artifact does not contain.

## Connection model

Every replica of an instance listens and polls on its own; there is no lease. A request to a device is a single HTTP
call with no session, and two replicas that report the same state do no harm.

One thread listens for announcements, and one thread per device polls it. The plugin asks for announcements after 1, 2,
4 seconds and so on, then once a minute. A device that has announced itself since the last poll is not polled; otherwise
it is asked every 10 seconds. At least 200 ms pass between two requests to the same device, because its firmware drops
requests that come faster.

## Protocol

A device announces the service `_ewelink._tcp.local` by mDNS. The text record carries the device id, the type, whether the
data is encrypted, a sequence number and the state in up to four parts, `data1` to `data4`. The plugin takes the state
from an announcement whose sequence number differs from the last one, also when it is lower, since a device starts
again after a power cut.

A command is `POST http://<address>:8081/zeroconf/<command>` with a JSON body. In LAN mode `data` is encrypted with
AES-128-CBC. The key is the MD5 digest of the device key, and a random initialisation vector goes with each message.

| Command | Used for |
|---|---|
| `switch`, `switches` | one relay, several relays |
| `dimmable`, `switch` with `brightness` | the brightness, by generation of the dimmer |
| `info` | polling in DIY mode |
| `getState`, `statistics`, `sledOnline` | polling in LAN mode; the last two make a metering device announce fresh values |

## State mapping

- The kind follows from what a device reports: a brightness makes it a light, a measured value an outlet, and anything
  else a switch. A device is described again when it reports something new.
- `diy_plug` and `plug` report four outlets for one relay, so only the first counts. `strip` has four channels,
  `multifun_switch` two. The configured number of channels wins.
- Measurements come as text in units (`"12.34"`) or as whole numbers in hundredths (`1234`), by generation. A sensor
  that is not connected reports `unavailable` and has no value.
- Each report carries the complete state. An announcement with only some of the outlets is merged into the last state.

## Failure handling

| Event | Behaviour |
|---|---|
| No connection, three polls in a row | device offline, Degraded; online again with the next announcement or answer |
| A message that the key does not open, or error 400, 401 or 404 | the last state stays, Degraded with the reason until a message can be read again |
| The device answers but never tells its state | Degraded after three polls |
| Multicast cannot be opened or fails | tried again after 1 second, up to once a minute; Degraded when a device relies on it |
| A command fails | the caller gets the reason; the command is not repeated |

## Rules for contributors

- The library and the simulator share no code that interprets messages. A helper that both could use is written twice.
- `lan` knows nothing about Reeve, and `plugin` nothing about the messages on the network.
- `reeve-plugin.json` carries the `declared` section, written by hand. Its configuration fields and the names that
  `plugin/src/config.rs` reads are the same.
- `pluginTypeId` in the manifest is the name given to `plugin("sonoff")`, and `executable` is the name of the package in
  `plugin/`.
- Every message about a wrong configuration names the field and the line, and never contains a key.
- A device's id in Reeve is its eWeLink id, and stays the same from release to release.

## Testing

The tests of `lan` and `plugin` run against simulated devices on the machine's own network interface, with multicast. Each
test plays its own devices and looks only at those, because tests that run at the same time hear each other.

To try the plugin by hand, start the simulator as a program:

```bash
cargo run -p sonoff-simulator -- --kind strip
```

A line such as `power="12.50"` on its standard input changes a field. Without arguments it lists its options.
