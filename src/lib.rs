// Copyright (c) 2026 Xue Studios LLC
// SPDX-License-Identifier: Apache-2.0

use godot::classes::image::Format;
use godot::classes::{
    FileAccess, ISprite2D, ITextureRect, Image, ImageTexture, Os, Sprite2D, Texture2D, TextureRect,
};
use godot::prelude::*;
use oim_render::{OimDocument, RenderOptions};
use std::time::Instant;

struct OimGodotExtension;

#[gdextension]
unsafe impl ExtensionLibrary for OimGodotExtension {}

struct OimRenderState {
    doc: Option<OimDocument>,
    texture: Option<Gd<ImageTexture>>,
    rgba_buf: Vec<u8>,
    playing: bool,
    anim_elapsed_ms: f64,
    dirty: bool,
    last_render_ms: f32,
}

impl Default for OimRenderState {
    fn default() -> Self {
        Self {
            doc: None,
            texture: None,
            rgba_buf: Vec::new(),
            playing: false,
            anim_elapsed_ms: 0.0,
            dirty: false,
            last_render_ms: 0.0,
        }
    }
}

impl OimRenderState {
    fn resolve_language(doc: &OimDocument, preferred: &str) -> String {
        let langs = doc.languages();
        if langs.is_empty() {
            return preferred.to_string();
        }
        if let Some(found) = langs.iter().find(|l| l.eq_ignore_ascii_case(preferred)) {
            return found.clone();
        }
        langs[0].clone()
    }

    fn load_bytes(
        &mut self,
        bytes: &[u8],
        verify_signature: bool,
        auto_detect_locale: bool,
        language: &mut GString,
        play_animations: bool,
    ) -> bool {
        let doc = match OimDocument::from_bytes_with_policy(bytes, verify_signature) {
            Ok(d) => d,
            Err(e) => {
                godot_warn!("[OIM] Failed to open .oim.png: {e}");
                return false;
            }
        };

        let target_lang = if auto_detect_locale {
            let sys = Os::singleton().get_locale_language().to_string();
            Self::resolve_language(&doc, &sys)
        } else {
            Self::resolve_language(&doc, &language.to_string())
        };
        *language = GString::from(&target_lang);

        self.playing = play_animations && doc.has_animations();
        self.anim_elapsed_ms = 0.0;
        self.doc = Some(doc);
        self.dirty = true;
        true
    }

    fn render_frame(
        &mut self,
        language: &str,
        palette: &str,
        max_width: i32,
        time_ms: Option<f64>,
    ) -> Option<Gd<ImageTexture>> {
        let doc = self.doc.as_ref()?;
        let mut w = doc.width().max(1);
        let mut h = doc.height().max(1);
        if max_width > 0 && w > max_width as u32 {
            let scale = max_width as f32 / w as f32;
            w = (w as f32 * scale).round().max(1.0) as u32;
            h = (h as f32 * scale).round().max(1.0) as u32;
        }

        let needed = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if self.rgba_buf.len() != needed {
            self.rgba_buf.resize(needed, 0);
        }

        let opts = RenderOptions {
            language: if language.is_empty() {
                None
            } else {
                Some(language.to_string())
            },
            palette: if palette.is_empty() {
                None
            } else {
                Some(palette.to_string())
            },
            width: Some(w),
            height: Some(h),
            letterbox: false,
            time_ms,
        };

        let t0 = Instant::now();
        let Ok((rw, rh)) = doc.render_into(&opts, &mut self.rgba_buf) else {
            return None;
        };
        self.last_render_ms = t0.elapsed().as_secs_f32() * 1000.0;
        self.dirty = false;

        let packed = PackedByteArray::from(&self.rgba_buf[..(rw as usize) * (rh as usize) * 4]);
        let img = Image::create_from_data(rw as i32, rh as i32, false, Format::RGBA8, &packed)?;

        let needs_new = match &self.texture {
            Some(tex) => tex.get_width() != rw as i32 || tex.get_height() != rh as i32,
            None => true,
        };
        if needs_new {
            let new_tex = ImageTexture::create_from_image(&img)?;
            self.texture = Some(new_tex.clone());
            Some(new_tex)
        } else if let Some(tex) = &mut self.texture {
            tex.update(&img);
            None
        } else {
            None
        }
    }
}

/// Drop-in Godot 4 UI node (`TextureRect`) that renders signed, multilingual, animated `.oim.png`
/// files natively in Rust with zero WebView.
#[derive(GodotClass)]
#[class(base=TextureRect)]
pub struct OimTextureRect {
    base: Base<TextureRect>,

    #[export(file = "*.png,*.oim")]
    oim_file_path: GString,

    #[export]
    verify_signature: bool,

