# Operations

## Requirements

- A Reeve host with Reeve SDK 1.14.1 support, on x86-64 or arm64. Reeve refuses to install a release whose
  `minSdkVersion` is above its own SDK version.
- Access to `ghcr.io`, from which the backend pulls the plugin.
- The devices reachable from the process that runs the plugin, on TCP port 8081. To find them by itself, the plugin
  also needs their multicast; see [When announcements do not reach Reeve](#when-announcements-do-not-reach-reeve).

## Installation

Install **Sonoff** from the plugin marketplace in Reeve, then add an instance under Integrations. One instance serves
all devices.

Each release publishes the plugin as the OCI artifact `ghcr.io/reeve-iot/reeve-plugin-sonoff:<version>`, signed with
the Reeve publisher key (signer label `reeve`), which Reeve trusts out of the box. It holds the program for
`linux-x64` and `linux-arm64`, each with its third-party notices.

The plugin asks for no permissions. It opens its own connections to the devices, unencrypted HTTP on their port 8081,
and listens for their multicast announcements. Neither is subject to the host's outbound HTTP host list. It never
connects to the internet.

## Device keys

The eWeLink app does not show the key of a device. Ways to get it:

- The device itself. Put it into the pairing mode in which it opens a Wi-Fi network of its own, on most models by
  holding the button for 5 seconds twice. Join that network, `ITEAD-…` with the password `12345678`, and open
  `http://10.10.7.1/device`. The answer has the id as `deviceid` and the key as `apikey`. Then pair the device with
  the eWeLink app again.
- A tool you already use. Software that signs in to your eWeLink account, such as the SonoffLAN integration for Home
  Assistant, stores the key of each device as `devicekey`.

## DIY mode

DIY mode is available on the models in the first row of the [device table](../../README.md#supported-devices) and some
later ones. Pair the device as described above, open `http://10.10.7.1/` and enter your Wi-Fi network. Anyone on your
network can then switch the device, so use it only on a network you trust.

## Configuration

| Key | Type | Required | Default | Meaning |
|---|---|---|---|---|
| `devices` | LargeText | no | | One device per line: `id, name, address, channels`. Only the id is required. |
| `deviceKeys` | LargeText, secret | no | | One key per line: `id, key`. |

```text
1000abcdef, Kitchen light
1000abcd00, Pump, 192.0.2.20
1000abcd01, , 192.0.2.21, 2
```

- `id`: the ten characters eWeLink calls the device id.
- `name`: the first name of the device in Reeve. Without one it is `Sonoff <id>`. A name cannot contain a comma.
- `address`: an IPv4 address or a host name, with `:port` when the device does not use 8081. With an address, the
  plugin always uses it and ignores the one the device announces.
- `channels`: how many relays the device has, 1 to 4. Set it for a device with several relays that is reached by its
  address only, or for a two-gang or three-gang switch that shows four channels.

Reeve shows `deviceKeys` masked, so enter all keys again when you change the field. A wrong line makes the instance
NotConfigured with a message that names the field and the line; a message never contains a key.

## When announcements do not reach Reeve

The devices announce themselves and every change of their state by multicast (mDNS, `_ewelink._tcp`). The process that
runs the plugin must be on the devices' network to hear that: on the host network in a container, and not behind a
router, a VLAN or the pod network of Kubernetes. When it cannot, enter the `address` of every device and give the
devices fixed addresses in your router. What is lost then:

- New devices are not found, and a device that gets another address is offline until you change it.
- The plugin asks each device every 10 seconds, so a change made at the button shows up to 10 seconds late.
- Some firmware tells its state only by multicast. Such a device gets no state in Reeve and cannot be switched; the
  health says so. This affects older LAN mode firmware, not DIY mode.
- A device with several relays shows one channel until you set `channels`.

A router that repeats multicast between networks (an mDNS reflector) carries the announcements, but the plugin then
takes the router for the device. Enter the `address` of every device here as well. Changes still arrive at once.

A device in DIY mode without a line in `devices` is unknown to the plugin until it announces itself. If it is gone
when the plugin starts, the plugin cannot report it as offline. Enter its id in `devices` to have it watched from the
start.

## Devices and capabilities

The device's `sourceId` is its eWeLink id. A field is declared once the device has reported it.

| In Reeve | Fields | Commands |
|---|---|---|
| Switch | one channel per relay, numbered from 0 | each channel on and off |
| Outlet | channels, `power` (W), `voltage` (V), `current` (A), `energy` (kWh); DUALR3: `sonoff.channel1Power` and `sonoff.channel2Power` (W) | each channel on and off |
| Light | on and off, `brightness` (1–100 %) | both |
| Sensor, `<id>:sensor` | `temperature` (°C), `humidity` (%) | |

- `energy` is the consumption of the current month as the device counts it, or of the current day when it has no
  monthly value, so it starts again at zero. For a DUALR3, `power` and `current` are the sum of both channels.
- A thermostat switch that is switched from Reeve leaves its automatic mode; turn that on again in the eWeLink app.
- A device that does not answer three times in a row is offline.

## Health

| State | When |
|---|---|
| NotConfigured | a line of the configuration is wrong |
| Healthy | every known device answers; the message counts them and lists encrypted devices that have no key |
| Degraded | a device is offline, refuses the key, or has not reported a state; or multicast cannot be received although a device relies on it; or more than 64 devices that are not configured announce themselves. The message starts with how many devices are not ready and names them under each reason |

What each message means is in the [FAQ](../faq.md).

## Replicas

Every replica of the backend that runs the instance listens to the devices, polls them and can send a command. The
plugin keeps no connection, so no replica has to take over from another.

## Upgrades

Install the newer version from the marketplace. The plugin stores nothing of its own: the configuration is in Reeve,
and the devices report their state again after the start. A release that needs a newer host says so in the
[changelog](../../CHANGELOG.md); update Reeve first.
