# Changelog

## v0.3.0

- Add 8 built-in parameterized brush presets (HardRound, Pencil2B, GPen, SoftAirbrush, FlatMarker, WatercolorWash, HardEraser, SoftEraser) with per-brush size/opacity memory and reset.
- Add preset-aware rasterizer features: hardness, flow, wet edge, grain, pressure curves, aspect ratio/angle, overlap darkening, and DstOut erasers.
- Add tile-spanning scanline flood fill with uniform-tile fast paths, 0-100% tolerance, all-layer reference sampling, 3x3 anti-aliased edges, and copy-on-write undo history.
- Extend the Android JNI bridge with brush preset selection/parameters/reset and fill options/flood fill commands.
- Add the 8-brush library UI with stroke thumbnails and reset badges, nonlinear 1-200px size slider, opacity slider, centered 1:1 dual-ring preview, fill options capsule, and ColorDrop drag-with-tolerance-preview gesture on phone and tablet layouts.
- Add Adobe PSD (8BPS v1, 8-bit RGB/RGBA) import and layered export: raw/PackBits RLE layers, visibility, opacity, DPI, Unicode layer names, atomic file writes, gallery import and PSD export to Downloads.

## v0.2.0

- Add gestures, stroke stabilizer, project format v1, and gallery.

## v0.1.0

- Initial Rust core engine and Android Compose app.