    #[export]
    auto_detect_locale: bool,

    #[export]
    #[var(get, set = set_language)]
    language: GString,

    #[export]
    #[var(get, set = set_palette)]
    palette: GString,

    #[export]
    max_width: i32,

    #[export]
    play_animations: bool,

    state: OimRenderState,
}

#[godot_api]
impl ITextureRect for OimTextureRect {
    fn init(base: Base<TextureRect>) -> Self {
        Self {
            base,
            oim_file_path: GString::new(),
            verify_signature: true,
            auto_detect_locale: true,
            language: GString::from("en"),
            palette: GString::new(),
            max_width: 1024,
            play_animations: true,
            state: OimRenderState::default(),
        }
    }

    fn ready(&mut self) {
        let path = self.oim_file_path.clone();
        if !path.is_empty() {
            self.load_from_file(path);
        }
    }

    fn process(&mut self, delta: f64) {
        if self.state.doc.is_none() {
            return;
        }
        let has_anim = self
            .state
            .doc
            .as_ref()
            .is_some_and(OimDocument::has_animations);
        if self.state.playing && has_anim {
            self.state.anim_elapsed_ms += delta * 1000.0;
            let t = self.state.anim_elapsed_ms;
            self.render_now(Some(t));
        } else if self.state.dirty {
            self.render_now(None);
        }
    }
}

#[godot_api]
impl OimTextureRect {
    fn render_now(&mut self, time_ms: Option<f64>) {
        let lang = self.language.to_string();
        let pal = self.palette.to_string();
        let max_w = self.max_width;
        if let Some(new_tex) = self.state.render_frame(&lang, &pal, max_w, time_ms) {
            self.base_mut().set_texture(&new_tex.upcast::<Texture2D>());
        }
    }

    #[func]
    pub fn load_from_file(&mut self, path: GString) -> bool {
        if !FileAccess::file_exists(&path) {
            godot_warn!("[OimTextureRect] File not found: {path}");
            return false;
        }
        let bytes = FileAccess::get_file_as_bytes(&path);
        self.load_from_bytes(bytes)
    }

    #[func]
    pub fn load_from_bytes(&mut self, bytes: PackedByteArray) -> bool {
        let ok = self.state.load_bytes(
            bytes.as_slice(),
            self.verify_signature,
            self.auto_detect_locale,
            &mut self.language,
            self.play_animations,
        );
        if ok {
            let t = if self.state.playing { Some(0.0) } else { None };
            self.render_now(t);
        }
        ok
    }

    #[func]
    pub fn get_language(&self) -> GString {
        self.language.clone()
    }

    #[func]
    pub fn set_language(&mut self, new_lang: GString) {
        let s = new_lang.to_string();
        if s.is_empty() {
            return;
        }
        if let Some(doc) = &self.state.doc {
            self.language = GString::from(&OimRenderState::resolve_language(doc, &s));
        } else {
            self.language = new_lang;
        }
        self.state.dirty = true;
        if self.state.doc.is_some() && !self.state.playing {
            self.render_now(None);
        }
    }

    #[func]
    pub fn get_palette(&self) -> GString {
        self.palette.clone()
    }

    #[func]
    pub fn set_palette(&mut self, new_palette: GString) {
        self.palette = new_palette;
        self.state.dirty = true;
        if self.state.doc.is_some() && !self.state.playing {
            self.render_now(None);
        }
    }

    #[func]
    pub fn get_languages(&self) -> PackedStringArray {
        let mut out = PackedStringArray::new();
        if let Some(doc) = &self.state.doc {
            for l in doc.languages() {
                out.push(&GString::from(l.as_str()));
            }
        }
        out
    }

    #[func]
    pub fn has_animations(&self) -> bool {
        self.state
            .doc
            .as_ref()
            .is_some_and(OimDocument::has_animations)
    }

    #[func]
    pub fn is_playing(&self) -> bool {
        self.state.playing
    }

    #[func]
    pub fn play(&mut self) {
        if self.has_animations() {
            self.state.playing = true;
        }
    }

    #[func]
    pub fn pause(&mut self) {
        self.state.playing = false;
    }

    #[func]
    pub fn get_last_render_ms(&self) -> f32 {
        self.state.last_render_ms
    }

    #[func]
    pub fn get_canvas_size(&self) -> Vector2i {
        match &self.state.doc {
            Some(d) => Vector2i::new(d.width() as i32, d.height() as i32),
            None => Vector2i::ZERO,
        }
    }

