# Changelog

All notable changes to this project are documented in this file. The format follows [Keep a
Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [1.0.1] - 2026-12-24

### Changed

- The health starts with how many devices are not ready and lists devices with the same problem together.
- The description of the field **Device keys** says that a change replaces the whole list.

### Fixed

- A device whose address is configured is no longer advised to get one while its first state is awaited.
- A `***` saved in **Device keys** gets a message that says what to do.

## [1.0.0] - 2026-12-24

### Added

- The plugin for Sonoff and other eWeLink switches, plugs and dimmers. It talks to them over the local network, in LAN
  mode with the device key or in DIY mode without one, and never uses the eWeLink cloud. It runs on x86-64 and arm64
  and needs a Reeve host with SDK 1.14.1 support.

## [1.0.0-rc.1] - 2026-12-24

### Added

- The plugin for Sonoff and other eWeLink switches, plugs and dimmers. It talks to them over the local network, in LAN
  mode with the device key or in DIY mode without one, and never uses the eWeLink cloud. It runs on x86-64 and arm64
  and needs a Reeve host with SDK 1.14.1 support.
