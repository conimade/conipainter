# Changelog

## v0.5.0

- **FR-501 手写笔预测管线**：批处理全部 `MotionEvent` 历史采样并接入 `androidx.input:input-motionprediction` 的 `MotionEventPredictor` 预测点；Rust 新增 `StylusSample` 批量 JNI（`nativeOnStylusBatchEvent`），真实点光栅化到瓦片，预测点仅绘制到独立临时 FBO 并在下一帧清空/覆盖，零残留、不污染画布与撤销历史。
- **FR-502 压感曲线与倾斜笔锋**：256 级三次贝塞尔压感查表（`PressureCurveLUT::from_bezier`，牛顿迭代求解）与轻柔/线性/硬朗预设；平板端新增 200dp×200dp 可拖动双控制点曲线编辑器与压力测试绘制区；倾角 >15° 时按倾斜方向压扁/扩散侧锋（2B 铅笔、水彩渲染笔等），0° 安全退化为圆头。
- **FR-503 掌托防误触状态机**：`STYLUS_ACTIVE` 状态 + 抬笔后 350ms 冷却；活动期间仅允许双指缩放/旋转与双指轻点撤销；支持“智能手写笔优先”与“纯手写笔绘画”两种模式；橡皮笔尖（`TOOL_TYPE_ERASER`）自动临时切换橡皮预设并在抬笔后恢复；侧键（Button Primary/Secondary）可映射为临时橡皮（默认）、临时吸管、撤销或无。
- **FR-504 悬浮笔尖光标**：手写笔悬停 1~15mm 时在 Stage 3 合成后由全屏 GPU 着色器绘制 1:1 屏幕尺寸的双色反色笔尖轮廓（外黑内白），倾角 >15° 沿朝向拉伸为侧锋椭圆；支持设置开关。
- **FR-505 平板可分离面板与全屏**：横屏（≥600dp）取色轮与图层面板可通过顶部手柄拖出为半透明悬浮窗，拖至距左/右边缘 <24dp 自动吸附回停靠；四指轻点（<250ms）或全屏按钮触发 180ms 淡入淡出的纯画布全屏（右上角退出按钮）；新增 10 项蓝牙键盘快捷键（B/E/G/I 切换工具、`[`/`]` 调整笔刷大小、Ctrl+Z 撤销、Ctrl+Shift+Z 重做、Space+拖动平移）；旋转/尺寸变化时自动将悬浮窗坐标限制在可见屏幕内。
- 新增 JNI 接口：`nativeOnStylusBatchEvent`、`nativeOnHoverEvent`、`nativeSetPressureCurve`、`nativeAdjustBrushSizeByStep`、`nativeSetStylusSettings`；手写笔配置原子写入独立 `stylus_settings.json`（`.tmp` → fsync → 重命名），`.coniproj` v2 工程格式保持字节兼容。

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
