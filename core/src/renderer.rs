use crate::document::Document;
use crate::layer::argb_to_rgba;
use crate::tile::{TileCoord, TILE_SIZE, TILE_SIZE_I32};
use crate::viewport::Viewport;
use glow::HasContext;
use khronos_egl as egl;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;

type Egl = egl::DynamicInstance<egl::EGL1_5>;

struct GpuTile {
    tex: glow::Texture,
}

const TILE_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
uniform mat4 uMvp;
uniform vec4 uRect;
out vec2 vUv;
void main() {
    vec2 canvasPos = uRect.xy + aUnit * uRect.zw;
    vUv = aUnit;
    gl_Position = uMvp * vec4(canvasPos, 0.0, 1.0);
}
"#;

const TILE_FS: &str = r#"#version 300 es
precision mediump float;
in vec2 vUv;
uniform sampler2D uTex;
uniform float uOpacity;
out vec4 outColor;
void main() {
    vec4 c = texture(uTex, vUv);
    outColor = c * uOpacity;
}
"#;

const COLOR_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
uniform mat4 uMvp;
uniform vec4 uRect;
void main() {
    vec2 canvasPos = uRect.xy + aUnit * uRect.zw;
    gl_Position = uMvp * vec4(canvasPos, 0.0, 1.0);
}
"#;

const COLOR_FS: &str = r#"#version 300 es
precision mediump float;
uniform vec4 uColor;
out vec4 outColor;
void main() {
    outColor = vec4(uColor.rgb * uColor.a, uColor.a);
}
"#;

