//! ConiPainter v0.3 Rust core engine.
//!
//! Layers:
//! - sparse 256x256 tile storage with Arc<TileData> copy-on-write history
//! - Catmull-Rom pressure brush + hard-edge eraser rasterizer (premultiplied RGBA)
//! - .coniproj v1 (bincode + lz4 + 256px JPEG cover) persistence, PNG export
//! - 360-degree viewport rotation with 90-degree magnetic snapping
//! - virtual-spring + EMA stroke stabilizer
//! - offscreen FBO eyedropper (glReadPixels 3x3)
//! - Android JNI bridge + dedicated render thread (EGL / OpenGL ES 3.2 via glow)

pub mod blend;
pub mod blender;
pub mod brush;
pub mod brush_preset;
pub mod brush_studio;
pub mod document;
pub mod engine;
pub mod flood_fill;
pub mod history;
pub mod impasto;
pub mod layer;
pub mod paper;
pub mod project;
pub mod project_v2;
pub mod psd;
pub mod stabilizer;
pub mod stylus;
pub mod tile;
pub mod viewport;
pub mod watercolor;
pub mod willow_brush;

#[cfg(target_os = "android")]
pub mod renderer;

#[cfg(target_os = "android")]
pub mod jni_bridge;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_v03;

#[cfg(test)]
mod tests_v04;

#[cfg(test)]
mod tests_v05;

#[cfg(test)]
mod tests_v06;

#[cfg(test)]
mod tests_v07;

#[cfg(test)]
mod tests_v08;

#[cfg(test)]
mod tests_v09;

#[cfg(test)]
mod tests_v10;

#[cfg(test)]
mod tests_v102;
