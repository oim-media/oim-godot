// Copyright (c) 2026 Xue Studios LLC
// SPDX-License-Identifier: Apache-2.0

#if TOOLS
using Godot;

namespace Oim.Godot;

[Tool]
public partial class OimPlugin : EditorPlugin
{
    public override void _EnterTree()
    {
        var rectScript = GD.Load<Script>("res://addons/oim_native/OimTextureRect.cs");
        var spriteScript = GD.Load<Script>("res://addons/oim_native/OimSprite2D.cs");
        AddCustomType("OimTextureRect", "TextureRect", rectScript, null);
        AddCustomType("OimSprite2D", "Sprite2D", spriteScript, null);
    }

    public override void _ExitTree()
    {
        RemoveCustomType("OimTextureRect");
        RemoveCustomType("OimSprite2D");
    }
}
#endif
