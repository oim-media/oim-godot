// Copyright (c) 2026 Xue Studios LLC
// SPDX-License-Identifier: Apache-2.0

using System;
using System.Linq;
using Godot;
using Oim.Native;

namespace Oim.Godot;

/// <summary>
/// Drop-in Godot 4 <see cref="Sprite2D"/> node that renders a signed, multilingual,
/// animated <c>.oim.png</c> directly inside 2D game worlds via native <c>liboim</c>
/// (<c>OimMedia.Native</c> NuGet) with zero WebView.
/// </summary>
[GlobalClass]
public partial class OimSprite2D : Sprite2D
{
    [Export(PropertyHint.File, "*.png,*.oim")]
    public string OimFilePath { get; set; } = "";

    [Export]
    public bool VerifySignature { get; set; } = true;

    [Export]
    public bool AutoDetectLocale { get; set; } = true;

    [Export]
    public string Language { get; set; } = "en";

    [Export]
    public string Palette { get; set; } = "";

    [Export]
    public int MaxWidth { get; set; } = 1024;

    [Export]
    public bool PlayAnimations { get; set; } = true;

    private OimDocument? _doc;
    private ImageTexture? _tex;
    private bool _playing;
    private double _animElapsedMs;
    private bool _dirty;

    public OimDocument? Document => _doc;
    public bool IsPlaying => _playing;

    public override void _Ready()
    {
        if (!string.IsNullOrWhiteSpace(OimFilePath))
        {
            LoadFromFile(OimFilePath);
        }
    }

    public override void _Process(double delta)
    {
        if (_doc == null) return;
        if (_playing && _doc.HasAnimations)
        {
            _animElapsedMs += delta * 1000.0;
            RenderCurrentFrame(_animElapsedMs);
        }
        else if (_dirty)
        {
            RenderCurrentFrame(null);
        }
    }

    public override void _ExitTree()
    {
        _doc?.Dispose();
        _doc = null;
    }

    public void LoadFromFile(string path)
    {
        if (!FileAccess.FileExists(path))
        {
            GD.PushWarning($"[OimSprite2D] File not found: {path}");
            return;
        }
        LoadFromBytes(FileAccess.GetFileAsBytes(path));
    }

    public void LoadFromBytes(byte[] oimPngBytes)
    {
        _doc?.Dispose();
        _doc = VerifySignature
            ? OimDocument.Open(oimPngBytes)
            : OimDocument.OpenUnverified(oimPngBytes);

        if (AutoDetectLocale)
        {
            Language = ResolveLanguage(_doc, OS.GetLocaleLanguage());
        }
        else
        {
            Language = ResolveLanguage(_doc, Language);
        }

        _playing = PlayAnimations && _doc.HasAnimations;
        _animElapsedMs = 0.0;
        RenderCurrentFrame(_playing ? 0.0 : null);
    }

    public void SetLanguage(string newLanguage)
    {
        if (string.IsNullOrWhiteSpace(newLanguage)) return;
        Language = _doc != null ? ResolveLanguage(_doc, newLanguage) : newLanguage;
        _dirty = true;
        if (_doc != null && !_playing)
        {
            RenderCurrentFrame(null);
        }
    }

    public void SetPalette(string newPalette)
    {
        Palette = newPalette ?? "";
        _dirty = true;
        if (_doc != null && !_playing)
        {
            RenderCurrentFrame(null);
        }
    }

    public void Play()
    {
        if (_doc != null && _doc.HasAnimations) _playing = true;
    }

    public void Pause() => _playing = false;

    private void RenderCurrentFrame(double? timeMs)
    {
        if (_doc == null) return;

        uint w = _doc.Width;
        uint h = _doc.Height;
        if (MaxWidth > 0 && w > (uint)MaxWidth)
        {
            float scale = MaxWidth / (float)w;
            w = (uint)Mathf.Max(1, Mathf.RoundToInt(w * scale));
            h = (uint)Mathf.Max(1, Mathf.RoundToInt(h * scale));
        }

        string? pal = string.IsNullOrEmpty(Palette) ? null : Palette;
        byte[] rgba = timeMs.HasValue
            ? _doc.RenderRgbaAt(timeMs.Value, Language, pal, w, h)
            : _doc.RenderRgba(Language, pal, w, h);

        using var img = Image.CreateFromData((int)w, (int)h, false, Image.Format.Rgba8, rgba);
        if (_tex == null || _tex.GetWidth() != (int)w || _tex.GetHeight() != (int)h)
        {
            _tex = ImageTexture.CreateFromImage(img);
            Texture = _tex;
        }
        else
        {
            _tex.Update(img);
        }

        _dirty = false;
    }

    private static string ResolveLanguage(OimDocument doc, string preferred)
    {
        if (doc.Languages.Count == 0) return preferred;
        string? exact = doc.Languages.FirstOrDefault(
            l => string.Equals(l, preferred, StringComparison.OrdinalIgnoreCase));
        return exact ?? doc.Languages[0];
    }
}
