# 架构说明

## 1. 总体分层

```
┌─────────────────────────────────────────────────────────┐
│ Jetpack Compose UI（手机 CompactScreen / 平板 TabletScreen） │
│  Controls / ColorPicker / GalleryScreen / 手势与浮层        │
├─────────────────────────────────────────────────────────┤
│ EngineController（可观察 UiState、JSON 轮询与命令封装）        │
│ ConiPainterJNI（Kotlin external 声明）                     │
├─────────────────────────────────────────────────────────┤
│ JNI Bridge（core/src/jni_bridge.rs）                       │
├─────────────────────────────────────────────────────────┤
│ Engine 命令线程（core/src/engine.rs）                       │
│  Document / History / Viewport / Stabilizer / Project      │
├───────────────────────────┬─────────────────────────────┤
│ Renderer（EGL/GLES 3.2）    │ 存储（原子写入 / 自动保存 / 迁移） │
└───────────────────────────┴─────────────────────────────┘
```

## 2. Rust 核心模块

| 模块 | 职责 |
| --- | --- |
| `tile.rs` | `TileData` 256×256 预乘 RGBA 像素瓦片与坐标键；`Arc<TileData>` 共享实现写时复制。 |
| `impasto.rs` | v1.0 FR-1001：`ImpastoGlobalSettings`（enabled/depth_scale/glossiness/azimuth/elevation 校验与光照向量）、`ImpastoHeightTile`（256² f32 高度、f16 编解码、revision）、厚涂 dab 与画刀压平/单侧脊线、CPU 版 Sobel + Blinn-Phong 光照参考实现。 |
| `document.rs` | `Document` 文档模型：图层列表（自底向上，索引 0 为背景，最多 50 个绘制图层，支持 4096² 画布）、绘制、结构化图层操作、混合模式合并、剪贴蒙版（`set_layer_clipped` / `clipping_base_index` / 15 层链上限 / 移动删除自动解除）、厚涂笔画与高度撤销捕获、合成 `composite_layers_rgba`、缩略图 `render_layer_thumbnail_argb`。 |
| `layer.rs` | `Layer` 元数据、`BlendMode` 枚举（Normal=0 … Saturation=12）。 |
| `blend.rs` | 13 种混合模式纯函数参考实现，与 GLSL 片元着色器逐条公式一致。 |
| `brush.rs` / `brush_preset.rs` | 工具类型、笔触点、8 种参数化预设，CPU 光栅化（压感、硬度、流量、湿边、颗粒、DstOut 擦除）。 |
| `flood_fill.rs` | 跨瓦片扫描线填充，支持容差、全层参考与 3×3 抗锯齿边缘。 |
| `history.rs` | v1.0 FR-1003：250 步撤销/重做；最新 20 步常驻内存，更早快照经 `DiskSpillManager` 后台 I/O 以 `bincode + lz4_flex` 写入 `undo_spill/step_XXXX.bin` 并按需预取恢复；空闲磁盘 <150MB 自动降为 30 步上限；关闭工程清理所有溢出文件。 |
| `stabilizer.rs` / `viewport.rs` | 虚拟弹簧 + EMA 防抖；缩放/平移/旋转视口与坐标变换。 |
| `engine.rs` | 单线程命令循环（`EngineCmd`），管理文档、历史、预览状态、GPU 脏瓦片、自动保存、内容版本号 `contentRevision` 与 UI JSON 快照。 |
| `renderer.rs` | Android 专用 EGL/GLES 3.2 渲染器：瓦片纹理图集/缓存、混合模式 Ping-Pong A/B FBO 管线、棋盘格透明背景、画布显示与取色；v1.0 新增 GL_R16F 高度瓦片缓存、RGBA16F 全屏高度场累积 FBO、`ImpastoLighting.frag` 光照后处理阶段，以及剪贴蒙版所用的基底 alpha 副本 FBO 与混合着色器 `uMaskMode`（纹理/常量 alpha 遮罩）。 |
| `project_v2.rs` / `project.rs` / `psd.rs` | `.coniproj` v4 工程读写与 v1/v2/v3 旧版只读迁移（追加剪贴标记、厚涂设置与 f16+LZ4 高度瓦片流）、旧版 `CONI`/PNG、PSD 导入导出。 |
| `jni_bridge.rs` | 所有 `native*` JNI 导出：生命周期、触摸、视口、笔刷、图层、工程、导出等。 |

