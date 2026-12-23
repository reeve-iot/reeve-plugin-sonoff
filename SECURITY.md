# Security policy

## Reporting a vulnerability

Report privately through GitHub private vulnerability reporting: use **Report a vulnerability** on this repository's
**Security** tab. Do not open a public issue or pull request for a vulnerability.

Include the affected version, the steps to reproduce the problem, and what an attacker gains. A problem in Reeve
itself belongs in the [Reeve repository](https://github.com/reeve-iot/reeve/security).

## Supported versions

Security fixes go into the newest release.

## What the plugin trusts

- A device in DIY mode accepts commands from anyone on its network, without encryption. Use it only on a network you
  trust.
- In LAN mode the messages are encrypted with the device key, as the firmware defines it: AES-128-CBC with an MD5
  digest of the key and no authentication. The key protects against a casual listener, not against a determined
  attacker on the same network.
- The device keys are a secret field, which Reeve stores encrypted. The plugin never writes a key to the log or into a
  message.
- An announcement on the network is not authenticated. The plugin sends its requests only to the address an
  announcement came from, never to the plugin's own machine by its loopback address, and never to an address named
  inside the announcement. A sender that forges its address can still point the plugin at another machine, but without
  the key it can neither read nor send a command to a device in LAN mode. A configured address is always used in place
  of the announced one.
- Anyone on the network can announce a device in DIY mode, which then appears in Reeve. The plugin takes in at most 64
  devices that are not configured.