    #[func]
    pub fn hit_test_local(&self, local_pos: Vector2, interactive_only: bool) -> GString {
        let Some(doc) = &self.state.doc else {
            return GString::new();
        };
        let size = self.base().get_size();
        if size.x <= 0.0 || size.y <= 0.0 {
            return GString::new();
        }
        let px = (local_pos.x / size.x).clamp(0.0, 1.0) * doc.width() as f32;
        let py = (local_pos.y / size.y).clamp(0.0, 1.0) * doc.height() as f32;
        match doc.hit_test(px, py, interactive_only) {
            Some(id) => GString::from(&id),
            None => GString::new(),
        }
    }
}

/// Drop-in Godot 4 2D world node (`Sprite2D`) that renders signed, multilingual, animated `.oim.png`
/// files natively in Rust with zero WebView.
#[derive(GodotClass)]
#[class(base=Sprite2D)]
pub struct OimSprite2D {
    base: Base<Sprite2D>,

    #[export(file = "*.png,*.oim")]
    oim_file_path: GString,

    #[export]
    verify_signature: bool,

    #[export]
    auto_detect_locale: bool,

    #[export]
    #[var(get, set = set_language)]
    language: GString,

    #[export]
    #[var(get, set = set_palette)]
    palette: GString,

    #[export]
    max_width: i32,

    #[export]
    play_animations: bool,

    state: OimRenderState,
}

#[godot_api]
impl ISprite2D for OimSprite2D {
    fn init(base: Base<Sprite2D>) -> Self {
        Self {
            base,
            oim_file_path: GString::new(),
            verify_signature: true,
            auto_detect_locale: true,
            language: GString::from("en"),
            palette: GString::new(),
            max_width: 1024,
            play_animations: true,
            state: OimRenderState::default(),
        }
    }

    fn ready(&mut self) {
        let path = self.oim_file_path.clone();
        if !path.is_empty() {
            self.load_from_file(path);
        }
    }

    fn process(&mut self, delta: f64) {
        if self.state.doc.is_none() {
            return;
        }
        let has_anim = self
            .state
            .doc
            .as_ref()
            .is_some_and(OimDocument::has_animations);
        if self.state.playing && has_anim {
            self.state.anim_elapsed_ms += delta * 1000.0;
            let t = self.state.anim_elapsed_ms;
            self.render_now(Some(t));
        } else if self.state.dirty {
            self.render_now(None);
        }
    }
}

#[godot_api]
impl OimSprite2D {
    fn render_now(&mut self, time_ms: Option<f64>) {
        let lang = self.language.to_string();
        let pal = self.palette.to_string();
        let max_w = self.max_width;
        if let Some(new_tex) = self.state.render_frame(&lang, &pal, max_w, time_ms) {
            self.base_mut().set_texture(&new_tex.upcast::<Texture2D>());
        }
    }

    #[func]
    pub fn load_from_file(&mut self, path: GString) -> bool {
        if !FileAccess::file_exists(&path) {
            godot_warn!("[OimSprite2D] File not found: {path}");
            return false;
        }
        let bytes = FileAccess::get_file_as_bytes(&path);
        self.load_from_bytes(bytes)
    }

    #[func]
    pub fn load_from_bytes(&mut self, bytes: PackedByteArray) -> bool {
        let ok = self.state.load_bytes(
            bytes.as_slice(),
            self.verify_signature,
            self.auto_detect_locale,
            &mut self.language,
            self.play_animations,
        );
        if ok {
            let t = if self.state.playing { Some(0.0) } else { None };
            self.render_now(t);
        }
        ok
    }

    #[func]
    pub fn get_language(&self) -> GString {
        self.language.clone()
    }

    #[func]
    pub fn set_language(&mut self, new_lang: GString) {
        let s = new_lang.to_string();
        if s.is_empty() {
            return;
        }
        if let Some(doc) = &self.state.doc {
            self.language = GString::from(&OimRenderState::resolve_language(doc, &s));
        } else {
            self.language = new_lang;
        }
        self.state.dirty = true;
        if self.state.doc.is_some() && !self.state.playing {
            self.render_now(None);
        }
    }

    #[func]
    pub fn get_palette(&self) -> GString {
        self.palette.clone()
    }

    #[func]
    pub fn set_palette(&mut self, new_palette: GString) {
        self.palette = new_palette;
        self.state.dirty = true;
        if self.state.doc.is_some() && !self.state.playing {
            self.render_now(None);
        }
    }

    #[func]
    pub fn play(&mut self) {
        if self
            .state
            .doc
            .as_ref()
            .is_some_and(OimDocument::has_animations)
        {
            self.state.playing = true;
        }
    }

    #[func]
    pub fn pause(&mut self) {
        self.state.playing = false;
    }

    #[func]
    pub fn get_last_render_ms(&self) -> f32 {
        self.state.last_render_ms
    }
}
