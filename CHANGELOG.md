# Changelog

## v0.4.0

- Raise the draw-layer limit to 30 and add 12 professional blend modes (13 total incl. Normal) with CPU/GLSL Ping-Pong FBO compositing and live dropdown-scroll preview that restores the original mode on dismiss.
- Add per-layer Alpha Lock with blue-gray checkerboard badge, two-finger right-swipe toggle, quick capsule toggle, haptic/toast feedback, and transparent-pixel protection for brush, airbrush, flood fill and eraser.
- Add drag-handle reorder (floating card, blue insertion line, background protection), zero-copy Arc layer duplication, merge down (visual-result baking, Normal reset), merge visible (background excluded), and clear layer inside the shared 20-step undo history.
- Add content-adaptive cropped/centered layer thumbnails refreshed asynchronously after strokes and fills, and `.coniproj` v2 persistence for blend mode + Alpha Lock with read support for v0.2/v0.3 and legacy v0.1 files.
- Redesign compact/tablet layer panels with thumbnails, blend-mode tag, quick action capsule, header merge-visible/add controls, and selected-layer opacity slider.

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
