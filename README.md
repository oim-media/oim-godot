# OIM Native for Godot 4

[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![Godot Asset Library](https://img.shields.io/badge/Godot%20Asset%20Library-OIM%20Native%20%235678-478cbf?logo=godotengine&logoColor=white)](https://godotengine.org/asset-library/asset/5678)
[![GDExtension](https://img.shields.io/badge/GDExtension-Rust%20%28GDScript%20%2B%20C%23%29-f59e0b)](https://oim.media/)

Native **GDExtension** plugin for **Godot 4.2+** (works with both **GDScript** and **C#** — no .NET runtime required) that renders signed [OIM (Object Interactive Media)](https://oim.media/) `.oim` / `.oim.png` images natively via [`oim-render`](https://crates.io/crates/oim-render) with **zero WebView**.

<p align="center">
  <img src="docs/oim-godot-demo.gif" width="840" alt="OIM Native running live in Godot 4 — Red Sail hand-painted 16:9 game key art, Meadow Chronicles title screen, and Godot 4 Banner switching languages and Dark/Light themes with zero WebView" />
</p>

<p align="center">
  <img src="docs/screenshots/01-red-sail-en.png" width="49%" alt="Red Sail 16:9 hand-painted indie game key art in English inside Godot 4" />
  <img src="docs/screenshots/03-red-sail-ja.png" width="49%" alt="Same signed .oim game key art switched live to Japanese (赤い帆) with depth cutout in Godot 4" />
</p>

<p align="center">
  <img src="docs/screenshots/04-meadow-chronicles-en.png" width="49%" alt="Meadow Chronicles indie game title screen with foreground depth cutout in Godot 4" />
  <img src="docs/screenshots/05-godot-banner-es-light.png" width="49%" alt="OIM for Godot 4 vector banner (2.3 KB) switched live to Spanish and Light mode" />
</p>

## Features

- **`OimTextureRect`** (extends `TextureRect`) — drop-in UI node for menus, title screens, RPG cards, HUDs, and stores (2D & 3D games).
- **`OimSprite2D`** (extends `Sprite2D`) — drop-in 2D world sprite for in-game billboards, posters, and props.
- **`OimSprite3D`** (extends `Sprite3D`) — drop-in 3D world sprite for posters, signs, billboards, and VR scenes.
- **Native Godot Signals** — `loaded()`, `language_changed(language)`, and `slot_clicked(slot_id)` (built-in click hit-testing on `OimTextureRect`).
- **Async off-thread rendering** — instant static PNG preview on frame 0 + background Rust render thread (0 ms main-thread stutter).
- **Instant localization** — auto-detects `OS.get_locale_language()` or switches languages live with `set_language("es")` / `set_language("ja")`.
- **Theme palettes** — `set_palette("dark")` / `set_palette("light")` / `set_palette("")`.
- **Native animations** — smooth keyframe & text animations with `play()` / `pause()` / `has_animations()`.
- **Cryptographic verification** — verifies embedded ECDSA P-256 signatures out of the box.

## Quick Start (GDScript)

1. Download the latest release zip from [Releases](https://github.com/oim-media/oim-godot/releases) (or install from the Godot Asset Library) and copy `addons/oim_native/` into your Godot project.
2. Add an **`OimTextureRect`** or **`OimSprite2D`** node to your scene (they appear directly in Godot's *Create New Node* dialog).
3. Save your `.oim.png` file with the `.oim` extension (e.g. `res://assets/poster.oim`) so Godot preserves the raw signed bytes without re-encoding to `.ctex`, and set `oim_file_path` in the Inspector or load via GDScript:

```gdscript
@onready var poster: OimTextureRect = $OimTextureRect

func _ready() -> void:
    poster.load_from_file("res://assets/poster.oim")

func _on_spanish_pressed() -> void:
    poster.set_language("es")

func _on_dark_mode_toggled(enabled: bool) -> void:
    poster.set_palette("dark" if enabled else "light")
```

## Interactive Demo

This repository includes a ready-to-run Godot 4 demo in [`demo/`](demo/) showcasing live artwork switching, language switching, palette switching, Play/Pause animation control, and frame-time telemetry:

```bash
cargo build --release
cp target/release/oim_godot.dll demo/addons/oim_native/bin/oim_godot.windows.x86_64.dll
godot --path demo
```

## Building from Source

Requires Rust 1.85+ (`cargo`):

```bash
cargo build --release
```

Copy the compiled shared library into `addons/oim_native/bin/`:
- Windows: `target/release/oim_godot.dll` -> `addons/oim_native/bin/oim_godot.windows.x86_64.dll`
- Linux: `target/release/liboim_godot.so` -> `addons/oim_native/bin/liboim_godot.linux.x86_64.so`
- macOS: `target/release/liboim_godot.dylib` -> `addons/oim_native/bin/liboim_godot.macos.universal.dylib`

## License

Apache-2.0 — see [LICENSE](LICENSE).
