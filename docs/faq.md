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

Cause: the plugin reaches the device at its address, but the firmware never answers with its state, and its announcements
do not reach Reeve.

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

### A key that I entered earlier is gone

Cause: Reeve shows the field **Device keys** masked, so a change replaces the whole field.

Fix: enter the keys of all devices, not only the new one.

## Questions

### Does a device stay in the eWeLink app?

In LAN mode, yes. In DIY mode it leaves the app.

### Does the plugin need the internet?

No. It talks only to the devices.
