# Kave Cosmic for Xiaomi 14T (degas)

A port of hoshikv's Kave Cosmic from Snapdragon to **Dimensity 8300-Ultra (MT6897)**: touch, performance and charging control in one module.

**Original app:** [@hoshikv](https://github.com/hoshikv) · **Port:** KacperPorts · **License:** MIT

## Requirements

- Xiaomi 14T (`degas`) only
- ColorOS port
- Root with KernelSU (Magisk is untested)

## Features

- Refresh rate: 60 / 90 / 120 / 144 Hz
- Touch sampling rate: 240 / 500 Hz (about 230 / 470 Hz measured)
- Idle FPS Auto-Drop to 60 Hz
- CPU boost and GPU frequency lock
- Built-in charging control: Auto / 18W / 33W / MAX
- Cooling While Charging: no boost, max 120 Hz, gentler MAX charging
- Kave Thermal: no boost and max 120 Hz from 47°C, max 90 Hz from 50°C (battery temperature)
- Floating blurred navigation bar and smooth animations

## Profiles

| Profile | Refresh rate | Touch |
| --- | --- | --- |
| Battery | 60 Hz | 240 Hz |
| Balanced | 90 Hz | 240 Hz |
| Performance | 120 Hz | 500 Hz |
| Pro Gamer | 144 Hz | 500 Hz |

## Installation

1. Download the module zip. Do not extract it.
2. Flash it in KernelSU.
3. Reboot. The app installs itself shortly after boot.
4. Disable KPCore if you have it, or the built-in charging control will not run.

## Building

The `degas-module` GitHub Actions workflow builds the zip on every push to the `degas` branch. Download the `kave-cosmic-degas-module` artifact.

## Changelog

### 0.2.0

- Ported from Snapdragon to Dimensity
- App connects to the root service on KernelSU, no metamodule needed
- 90 Hz and 144 Hz now apply on ColorOS
- Charging control rewritten in Rust
- CPU/GPU boost is no longer reset by the system
- New app icon

## Notes

- System thermal protection stays active and can still limit GPU clocks.
- MAX charging produces a lot of heat. Avoid heavy gaming while charging.
- This is an early build. Use it at your own risk.
