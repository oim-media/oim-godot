# OIM Native for Godot 4 (.NET)

[![nuget](https://img.shields.io/nuget/v/OimMedia.Native)](https://www.nuget.org/packages/OimMedia.Native)
[![license](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

Render signed, multilingual, animated **`.oim.png`** interactive images directly in **Godot 4 (.NET)** using **`OimTextureRect`** (UI) and **`OimSprite2D`** (2D scenes) — **zero WebView, 48/48 OIM 2.0 visual parity, Windows / Linux / macOS**.

One signed `.oim.png` file replaces 10+ localized PNGs per in-game banner, sign, card, or poster.

---

## Installation

1. Install this addon from the **Godot Asset Library** (or copy `addons/oim_native/` into your project's `res://addons/oim_native/`).
2. Add the official native renderer package to your Godot `.csproj` (bundles `oim.dll`, `liboim.so`, and `liboim.dylib` automatically):
   ```bash
   dotnet add package OimMedia.Native
   ```
3. Build C# in Godot (**Project → Tools → C# → Build**) and enable **OIM Native** in **Project → Project Settings → Plugins**.

> **Important:** For every `.oim.png` file in your Godot project, select it in the FileSystem dock → **Import** tab → **`Import As: Keep File (No Import)`** → **Reimport**. This preserves the signed `OIM_Data` metadata chunk instead of re-encoding it to `.ctex`.

---

## Quick Start

Add **`OimTextureRect`** (UI / Control) or **`OimSprite2D`** (2D world) from **Add Child Node**, set **`Oim File Path`** in the Inspector (e.g. `res://assets/banner.oim.png`), and leave **`Auto Detect Locale`** enabled.

Switch languages or themes at runtime from **C#** or **GDScript**:

```csharp
// C#
GetNode<Oim.Godot.OimTextureRect>("PromoBanner").SetLanguage("es");
GetNode<Oim.Godot.OimTextureRect>("PromoBanner").SetPalette("dark");
```

```gdscript
# GDScript
$PromoBanner.Call("SetLanguage", "ja")
$PromoBanner.Call("SetPalette", "dark")
```

## Powered by

- [`oim-media/oim-native`](https://github.com/oim-media/oim-native) — Pure-Rust CPU renderer (`oim-render` + `liboim`) and `OimMedia.Native` NuGet package.
- [Documentation](https://oim.media/docs/players/native) · [OIM Ecosystem](https://oim.media)

## License

Apache-2.0 — Copyright (c) 2026 Xue Studios LLC.
