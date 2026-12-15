// Copyright (c) 2026 Xue Studios LLC
// SPDX-License-Identifier: Apache-2.0

use godot::classes::image::Format;
use godot::classes::{
    FileAccess, ISprite2D, ITextureRect, Image, ImageTexture, Os, Sprite2D, Texture2D, TextureRect,
};
use godot::prelude::*;
use oim_render::{OimDocument, RenderOptions};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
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

        thread::Builder::new()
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

    /// Loads an `.oim` / `.oim.png` buffer without blocking the main thread on the first
    /// vector/font render: shows the embedded static PNG fallback immediately and queues
    /// the dynamic render on the background worker thread.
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

    /// Drains any completed frame from the background worker without blocking.
    /// Returns `Some(new_tex)` only when a new `ImageTexture` had to be allocated.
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
        if let Some(new_tex) = self.state.poll_completed_frame() {
            self.base_mut().set_texture(&new_tex.upcast::<Texture2D>());
        }

        if self.state.doc.is_none() {
            return;
        }
        let has_anim = self
            .state
            .doc
            .as_ref()
            .is_some_and(|d| d.has_animations());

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
impl OimTextureRect {
    fn viewport_hint_width(&self) -> Option<u32> {
        let sz = self.base().get_size();
        if sz.x > 64.0 && sz.y > 64.0 {
            // Render at up to 1.5x logical control width for crisp HiDPI text without oversampling.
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
            self.queue_render(None);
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
            .is_some_and(|d| d.has_animations())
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
    pub fn hit_test_local(&self, local_pos: Vector2) -> GString {
        let Some(doc) = &self.state.doc else {
            return GString::new();
        };
        let rect_size = self.base().get_size();
        if rect_size.x <= 0.0 || rect_size.y <= 0.0 {
            return GString::new();
        }
        let doc_x = (local_pos.x / rect_size.x) * doc.width() as f32;
        let doc_y = (local_pos.y / rect_size.y) * doc.height() as f32;
        match doc.hit_test(doc_x, doc_y, false) {
            Some(slot_id) => GString::from(slot_id.as_str()),
            None => GString::new(),
        }
    }
}

/// Drop-in Godot 4 2D sprite (`Sprite2D`) for rendering signed, multilingual, animated `.oim.png`
/// artwork directly in 2D scenes.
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
        let has_anim = self
            .state
            .doc
            .as_ref()
            .is_some_and(|d| d.has_animations());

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
            self.queue_render(None);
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
    pub fn play(&mut self) {
        if self
            .state
            .doc
            .as_ref()
            .is_some_and(|d| d.has_animations())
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