const CHECKER_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
void main() {
    gl_Position = vec4(aUnit * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const CHECKER_FS: &str = r#"#version 300 es
precision highp float;
uniform float uCell;
out vec4 outColor;
void main() {
    vec2 cell = floor(gl_FragCoord.xy / uCell);
    float c = mod(cell.x + cell.y, 2.0);
    vec3 dark = vec3(0.085, 0.090, 0.105);
    vec3 light = vec3(0.115, 0.122, 0.140);
    outColor = vec4(mix(dark, light, c), 1.0);
}
"#;

const BLIT_VS: &str = r#"#version 300 es
layout(location = 0) in vec2 aUnit;
out vec2 vUv;
void main() {
    vUv = aUnit;
    gl_Position = vec4(aUnit * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const BLIT_FS: &str = r#"#version 300 es
precision mediump float;
in vec2 vUv;
uniform sampler2D uTex;
out vec4 outColor;
void main() {
    outColor = texture(uTex, vUv);
}
"#;

fn compile_program(gl: &glow::Context, vs_src: &str, fs_src: &str) -> Result<glow::Program, String> {
    unsafe {
        let vs = gl.create_shader(glow::VERTEX_SHADER)?;
        gl.shader_source(vs, vs_src);
        gl.compile_shader(vs);
        if !gl.get_shader_compile_status(vs) {
            let log = gl.get_shader_info_log(vs);
            gl.delete_shader(vs);
            return Err(format!("vertex shader compile failed: {}", log));
        }
        let fs = gl.create_shader(glow::FRAGMENT_SHADER)?;
        gl.shader_source(fs, fs_src);
        gl.compile_shader(fs);
        if !gl.get_shader_compile_status(fs) {
            let log = gl.get_shader_info_log(fs);
            gl.delete_shader(vs);
            gl.delete_shader(fs);
            return Err(format!("fragment shader compile failed: {}", log));
        }
        let program = gl.create_program()?;
        gl.attach_shader(program, vs);
        gl.attach_shader(program, fs);
        gl.link_program(program);
        let linked = gl.get_program_link_status(program);
        gl.detach_shader(program, vs);
        gl.detach_shader(program, fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !linked {
            let log = gl.get_program_info_log(program);
            gl.delete_program(program);
            return Err(format!("program link failed: {}", log));
        }
        Ok(program)
    }
}

/// OpenGL ES 3.2 renderer running on the dedicated Rust render thread.
/// Holds the EGL window surface created from the Kotlin SurfaceView's
/// ANativeWindow plus per-tile GPU texture cache.
pub struct Renderer {
    egl: Egl,
    display: egl::Display,
    context: egl::Context,
    surface: egl::Surface,
    window: *mut c_void,
    gl: glow::Context,
    tile_prog: glow::Program,
    color_prog: glow::Program,
    checker_prog: glow::Program,
    blit_prog: glow::Program,
    /// Offscreen composite target (Stage 2). All scene drawing goes here so
    /// the eyedropper can glReadPixels exact on-screen colours.
    fbo: Option<(glow::Framebuffer, glow::Texture, i32, i32)>,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    gpu_tiles: HashMap<(u32, TileCoord), GpuTile>,
    surface_w: i32,
    surface_h: i32,
    pub frame_count: u64,
}

impl Renderer {
    pub fn new(window: *mut c_void, surface_w: i32, surface_h: i32) -> Result<Self, String> {
        let egl = unsafe {
            Egl::load_required().map_err(|e| format!("failed to load EGL: {}", e))?
        };
        let display = unsafe { egl.get_display(egl::DEFAULT_DISPLAY) }
            .ok_or_else(|| "failed to get EGL display".to_string())?;
        egl.initialize(display)
            .map_err(|e| format!("eglInitialize failed: {:?}", e))?;
        egl.bind_api(egl::OPENGL_ES_API)
            .map_err(|e| format!("eglBindAPI failed: {:?}", e))?;

        let config = egl
            .choose_first_config(
                display,
                &[
                    egl::SURFACE_TYPE,
                    egl::WINDOW_BIT,
                    egl::RENDERABLE_TYPE,
                    egl::OPENGL_ES3_BIT,
                    egl::RED_SIZE,
                    8,
                    egl::GREEN_SIZE,
                    8,
                    egl::BLUE_SIZE,
                    8,
                    egl::ALPHA_SIZE,
                    8,
                    egl::DEPTH_SIZE,
                    0,
                    egl::STENCIL_SIZE,
                    0,
                    egl::NONE,
                ],
            )
            .map_err(|e| format!("eglChooseConfig failed: {:?}", e))?
            .ok_or_else(|| "no EGL config with ES3 + RGBA8".to_string())?;

        let context = egl
            .create_context(
                display,
                config,
                None,
                &[egl::CONTEXT_CLIENT_VERSION, 3, egl::NONE],
            )
            .map_err(|e| format!("eglCreateContext failed: {:?}", e))?;
        let surface = unsafe {
            egl.create_window_surface(display, config, window as egl::NativeWindowType, None)
        }
        .map_err(|e| format!("eglCreateWindowSurface failed: {:?}", e))?;
        egl.make_current(display, Some(surface), Some(surface), Some(context))
            .map_err(|e| format!("eglMakeCurrent failed: {:?}", e))?;
        let _ = egl.swap_interval(display, 1);

        let gl = {
            let egl_ref = &egl;
            unsafe {
                glow::Context::from_loader_function(|symbol| {
                    egl_ref
                        .get_proc_address(symbol)
                        .map_or(std::ptr::null(), |f| f as *const c_void)
                })
            }
        };

        let result: Result<(glow::Program, glow::Program, glow::Program, glow::Program, glow::VertexArray, glow::Buffer), String> = (|| unsafe {
            let tile_prog = compile_program(&gl, TILE_VS, TILE_FS)?;
            let color_prog = compile_program(&gl, COLOR_VS, COLOR_FS)?;
            let checker_prog = compile_program(&gl, CHECKER_VS, CHECKER_FS)?;
            let blit_prog = compile_program(&gl, BLIT_VS, BLIT_FS)?;
            let vao = gl.create_vertex_array()?;
            let vbo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            // Unit quad as two triangles (top-left origin in UV space).
            let verts: [f32; 12] = [
                0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0,
            ];
            let bytes = std::slice::from_raw_parts(verts.as_ptr() as *const u8, 48);
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 8, 0);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            Ok((tile_prog, color_prog, checker_prog, blit_prog, vao, vbo))
        })();

        match result {
            Ok((tile_prog, color_prog, checker_prog, blit_prog, vao, vbo)) => Ok(Self {
                egl,
                display,
                context,
                surface,
                window,
                gl,
                tile_prog,
                color_prog,
                checker_prog,
                blit_prog,
                fbo: None,
                vao,
                vbo,
                gpu_tiles: HashMap::new(),
                surface_w,
                surface_h,
                frame_count: 0,
            }),
            Err(err) => {
                let _ = egl.make_current(display, None, None, None);
                let _ = egl.destroy_surface(display, surface);
                let _ = egl.destroy_context(display, context);
                let _ = egl.terminate(display);
                Err(err)
            }
        }
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        if width > 0 && height > 0 {
            self.surface_w = width;
            self.surface_h = height;
        }
    }

    /// Drops all cached tile textures (next frame re-uploads visible tiles).
    pub fn clear_tile_cache(&mut self) {
        unsafe {
            for (_, tile) in self.gpu_tiles.drain() {
                self.gl.delete_texture(tile.tex);
            }
        }
    }

    /// Frees cached textures that belonged to a deleted layer.
    pub fn remove_layer(&mut self, layer_id: u32) {
        let keys: Vec<(u32, TileCoord)> = self
            .gpu_tiles
            .keys()
            .filter(|(id, _)| *id == layer_id)
            .cloned()
            .collect();
        unsafe {
            for key in keys {
                if let Some(tile) = self.gpu_tiles.remove(&key) {
                    self.gl.delete_texture(tile.tex);
                }
            }
        }
    }

    /// (Re)creates the offscreen composite target at surface resolution.
    fn ensure_fbo(&mut self) -> Result<(), String> {
        let w = self.surface_w.max(1);
        let h = self.surface_h.max(1);
        if let Some((_, _, fw, fh)) = self.fbo {
            if fw == w && fh == h {
                return Ok(());
            }
        }
        unsafe {
            if let Some((fbo, tex, _, _)) = self.fbo.take() {
                self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                self.gl.delete_framebuffer(fbo);
                self.gl.delete_texture(tex);
            }
            let tex = self.gl.create_texture()?;
            self.gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                None,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            let fbo = self.gl.create_framebuffer()?;
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            self.gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(tex),
                0,
            );
            let status = self.gl.check_framebuffer_status(glow::FRAMEBUFFER);
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            self.gl.bind_texture(glow::TEXTURE_2D, None);
            if status != glow::FRAMEBUFFER_COMPLETE {
                self.gl.delete_framebuffer(fbo);
                self.gl.delete_texture(tex);
                return Err(format!("offscreen framebuffer incomplete: 0x{:x}", status));
            }
            self.fbo = Some((fbo, tex, w, h));
        }
        Ok(())
    }

    /// Eyedropper (FR-206): averages the 3x3 screen pixels around the given
    /// surface coordinate from the composite FBO and returns straight
    /// ARGB8888. None when the offscreen target is unavailable.
    pub fn sample_screen(&self, screen_x: f32, screen_y: f32) -> Option<u32> {
        let (fbo, _, w, h) = self.fbo?;
        if w < 3 || h < 3 {
            return None;
        }
        let px = (screen_x.floor() as i32).clamp(0, w - 1);
        let py = (screen_y.floor() as i32).clamp(0, h - 1);
        // GL origin is bottom-left; clamp the 3x3 window inside the target.
        let gx = (px - 1).clamp(0, w - 3);
        let gy = ((h - 1 - py) - 1).clamp(0, h - 3);
        let mut buf = [0u8; 3 * 3 * 4];
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            self.gl.read_pixels(
                gx,
                gy,
                3,
                3,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(&mut buf),
            );
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        let mut acc = [0u32; 4];
        for px in buf.chunks_exact(4) {
            acc[0] += px[0] as u32;
            acc[1] += px[1] as u32;
            acc[2] += px[2] as u32;
            acc[3] += px[3] as u32;
        }
        let n = 9u32;
        let a = acc[3] / n;
        if a == 0 {
            return None;
        }
        // Composite is premultiplied; unpremultiply to straight ARGB8888.
        let r = ((acc[0] / n) * 255 / a).min(255);
        let g = ((acc[1] / n) * 255 / a).min(255);
        let b = ((acc[2] / n) * 255 / a).min(255);
        Some((a << 24) | (r << 16) | (g << 8) | b)
    }
    pub fn render(
        &mut self,
        doc: &Document,
        viewport: &Viewport,
        dirty_tiles: &mut HashSet<(u32, TileCoord)>,
    ) -> Result<(), String> {
        if self.surface_w <= 0 || self.surface_h <= 0 {
            return Ok(());
        }
        if viewport.view_w <= 0.0 || viewport.view_h <= 0.0 {
            return Ok(());
        }
        let use_fbo = match self.ensure_fbo() {
            Ok(()) => true,
            Err(err) => {
                log::warn!("eyedropper FBO unavailable, rendering direct: {}", err);
                false
            }
        };
        let gl = &self.gl;
        let gpu_tiles = &mut self.gpu_tiles;
        let canvas_w = doc.width;
        let canvas_h = doc.height;
        let mvp = viewport.mvp(canvas_w, canvas_h).to_cols_array();

        unsafe {
            if use_fbo {
                if let Some((fbo, _, _, _)) = self.fbo {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
                }
            }
            gl.viewport(0, 0, self.surface_w, self.surface_h);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::SCISSOR_TEST);
            gl.clear_color(0.07, 0.075, 0.09, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.active_texture(glow::TEXTURE0);

            // ---- Stage 3: viewport backdrop (checkerboard outside canvas)
            gl.bind_vertex_array(Some(self.vao));
            gl.use_program(Some(self.checker_prog));
            let loc_cell = gl.get_uniform_location(self.checker_prog, "uCell");
            gl.uniform_1_f32(loc_cell.as_ref(), 28.0);
            gl.draw_arrays(glow::TRIANGLES, 0, 6);

            // ---- Canvas frame + background paper + layer tiles
            gl.use_program(Some(self.color_prog));
            let loc_c_mvp = gl.get_uniform_location(self.color_prog, "uMvp");
            let loc_c_rect = gl.get_uniform_location(self.color_prog, "uRect");
            let loc_c_color = gl.get_uniform_location(self.color_prog, "uColor");
            gl.uniform_matrix_4_f32_slice(loc_c_mvp.as_ref(), false, &mvp);

            // Subtle frame just outside the canvas bounds.
            let border = 6.0_f32;
            gl.uniform_4_f32(
                loc_c_rect.as_ref(),
                -border,
                -border,
                canvas_w as f32 + border * 2.0,
                canvas_h as f32 + border * 2.0,
            );
            gl.uniform_4_f32(loc_c_color.as_ref(), 0.36, 0.38, 0.44, 0.9);
            gl.draw_arrays(glow::TRIANGLES, 0, 6);

            if let Some(bg) = doc.layers.iter().find(|l| l.is_background) {
                if bg.is_visible && bg.opacity > 0.0 {
                    let [r, g, b, a] = argb_to_rgba(bg.solid_color);
                    gl.uniform_4_f32(
                        loc_c_rect.as_ref(),
                        0.0,
                        0.0,
                        canvas_w as f32,
                        canvas_h as f32,
                    );
                    gl.uniform_4_f32(
                        loc_c_color.as_ref(),
                        r as f32 / 255.0,
                        g as f32 / 255.0,
                        b as f32 / 255.0,
                        (a as f32 / 255.0) * bg.opacity,
                    );
                    gl.draw_arrays(glow::TRIANGLES, 0, 6);
                }
            }

            // ---- Stage 2: tile composite (premultiplied source-over)
            gl.use_program(Some(self.tile_prog));
            let loc_t_mvp = gl.get_uniform_location(self.tile_prog, "uMvp");
            let loc_t_rect = gl.get_uniform_location(self.tile_prog, "uRect");
            let loc_t_opacity = gl.get_uniform_location(self.tile_prog, "uOpacity");
            let loc_t_tex = gl.get_uniform_location(self.tile_prog, "uTex");
            gl.uniform_matrix_4_f32_slice(loc_t_mvp.as_ref(), false, &mvp);
            gl.uniform_1_i32(loc_t_tex.as_ref(), 0);

            for layer in doc.layers.iter() {
                if layer.is_background || !layer.is_visible || layer.opacity <= 0.0 {
                    continue;
                }
                for (coord, arc) in &layer.tiles {
                    let x = coord.x as f32 * TILE_SIZE_I32 as f32;
                    let y = coord.y as f32 * TILE_SIZE_I32 as f32;
                    // Viewport culling: skip tiles outside the visible rect.
                    if !viewport.canvas_rect_visible(
                        x,
                        y,
                        TILE_SIZE as f32,
                        TILE_SIZE as f32,
                        canvas_w,
                        canvas_h,
                    ) {
                        continue;
                    }
                    let key = (layer.id, *coord);
                    let existing = gpu_tiles.get(&key).map(|t| t.tex);
                    let tex = match existing {
                        Some(tex) => {
                            if dirty_tiles.remove(&key) {
                                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                                gl.tex_sub_image_2d(
                                    glow::TEXTURE_2D,
                                    0,
                                    0,
                                    0,
                                    TILE_SIZE as i32,
                                    TILE_SIZE as i32,
                                    glow::RGBA,
                                    glow::UNSIGNED_BYTE,
                                    glow::PixelUnpackData::Slice(&arc.pixels[..]),
                                );
                            }
                            tex
                        }
                        None => {
                            let tex = gl.create_texture()?;
                            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_MIN_FILTER,
                                glow::LINEAR as i32,
                            );
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_MAG_FILTER,
                                glow::LINEAR as i32,
                            );
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_WRAP_S,
                                glow::CLAMP_TO_EDGE as i32,
                            );
                            gl.tex_parameter_i32(
                                glow::TEXTURE_2D,
                                glow::TEXTURE_WRAP_T,
                                glow::CLAMP_TO_EDGE as i32,
                            );
                            gl.tex_image_2d(
                                glow::TEXTURE_2D,
                                0,
                                glow::RGBA as i32,
                                TILE_SIZE as i32,
                                TILE_SIZE as i32,
                                0,
                                glow::RGBA,
                                glow::UNSIGNED_BYTE,
                                Some(&arc.pixels[..]),
                            );
                            dirty_tiles.remove(&key);
                            gpu_tiles.insert(key, GpuTile { tex });
                            tex
                        }
                    };

                    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                    gl.uniform_4_f32(
                        loc_t_rect.as_ref(),
                        x,
                        y,
                        TILE_SIZE as f32,
                        TILE_SIZE as f32,
                    );
                    gl.uniform_1_f32(loc_t_opacity.as_ref(), layer.opacity);
                    gl.draw_arrays(glow::TRIANGLES, 0, 6);
                }
            }

            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);

            // ---- Stage 3: blit the composite FBO to the window surface
            if use_fbo {
                if let Some((_, fbo_tex, fw, fh)) = self.fbo {
                    gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                    gl.viewport(0, 0, fw, fh);
                    gl.disable(glow::BLEND);
                    gl.use_program(Some(self.blit_prog));
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(fbo_tex));
                    let loc = gl.get_uniform_location(self.blit_prog, "uTex");
                    gl.uniform_1_i32(loc.as_ref(), 0);
                    gl.bind_vertex_array(Some(self.vao));
                    gl.draw_arrays(glow::TRIANGLES, 0, 6);
                    gl.bind_vertex_array(None);
                    gl.bind_texture(glow::TEXTURE_2D, None);
                }
            }

            // ---- Present to the window surface (vsync via swap)
            self.egl
                .swap_buffers(self.display, self.surface)
                .map_err(|e| format!("eglSwapBuffers failed: {:?}", e))?;
            self.frame_count = self.frame_count.wrapping_add(1);
        }
        Ok(())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            self.clear_tile_cache();
            let gl = &self.gl;
            if let Some((fbo, tex, _, _)) = self.fbo.take() {
                gl.delete_framebuffer(fbo);
                gl.delete_texture(tex);
            }
            gl.delete_program(self.blit_prog);
            gl.delete_program(self.tile_prog);
            gl.delete_program(self.color_prog);
            gl.delete_program(self.checker_prog);
            gl.delete_vertex_array(self.vao);
            gl.delete_buffer(self.vbo);
            let _ = self.egl.make_current(self.display, None, None, None);
            let _ = self.egl.destroy_surface(self.display, self.surface);
            let _ = self.egl.destroy_context(self.display, self.context);
            let _ = self.egl.terminate(self.display);
            let _ = self.egl.release_thread();
            if !self.window.is_null() {
                ndk_sys::ANativeWindow_release(self.window as *mut _);
            }
        }
    }
}
