# FAQ

## Problems

### No device appears

Cause: the announcements of the devices do not reach the process that runs the plugin.

Fix: enter each device with its address. See
[When announcements do not reach Reeve](operations/README.md#when-announcements-do-not-reach-reeve).

### The device key does not open the messages of the device

The health also says `the device could not read the request (error 400)`.

Cause: the key is wrong, or the device was paired again and has a new one.

Fix: [read the key](operations/README.md#device-keys) again and enter it.

### The firmware reports its state only over multicast

Cause: the plugin reaches the device at its address, but the firmware never answers with its state, and its
announcements do not reach Reeve.

Fix: update the firmware in the eWeLink app, let multicast reach Reeve, or use
[DIY mode](operations/README.md#diy-mode).

### The device does not encrypt its messages although a device key is configured

Cause: the device is in DIY mode.

Fix: remove its line from the field **Device keys**.

### Another device answers at this address (error 404)

Cause: the address now belongs to another device.

Fix: correct the address, and give the device a fixed one in your router.

### The log says that devices of a type are not supported

Cause: the plugin hears a device of a type it does not know. It leaves the device out.

Fix: none. See [Supported devices](../README.md#supported-devices).

### More than 64 devices that are not configured announce themselves

Cause: something on the network announces more devices than the plugin takes in by itself, by mistake or on purpose.

Fix: find the source. Enter your own devices in the field **Devices**, which has no such limit, and restart the
instance.

### A device cannot be reached, and the address is the one of my router

Cause: the router repeats the announcements between two networks, so they seem to come from the router.

Fix: enter the device with its address.

### A key that I entered earlier is gone

Cause: Reeve shows the field **Device keys** masked, so a change replaces the whole field.

Fix: enter the keys of all devices, not only the new one.

## Questions

### Does a device stay in the eWeLink app?

In LAN mode, yes. In DIY mode it leaves the app.

### Does the plugin need the internet?

No. It talks only to the devices.

### Can the plugin fetch the device keys from my eWeLink account?

No. The eWeLink cloud accepts a sign-in only from an application registered on its developer platform, with an
application id and a secret. This plugin is open source and could not keep such a secret, and registering an
application of your own is more work than reading each key once. Read the key from the device, take it from a tool
that already has it, or use DIY mode, which needs no key. See [device keys](operations/README.md#device-keys).
