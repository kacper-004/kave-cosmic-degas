# Kave Cosmic (degas)

Touch, performance and charging control for **Xiaomi 14T (`degas`, Dimensity 8300-Ultra / MT6897)** on ColorOS with KernelSU or Magisk root.

Original app by [@hoshikv](https://github.com/hoshikv), port by KacperPorts. MIT License.

| Profile | Refresh rate | Touch |
| --- | --- | --- |
| Battery | 60 Hz | 240 Hz |
| Balanced | 90 Hz | 240 Hz |
| Performance | 120 Hz | 500 Hz |
| Pro Gamer | 144 Hz | 500 Hz |

- The HAL (`hal/`) drives `/dev/xiaomi-touch`, MediaTek GED (GPU), uclamp and `sugov_ext` (CPU) and SurfaceFlinger (refresh rate).
- `hal/src/charge.rs` limits charging to 18 W, 33 W or MAX and hands control back to the system at 44 C battery temperature. Cooling while charging drops boost, 144 Hz and MAX.
- The module zip is built by the `degas-module` GitHub Actions workflow. Flash it in KernelSU or Magisk and reboot.