## 3. 引擎线程与状态同步

- Kotlin 侧通过 JNI 将命令发送到 Rust 引擎命令循环；需要返回值的命令（如新建图层、缩略图、取色、撤销/重做）通过 `crossbeam-channel` reply 同步等待。
- UI 通过 `nativeGetStateJson()` 获取 `UiSnapshot` JSON（画布尺寸、工具、进行中的图层、消息队列、图层数组等）。`EngineController.refresh()` 在每个命令 wrapper 后立即调用，Compose 侧另有周期性轮询。
- 图层快照自顶向下输出（`layers[0]` 为最上层），每层包含 `id/name/isVisible/isLocked/opacity/solidColor/isBackground/selected/tileCount/blendMode/alphaLocked/contentRevision`。
- `contentRevision` 在笔画结束、油漆桶填充、清空、合并、复制、底色切换等改变像素内容时递增，UI 图层缩略图以 `layer.id + contentRevision` 为 key 异步重绘。

## 4. 渲染管线（OpenGL ES 3.2）

1. **Stage 1**：将背景纸层（或透明底）渲染到纹理 A。
2. **Stage 2**：按自底向上顺序遍历可见绘制图层，每层用 GLSL 混合着色器（与 `blend.rs` 相同公式）将当前合成结果与图层瓦片纹理混合到另一张 Ping-Pong 纹理（A↔B）；`front_is_b` 跟踪当前最终合成位于哪张纹理。
3. **Stage 3**：将最终合成纹理绘制到屏幕，叠加透明棋盘格并应用视口变换；v1.0 启用厚涂光照且存在高度瓦片时，改为经 `ImpastoLighting.frag` 对最终合成做 Sobel 法线光照与高光后处理再输出。

瓦片按需上传并缓存为 GL 纹理；图层结构、隐藏或合并等变化会触发 GPU 缓存失效。混合模式预览（`PreviewLayerBlendMode`）直接修改文档内图层的当前模式并重绘，取消时通过快照恢复，确认时才写入历史。

## 5. 图层与历史模型

- 文档 `layers` 自底向上：索引 0 为锁定的背景纸层；绘制图层最多 50 个（v1.0 FR-1004）。
- 图层列表 UI 自顶向下展示，显示索引与文档索引换算为 `docIndex = layers.size - 1 - displayIndex`；`MoveLayer` 使用文档索引，背景层不可移动、不可拖到其下方。
- 合并与混合合成遵循预乘 Alpha；向下合并校验下方不是背景/隐藏层，结果烘焙为正常模式、不透明度 1、未 Alpha 锁定。
- 结构操作与笔画共享同一个 History 栈，250 步上限（v1.0 FR-1003）；最新 20 步热保存在内存，更早快照由后台 I/O 线程溢出到私有缓存 `undo_spill/` 并通过单条预取缓存保证冷恢复 <15ms；空闲磁盘 <150MB 时动态降为 30 步；工程关闭时清理溢出文件。低内存回调会压缩历史并释放 GPU 缓存。

## 6. Android UI 层

