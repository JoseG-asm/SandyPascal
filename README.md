<div align="center">
<img src="launcher/assets/logo.jpg" width="84" alt="">

# SandyPascal Edition

**A Windows launcher for GTA VI with support for older CPUs and GPUs**

Windows x64 &nbsp; · &nbsp; v1.0.5 Beta &nbsp; · &nbsp; English / Русский

### [Download SandyPascal.exe](https://github.com/alerthw/SandyPascal/releases/download/v1.0.5/SandyPascal.exe)

[Portable ZIP](https://github.com/alerthw/SandyPascal/releases/download/v1.0.5/SandyPascal-v1.0.5-win64.zip) &nbsp; · &nbsp; [Release notes](https://github.com/alerthw/SandyPascal/releases/tag/v1.0.5) &nbsp; · &nbsp; [Русская инструкция](README.ru.md)
</div>

![SandyPascal home screen](docs/home-en.png)

SandyPascal pairs a graphical launcher with an adapted VODKA runtime. It can translate instructions on CPUs without AVX2 and emulate mesh shaders on GPUs such as NVIDIA Pascal. Each feature has its own compatibility switch.

**Bring your own game files.** The supported target is the Series S build **1.0.2.1** with accessible game files. This unofficial project is independent of Rockstar Games and Take-Two.

## Updating to 1.0.5

Open the new single EXE or extract the full ZIP into a fresh folder. Keep the launcher, runtime and shader pack together. Existing v1.0.3 and v1.0.4 shader and DirectStorage caches are reused automatically with zero rebuild. **v1.0.5** fixes Intel Arc + 16 GB RAM startup stalls and RAM exhaustion (enabling selective lazy startup ~2,000–2,500 pipelines instead of 83,489, drawn-only PSO preloading, 2-worker Intel Arc cap, and 1-worker critical-RAM throttling), fixes misaligned 16:10 / ultrawide HUD scaling when Windows maps the game near `0x7ffff4f80000` (allocating HUD stubs below the image when above overflows), fixes in-world black/unloaded character & world pipelines (keeping on-screen requested pipeline workers alive at 0% idle CPU instead of dropping to 1 thread), removes spurious `<5` subrender clamp warnings, and ships the **Hybrid 13.2** runtime optimizations (per-table rewrite barrier `0.00 ms`, smoothed VRAM compaction with `no_room=0`, queue run coalescing, unified prelude command list, HUD-less FSR Frame Generation with high-resolution waitable timer pacer, and improved dim indoor chroma-scrub). Run `SandyPascal.exe --preflight` from the extracted ZIP to check the hardware profile, runtime version and shader hashes without starting the game.

## Play in three steps

1. **[Download and open SandyPascal.exe](https://github.com/alerthw/SandyPascal/releases/download/v1.0.5/SandyPascal.exe).** It includes the runtime and unpacks it locally on first use. No separate launcher files or administrator setup are required.
2. **Connect your game.** Check the folder found by the launcher. To skip the search, click **Choose file…** and select **game_scarlett_master.exe**. Leave the hardware options on **Auto** and click **Confirm and continue**.
3. **Click Play.** The launcher remembers your selection on this PC. The first run can take longer while shaders and pipelines are prepared.

Use the language menu in the title bar or setup window to switch between **System**, **English** and **Русский**. System follows the Windows display language and falls back to English. This changes the launcher interface only.

<details>
<summary><b>See the first launch screen</b></summary>

![Game selection and automatic hardware profile](docs/setup-en.png)

Screenshots use a test profile. Your hardware and game path will differ.
</details>

## Hardware and controls

| Component | What to expect |
| --- | --- |
| Windows | x64, .NET Framework 4.8 for the single-file launcher, [Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) for the interface |
| CPU | AVX, SSE4.2 and OS support required. Auto selects native execution or AOT translation. |
| GPU | Compatible DirectX 12 driver, Enhanced Barriers, Shader Model 6.6 and Wave32. Auto selects native mesh shaders or emulation. |
| Graphics | Automatic, Performance, Balanced, Quality and Custom profiles. Select Custom for manual resolution and upscaling. |
| In game | **F9** shows performance metrics. **F10** opens the settings overlay. |

## Help

- **Prefer a portable folder?** Extract the complete Windows ZIP and run SandyPascal.exe inside it. Keep runtime and sp-probe.exe beside it. GitHub’s Source code archives are for development.
- **Multiple installations?** Select the intended folder in the path field. To switch later, use **Game folder & profile**. The launcher checks nearby folders and local fixed drives, skipping system folders. It does not move game files.
- **Missing files?** Check the pack folder and RPF archives beside the game executable. Use **Check installation** for diagnostics.
- **Updating from 1.0.0?** Run the new standalone EXE directly or extract the new portable ZIP into a fresh folder. Both use the same local profile. Back up important data before changing builds.
- **Privacy and storage.** Profiles, cache, logs and game data live under %LOCALAPPDATA%\SandyPascalEdition. The standalone build stores its components under versions\1.0.5 there. Only install trusted plugins in runtime/mods.
- **Found a problem?** [Open an issue](https://github.com/alerthw/SandyPascal/issues/new) with your Windows version, CPU, GPU, driver and reproduction steps. Remove personal paths and identifiers from logs. Do not upload saves or game files.

### Beta limitations

Unsigned builds. Compatibility and performance depend on the system. The launcher reports local runtime data. Location estimates are approximate, mission script hashes are known for 98 of 182 story nodes, and the cutscene indicator is heuristic. The current release was tested offline without launching the game.

<details>
<summary><b>Build from source</b></summary>

Use PowerShell 7, Rust MSVC x64, Visual Studio C++ Build Tools and a Windows SDK with DXC. Point Dependencies at the runtime folder from the portable ZIP containing D3D12, fsr, SDL3.dll and sdl3-license.txt. Extract [ViceHook v0.13.0](https://github.com/0x000NULL/vicehook/releases/tag/v0.13.0) separately with its bin and SDK directories.

~~~powershell
./Build.ps1 -Dependencies ./dependencies/runtime -ViceHook ./dependencies/hook
./Test-Telemetry.ps1 -ViceHook ./dependencies/hook
cd launcher
cargo test --locked -p sandypascal-launcher
~~~

The launcher is built in package. Never distribute package/fixture or test libraries. To wrap a clean portable ZIP with a single SandyPascal directory at its root, run Build-Bundle.ps1 with -Zip and -Output from the repository root.

</details>

### Credits

Based on [VODKA](https://github.com/skuza-oss/vodka), local revision 17701b7. See the [runtime license](runtime/LICENSE) and third-party notices in the source. Telemetry adapts [GTA6RPC](https://github.com/ras-rap/gta6-rpc/tree/c05fa8dafc623c23e5941590df5e08aa734f0a1d) and uses ViceHook. See [data credits](telemetry/NOTICE.md), [GTA6RPC license](telemetry/LICENSE) and [ViceHook license](telemetry/LICENSE-ViceHook). Names and artwork belong to their respective owners.
