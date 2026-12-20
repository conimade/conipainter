//! ConiPainter v0.1 Rust core engine.
//!
//! Layers:
//! - sparse 256x256 tile storage with Arc<TileData> copy-on-write history
//! - Catmull-Rom pressure brush + hard-edge eraser rasterizer (premultiplied RGBA)
//! - bincode + lz4 project persistence, atomic autosave, PNG export
//! - Android JNI bridge + dedicated render thread (EGL / OpenGL ES 3.2 via glow)

pub mod brush;
pub mod document;
pub mod engine;
pub mod history;
pub mod layer;
pub mod project;
pub mod tile;
pub mod viewport;

#[cfg(target_os = "android")]
pub mod renderer;

#[cfg(target_os = "android")]
pub mod jni_bridge;

#[cfg(test)]
mod tests;
