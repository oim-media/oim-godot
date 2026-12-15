// Copyright (c) 2026 Xue Studios LLC
// SPDX-License-Identifier: Apache-2.0

using System;
using System.Linq;
using Godot;
using Oim.Native;

namespace Oim.Godot;

/// <summary>
/// Drop-in Godot 4 <see cref="TextureRect"/> node that renders a signed, multilingual,
/// animated <c>.oim.png</c> directly via native <c>liboim</c> (<c>OimMedia.Native</c> NuGet)
/// with zero WebView and zero per-frame texture reallocation.
/// </summary>
[GlobalClass]
public partial class OimTextureRect : TextureRect
{
    /// <summary>Godot resource path to a signed .oim.png file (e.g. <c>res://assets/banner.oim.png</c>).</summary>
    [Export(PropertyHint.File, "*.png,*.oim")]
    public string OimFilePath { get; set; } = "";

    /// <summary>Verify ECDSA P-256 signature and image seal when opening the file.</summary>
    [Export]
    public bool VerifySignature { get; set; } = true;

    /// <summary>Automatically pick the player's OS language from <c>OS.GetLocaleLanguage()</c>.</summary>
    [Export]
    public bool AutoDetectLocale { get; set; } = true;

    [Export]
    public string Language { get; set; } = "en";

    [Export]
    public string Palette { get; set; } = "";

    /// <summary>Maximum render width in pixels (0 = native canvas width).</summary>
    [Export]
    public int MaxWidth { get; set; } = 1024;

    /// <summary>Automatically play embedded OIM animations if present.</summary>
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

    /// <summary>Load a <c>.oim.png</c> from a Godot <c>res://</c> or <c>user://</c> path.</summary>
    public void LoadFromFile(string path)
    {
        if (!FileAccess.FileExists(path))
        {
            GD.PushWarning($"[OimTextureRect] File not found: {path}");
            return;
        }
        byte[] bytes = FileAccess.GetFileAsBytes(path);
        LoadFromBytes(bytes);
    }

    /// <summary>Open and render a <c>.oim.png</c> byte buffer.</summary>
    public void LoadFromBytes(byte[] oimPngBytes)
    {
        _doc?.Dispose();
        _doc = VerifySignature
            ? OimDocument.Open(oimPngBytes)
            : OimDocument.OpenUnverified(oimPngBytes);

        if (AutoDetectLocale)
        {
            string sys = OS.GetLocaleLanguage();
            Language = ResolveLanguage(_doc, sys);
        }
        else
        {
            Language = ResolveLanguage(_doc, Language);
        }

        _playing = PlayAnimations && _doc.HasAnimations;
        _animElapsedMs = 0.0;
        RenderCurrentFrame(_playing ? 0.0 : null);
    }

    /// <summary>Switch active language with zero extra network calls.</summary>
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

    /// <summary>Switch active OIM color palette (e.g. <c>"dark"</c>, <c>"light"</c>, or <c>""</c>).</summary>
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

    /// <summary>
    /// Hit-test a local position inside this <see cref="TextureRect"/> and return the topmost
    /// matching OIM layer ID, or <c>null</c>.
    /// </summary>
    public string? HitTestLocal(Vector2 localPos, bool interactiveOnly = true)
    {
        if (_doc == null || Size.X <= 0f || Size.Y <= 0f) return null;
        float px = Mathf.Clamp(localPos.X / Size.X, 0f, 1f) * _doc.Width;
        float py = Mathf.Clamp(localPos.Y / Size.Y, 0f, 1f) * _doc.Height;
        return _doc.HitTest(px, py, interactiveOnly);
    }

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