- `MainActivity` 负责窗口、存储目录注入、崩溃恢复（存在 session 时直接重开上次工程）与生命周期保存。
- `CompactPainterScreen`（宽度 < 600dp）使用底部图层抽屉；`TabletPainterScreen` 使用常驻右侧 280dp 图层面板。
- `Controls.kt` 包含 `LayerPanel`：缩略图、混合模式下拉、拖拽排序、快捷胶囊（含 `[剪贴蒙版 ↳]` 与 `(x/50)` 计数）、双指 Alpha 锁/剪贴手势、剪贴层 16dp 缩进与 ↳ 标记、选中层不透明度滑块与背景纸层底色行。
- `ImpastoPanel.kt`（`ImpastoLightingPanel`）为 v1.0【厚涂光照 💡】控制台：可拖动虚拟光照球（中心 85°、边缘 15°、圆周方位角）、启用开关、高度深度 0~2 与光泽度 5%~100% 滑杆；平板端为可停靠/可分离浮动面板，手机端为底部抽屉。
- `PainterSurfaceView` 承载 EGL Surface 与触摸事件；`Magnifier`、`ColorPicker`、`StabilizerPreview`、`GalleryScreen` 等为独立 Compose 组件。


## v0.7 笔刷系统与 GPU 实例化

- `brush_studio.rs`：35 款内置 `BrushDescriptor`（8 大分类）、`DynamicMapping` 五维映射、Xoshiro256++ 确定性 `V07StrokeGenerator`、程序化/自定义 256² 单通道笔尖纹理注册表、128×128 波形 PNG 缩略图缓存（并行预热）、`BrushLibrary` 原子持久化与 `.conibrush` LZ4+CRC32 笔刷包编解码。
- `document.rs`：v0.7 笔画走独立 `begin_stroke_v07` / `stamp_v07_dab` 路径（旋转椭圆笔尖、纹理采样、湿边、纸纹模式 0 高度裁剪/1 正片叠底、色彩抖动、橡皮 DstOut、Alpha 锁定与撤销瓦片），与旧版 8 预设共享同一文档/历史模型。
- `engine.rs`：新增 v0.7 `EngineCmd`、`brush_library.json` 生命周期与防抖原子保存、`v07Active`/`activeBrushUuid`/`brushLibraryVersion` 状态字段。
- `renderer.rs`：`InstancedDabBatcher` 以单次 `glDrawArraysInstanced` 绘制预测笔画（每实例 36 字节，单帧上限 1500 dabs），仅渲染临时预测层，不写入瓦片或撤销历史。
- Android：`BrushStudio.kt` 提供笔刷库（分类导航 + 波形卡片 + 分组拖拽 + `.conibrush` 分享/导入）与笔刷工坊（六维页签、实时试画板、手机全屏/平板对话框）。


## v1.0 厚涂光照、剪贴蒙版与工程格式 v4

### FR-1001 厚涂（Impasto）管线
- 高度与颜色分离：每个 `Layer` 拥有稀疏 `impasto_tiles: HashMap<TileCoord, Arc<ImpastoHeightTile>>`，仅当笔刷 `impasto_depth > 0` 且画布设置启用时才在落笔处懒分配 256×256 高度瓦片（f16 每瓦片 128KB）。
- 笔刷库：`BrushDescriptor.impasto_depth`（0~2 归一化增益）随笔刷库与 `.conibrush` 持久化，`PACK_VERSION = 3`，保留 v1/v2 笔刷包读取路径；内置 `厚涂猪鬃刷`（oil-16）、`金属画刀（Palette Knife）`（oil-19，flatten 模式）及油画/粉彩厚涂笔刷。
- CPU 光栅化：`apply_height_dab_pixel` 沿形状轮廓叠加高度；画刀按覆盖度压平原有高度并在刀锋 +u 单侧堆出高光脊线，随角度旋转；笔画结束与撤销/重做在 `UndoStep.impasto_modified` 中交换高度瓦片前后快照。
- GPU 渲染：每层高度瓦片以 `GL_R16F` 缓存（按 `layer_id + coord + revision` 失效），逐瓦片把 `height * coverageAlpha` 累积到屏幕尺寸 `RGBA16F` 高度场 FBO；Stage 3 在启用光照且存在高度瓦片时切换为 `ImpastoLighting.frag`：
  - 3×3 Sobel 梯度重建法线 `normalize(vec3(-dX * depth, -dY * depth, 1))`；
  - `diff = clamp(dot(normal, lightDir), 0.35, 1.15)`；
  - `specPower = mix(8.0, 96.0, glossiness)`，`spec = pow(max(dot(normal, halfVec), 0.0), specPower) * glossiness * 0.65`；
  - `litRgb = baseColor.rgb * diff + vec3(spec) * baseColor.a`；alpha ≤ 1e-4 直接透传。
