// Copyright (c) 2026 Xue Studios LLC
// SPDX-License-Identifier: Apache-2.0

use godot::classes::image::Format;
use godot::classes::texture_rect::StretchMode;
use godot::classes::{
    FileAccess, ISprite2D, ISprite3D, ITextureRect, Image, ImageTexture, InputEvent,
    InputEventMouseButton, Os, Sprite2D, Sprite3D, Texture2D, TextureRect,
};
use godot::global::MouseButton;
use godot::prelude::*;
use oim_render::{OimDocument, RenderOptions};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Instant;

struct OimGodotExtension;

#[gdextension]
unsafe impl ExtensionLibrary for OimGodotExtension {}

struct RenderJob {
    generation: u64,
    doc: Arc<OimDocument>,
    opts: RenderOptions,
    width: u32,
    height: u32,
}

struct RenderedFrame {
    generation: u64,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    elapsed_ms: f32,
}

struct OimRenderState {
    doc: Option<Arc<OimDocument>>,
    texture: Option<Gd<ImageTexture>>,
    playing: bool,
    anim_elapsed_ms: f64,
    dirty: bool,
    last_render_ms: f32,
    generation: u64,
    in_flight: bool,
    job_tx: Option<Sender<RenderJob>>,
    frame_rx: Option<Receiver<RenderedFrame>>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for OimRenderState {
    fn drop(&mut self) {
        // Close the channel first so the worker loop exits, then wait for it before DLL unload.
        self.job_tx.take();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Default for OimRenderState {
    fn default() -> Self {
        Self {
            doc: None,
            texture: None,
            playing: false,
            anim_elapsed_ms: 0.0,
            dirty: false,
            last_render_ms: 0.0,
            generation: 0,
            in_flight: false,
            job_tx: None,
            frame_rx: None,
            worker: None,
        }
    }
}

impl OimRenderState {
    fn ensure_worker(&mut self) {
        if self.job_tx.is_some() {
            return;
        }
        let (job_tx, job_rx) = mpsc::channel::<RenderJob>();
        let (frame_tx, frame_rx) = mpsc::channel::<RenderedFrame>();

        let handle = thread::Builder::new()
            .name("oim-godot-render".to_string())
            .spawn(move || {
                let mut scratch: Vec<u8> = Vec::new();
                while let Ok(mut job) = job_rx.recv() {
                    // Coalesce queued jobs so we always render the freshest state/timestamp.
                    while let Ok(newer) = job_rx.try_recv() {
                        job = newer;
                    }
                    let needed = (job.width as usize)
                        .saturating_mul(job.height as usize)
                        .saturating_mul(4);
                    if scratch.len() != needed {
                        scratch.resize(needed, 0);
                    }
                    let t0 = Instant::now();
                    if let Ok((rw, rh)) = job.doc.render_into(&job.opts, &mut scratch) {
                        let elapsed_ms = t0.elapsed().as_secs_f32() * 1000.0;
                        let byte_len = (rw as usize) * (rh as usize) * 4;
                        let frame = RenderedFrame {
                            generation: job.generation,
                            width: rw,
                            height: rh,
                            rgba: scratch[..byte_len].to_vec(),
                            elapsed_ms,
                        };
                        if frame_tx.send(frame).is_err() {
                            break;
                        }
                    }
                }
            })
            .ok();

        self.job_tx = Some(job_tx);
        self.frame_rx = Some(frame_rx);
        self.worker = handle;
    }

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
        bytes: &PackedByteArray,
        verify_signature: bool,
        auto_detect_locale: bool,
        language: &mut GString,
        play_animations: bool,
    ) -> (bool, Option<Gd<ImageTexture>>) {
        let doc = match OimDocument::from_bytes_with_policy(bytes.as_slice(), verify_signature) {
            Ok(d) => Arc::new(d),
            Err(e) => {
                godot_warn!("[OIM] Failed to open .oim.png: {e}");
                return (false, None);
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
        self.generation = self.generation.wrapping_add(1);
        self.in_flight = false;
        self.dirty = true;
        self.ensure_worker();

        // Instant static PNG preview so frame 0 is never blank or stuttered.
        let mut preview_tex = None;
        let mut preview_img = Image::new_gd();
        if preview_img.load_png_from_buffer(bytes) == godot::global::Error::OK {
            if let Some(tex) = ImageTexture::create_from_image(&preview_img) {
                self.texture = Some(tex.clone());
                preview_tex = Some(tex);
            }
        }

        (true, preview_tex)
    }

    fn compute_target_size(doc: &OimDocument, max_width: i32, hint_width: Option<u32>) -> (u32, u32) {
        let src_w = doc.width().max(1);
        let src_h = doc.height().max(1);
        let mut cap_w = src_w;
        if max_width > 0 && cap_w > max_width as u32 {
            cap_w = max_width as u32;
        }
        if let Some(hw) = hint_width {
            if hw >= 64 && hw < cap_w {
                cap_w = hw;
            }
        }
        if cap_w < src_w {
            let scale = cap_w as f32 / src_w as f32;
            let w = cap_w.max(1);
            let h = (src_h as f32 * scale).round().max(1.0) as u32;
            (w, h)
        } else {
            (src_w, src_h)
        }
    }

    fn dispatch_render(
        &mut self,
        language: &str,
        palette: &str,
        max_width: i32,
        hint_width: Option<u32>,
        time_ms: Option<f64>,
    ) {
        let Some(doc) = self.doc.as_ref().cloned() else {
            return;
        };
        self.ensure_worker();
        let Some(tx) = self.job_tx.as_ref() else {
            return;
        };

        let (w, h) = Self::compute_target_size(&doc, max_width, hint_width);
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

        let job = RenderJob {
            generation: self.generation,
            doc,
            opts,
            width: w,
            height: h,
        };
        if tx.send(job).is_ok() {
            self.in_flight = true;
            self.dirty = false;
        }
    }

    fn poll_completed_frame(&mut self) -> Option<Gd<ImageTexture>> {
        let rx = self.frame_rx.as_ref()?;
        let mut latest: Option<RenderedFrame> = None;
        while let Ok(frame) = rx.try_recv() {
            if frame.generation == self.generation {
                latest = Some(frame);
            }
            self.in_flight = false;
        }
        let frame = latest?;
        self.last_render_ms = frame.elapsed_ms;

        let packed = PackedByteArray::from(frame.rgba.as_slice());
        let img = Image::create_from_data(
            frame.width as i32,
            frame.height as i32,
            false,
            Format::RGBA8,
            &packed,
        )?;

        let needs_new = match &self.texture {
            Some(tex) => {
                tex.get_width() != frame.width as i32 || tex.get_height() != frame.height as i32
            }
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

    fn languages_array(&self) -> PackedStringArray {
        let mut out = PackedStringArray::new();
        if let Some(doc) = &self.doc {
            for l in doc.languages() {
                out.push(&GString::from(l.as_str()));
            }
        }
        out
    }

    fn has_animations(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.has_animations())
    }

    fn canvas_size(&self) -> Vector2i {
        match &self.doc {
            Some(d) => Vector2i::new(d.width() as i32, d.height() as i32),
            None => Vector2i::ZERO,
        }
    }
}

/// Drop-in Godot 4 UI node (`TextureRect`) that renders signed, multilingual, animated `.oim` /
/// `.oim.png` files natively in Rust with zero WebView.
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
        if let Some(new_tex) = self.state.poll_completed_frame() {
            self.base_mut().set_texture(&new_tex.upcast::<Texture2D>());
        }

        if self.state.doc.is_none() {
            return;
        }
        let has_anim = self.state.has_animations();

        if self.state.playing && has_anim {
            self.state.anim_elapsed_ms += delta * 1000.0;
            if !self.state.in_flight || self.state.dirty {
                let t = self.state.anim_elapsed_ms;
                self.queue_render(Some(t));
            }
        } else if self.state.dirty {
            self.queue_render(None);
        }
    }

    fn gui_input(&mut self, event: Gd<InputEvent>) {
        if let Ok(mb) = event.try_cast::<InputEventMouseButton>() {
            if mb.is_pressed() && mb.get_button_index() == MouseButton::LEFT {
                let slot_id = self.hit_test_local(mb.get_position());
                if !slot_id.is_empty() {
                    self.signals().slot_clicked().emit(&slot_id);
                }
            }
        }
    }
}

#[godot_api]
impl OimTextureRect {
    /// Emitted when an `.oim` / `.oim.png` file finishes loading successfully.
    #[signal]
    pub fn loaded();

    /// Emitted whenever the active language changes.
    #[signal]
    pub fn language_changed(language: GString);

    /// Emitted when the user clicks on a layer/slot inside the `.oim` artwork.
    #[signal]
    pub fn slot_clicked(slot_id: GString);

    fn viewport_hint_width(&self) -> Option<u32> {
        let sz = self.base().get_size();
        if sz.x > 64.0 && sz.y > 64.0 {
            let doc = self.state.doc.as_ref()?;
            let aspect = doc.width().max(1) as f32 / doc.height().max(1) as f32;
            let fit_w = sz.x.min(sz.y * aspect);
            Some((fit_w * 1.5).round().max(128.0) as u32)
        } else {
            None
        }
    }

    fn queue_render(&mut self, time_ms: Option<f64>) {
        let lang = self.language.to_string();
        let pal = self.palette.to_string();
        let max_w = self.max_width;
        let hint_w = self.viewport_hint_width();
        self.state.dispatch_render(&lang, &pal, max_w, hint_w, time_ms);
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
        let (ok, preview_tex) = self.state.load_bytes(
            &bytes,
            self.verify_signature,
            self.auto_detect_locale,
            &mut self.language,
            self.play_animations,
        );
        if let Some(tex) = preview_tex {
            self.base_mut().set_texture(&tex.upcast::<Texture2D>());
        }
        if ok {
            let t = if self.state.playing { Some(0.0) } else { None };
            self.queue_render(t);
            self.signals().loaded().emit();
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
        let resolved = if let Some(doc) = &self.state.doc {
            GString::from(&OimRenderState::resolve_language(doc, &s))
        } else {
            new_lang
        };
        let changed = resolved != self.language;
        self.language = resolved.clone();
        self.state.dirty = true;
        if self.state.doc.is_some() && !self.state.playing {
            self.queue_render(None);
        }
        if changed {
            self.signals().language_changed().emit(&resolved);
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
            self.queue_render(None);
        }
    }

    #[func]
    pub fn get_languages(&self) -> PackedStringArray {
        self.state.languages_array()
    }

    #[func]
    pub fn has_animations(&self) -> bool {
        self.state.has_animations()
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
        self.state.canvas_size()
    }

    #[func]
    pub fn hit_test_local(&self, local_pos: Vector2) -> GString {
        let Some(doc) = &self.state.doc else {
            return GString::new();
        };
        let rect_size = self.base().get_size();
        if rect_size.x <= 0.0 || rect_size.y <= 0.0 {
            return GString::new();
        }
        let doc_w = doc.width().max(1) as f32;
        let doc_h = doc.height().max(1) as f32;

        // Account for aspect-preserving stretch modes so clicks outside the artwork letterbox miss cleanly.
        let stretch = self.base().get_stretch_mode();
        let (draw_x, draw_y, draw_w, draw_h) = if stretch == StretchMode::KEEP_ASPECT_CENTERED
            || stretch == StretchMode::KEEP_ASPECT
        {
            let scale = (rect_size.x / doc_w).min(rect_size.y / doc_h);
            let w = doc_w * scale;
            let h = doc_h * scale;
            let ox = if stretch == StretchMode::KEEP_ASPECT_CENTERED {
                (rect_size.x - w) * 0.5
            } else {
                0.0
            };
            let oy = if stretch == StretchMode::KEEP_ASPECT_CENTERED {
                (rect_size.y - h) * 0.5
            } else {
                0.0
            };
            (ox, oy, w, h)
        } else {
            (0.0, 0.0, rect_size.x, rect_size.y)
        };

        let rel_x = local_pos.x - draw_x;
        let rel_y = local_pos.y - draw_y;
        if rel_x < 0.0 || rel_y < 0.0 || rel_x > draw_w || rel_y > draw_h {
            return GString::new();
        }

        let doc_x = (rel_x / draw_w) * doc_w;
        let doc_y = (rel_y / draw_h) * doc_h;
        match doc.hit_test(doc_x, doc_y, false) {
            Some(slot_id) => GString::from(slot_id.as_str()),
            None => GString::new(),
        }
    }
}

/// Drop-in Godot 4 2D sprite (`Sprite2D`) for rendering signed, multilingual, animated `.oim` /
/// `.oim.png` artwork directly in 2D worlds.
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
        if let Some(new_tex) = self.state.poll_completed_frame() {
            self.base_mut().set_texture(&new_tex.upcast::<Texture2D>());
        }

        if self.state.doc.is_none() {
            return;
        }
        let has_anim = self.state.has_animations();

        if self.state.playing && has_anim {
            self.state.anim_elapsed_ms += delta * 1000.0;
            if !self.state.in_flight || self.state.dirty {
                let t = self.state.anim_elapsed_ms;
                self.queue_render(Some(t));
            }
        } else if self.state.dirty {
            self.queue_render(None);
        }
    }
}

#[godot_api]
impl OimSprite2D {
    #[signal]
    pub fn loaded();

    #[signal]
    pub fn language_changed(language: GString);

    fn queue_render(&mut self, time_ms: Option<f64>) {
        let lang = self.language.to_string();
        let pal = self.palette.to_string();
        let max_w = self.max_width;
        self.state.dispatch_render(&lang, &pal, max_w, None, time_ms);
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
        let (ok, preview_tex) = self.state.load_bytes(
            &bytes,
            self.verify_signature,
            self.auto_detect_locale,
            &mut self.language,
            self.play_animations,
        );
        if let Some(tex) = preview_tex {
            self.base_mut().set_texture(&tex.upcast::<Texture2D>());
        }
        if ok {
            let t = if self.state.playing { Some(0.0) } else { None };
            self.queue_render(t);
            self.signals().loaded().emit();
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
        let resolved = if let Some(doc) = &self.state.doc {
            GString::from(&OimRenderState::resolve_language(doc, &s))
        } else {
            new_lang
        };
        let changed = resolved != self.language;
        self.language = resolved.clone();
        self.state.dirty = true;
        if self.state.doc.is_some() && !self.state.playing {
            self.queue_render(None);
        }
        if changed {
            self.signals().language_changed().emit(&resolved);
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
            self.queue_render(None);
        }
    }

    #[func]
    pub fn get_languages(&self) -> PackedStringArray {
        self.state.languages_array()
    }

    #[func]
    pub fn has_animations(&self) -> bool {
        self.state.has_animations()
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
        self.state.canvas_size()
    }
}

/// Drop-in Godot 4 3D sprite (`Sprite3D`) for rendering signed, multilingual, animated `.oim` /
/// `.oim.png` posters, signs, and billboards directly in 3D worlds and VR scenes.
#[derive(GodotClass)]
#[class(base=Sprite3D)]
pub struct OimSprite3D {
    base: Base<Sprite3D>,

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
impl ISprite3D for OimSprite3D {
    fn init(base: Base<Sprite3D>) -> Self {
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
        if let Some(new_tex) = self.state.poll_completed_frame() {
            self.base_mut().set_texture(&new_tex.upcast::<Texture2D>());
        }

        if self.state.doc.is_none() {
            return;
        }
        let has_anim = self.state.has_animations();

        if self.state.playing && has_anim {
            self.state.anim_elapsed_ms += delta * 1000.0;
            if !self.state.in_flight || self.state.dirty {
                let t = self.state.anim_elapsed_ms;
                self.queue_render(Some(t));
            }
        } else if self.state.dirty {
            self.queue_render(None);
        }
    }
}

#[godot_api]
impl OimSprite3D {
    #[signal]
    pub fn loaded();

    #[signal]
    pub fn language_changed(language: GString);

    fn queue_render(&mut self, time_ms: Option<f64>) {
        let lang = self.language.to_string();
        let pal = self.palette.to_string();
        let max_w = self.max_width;
        self.state.dispatch_render(&lang, &pal, max_w, None, time_ms);
    }

    #[func]
    pub fn load_from_file(&mut self, path: GString) -> bool {
        if !FileAccess::file_exists(&path) {
            godot_warn!("[OimSprite3D] File not found: {path}");
            return false;
        }
        let bytes = FileAccess::get_file_as_bytes(&path);
        self.load_from_bytes(bytes)
    }

    #[func]
    pub fn load_from_bytes(&mut self, bytes: PackedByteArray) -> bool {
        let (ok, preview_tex) = self.state.load_bytes(
            &bytes,
            self.verify_signature,
            self.auto_detect_locale,
            &mut self.language,
            self.play_animations,
        );
        if let Some(tex) = preview_tex {
            self.base_mut().set_texture(&tex.upcast::<Texture2D>());
        }
        if ok {
            let t = if self.state.playing { Some(0.0) } else { None };
            self.queue_render(t);
            self.signals().loaded().emit();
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
        let resolved = if let Some(doc) = &self.state.doc {
            GString::from(&OimRenderState::resolve_language(doc, &s))
        } else {
            new_lang
        };
        let changed = resolved != self.language;
        self.language = resolved.clone();
        self.state.dirty = true;
        if self.state.doc.is_some() && !self.state.playing {
            self.queue_render(None);
        }
        if changed {
            self.signals().language_changed().emit(&resolved);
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
            self.queue_render(None);
        }
    }

    #[func]
    pub fn get_languages(&self) -> PackedStringArray {
        self.state.languages_array()
    }

    #[func]
    pub fn has_animations(&self) -> bool {
        self.state.has_animations()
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
        self.state.canvas_size()
    }
}