- 设置：`ImpastoGlobalSettings` 默认 enabled=true、depth_scale=1.0、glossiness=0.45、azimuth=135°、elevation=55°；校验范围 depth 0~2、gloss 0.05~1.0、azimuth 0~360、elevation 15~85。CPU 参考实现 `compute_lighting_map` / `apply_impasto_lighting_rgba` 与 Shader 公式逐项一致。

### FR-1002 剪贴蒙版
- `Layer.is_clipped` 标记；合成时剪贴图层锁定到下方最近非剪贴基底图层的 alpha（`src *= base.a`），仍使用自己的混合模式与不透明度。
- 基底隐藏/不透明度为 0 时剪贴层同步隐藏；基底为背景纸层时使用背景色 alpha * 不透明度作为遮罩。
- 剪贴链最多 15 层（`set_layer_clipped` 校验，超限拒绝）；移动非剪贴基底离开原位置时自动解除上方连续剪贴子层；删除基底同样自动解除；所有变更进入 History（`HistoryOp::LayerClipped` 与图层树快照）。
- 渲染器：Stage 2 为存在剪贴子层的基底复制一份屏幕空间 alpha 到 `base_fbo`，混合着色器扩展 `uMaskMode`（0=无遮罩、1=纹理 alpha、2=常量 alpha）并延后按预乘方式缩放 `src`。
- UI：图层面板剪贴行缩进 16dp + ↳ 标记 + “剪贴蒙版”徽标，快捷胶囊 `[剪贴蒙版 ↳]`，双指右滑在 Alpha 锁已开启时切换剪贴（否则切换 Alpha 锁）。

### FR-1003 磁盘溢出撤销历史
- `History` 容量 `MAX_UNDO_STEPS = 250`、`HOT_UNDO_STEPS = 20`、`LOW_DISK_CAP_STEPS = 30`、阈值 150MB。
- 溢出目录由 `History::set_spill_dir` / `attach_spill_for_storage(storage_dir)` 绑定到工程私有缓存 `undo_spill/`，文件名 `step_XXXX.bin`，内容为 `lz4_flex::compress_prepend_size(bincode(op))`。
- 每次溢出写入由独立后台线程落盘并预热单条预取缓存；冷撤销/重做读取预取缓存或等待对应写入完成，再解压反序列化，保持严格栈序。
- 关闭工程（`CloseProject` / `Shutdown`）调用 `cleanup_spill_files` 清理所有溢出文件；`nativeGetUndoRedoHistoryCount` 返回 `[undoDepth, redoDepth]`。

### FR-1004 50 图层、4K 与 .coniproj v4
- `MAX_DRAW_LAYERS = 50`；画布尺寸上限 4096×4096；表层面板显示 `(drawLayerCount/50)`。
- `.coniproj` 版本 4：更新 `ProjectMeta`/`LayerMeta`，RGBA 瓦片流后追加 `u32 impasto_tile_count` 与若干 `(layer_id, x, y, u32 len, lz4(f16 高度字节))`；旧版本文件读取使用独立影子结构体，保存时才无损升级为 v4。
- 新增 JNI：`nativeSetImpastoGlobalSettings`、`nativeSetLayerClipped`、`nativeGetUndoRedoHistoryCount`，由 `EngineController` 封装并驱动 Compose 状态。
