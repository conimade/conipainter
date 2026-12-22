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
| `document.rs` | `Document` 文档模型：图层列表（自底向上，索引 0 为背景）、绘制、结构化图层操作、混合模式合并、合成 `composite_layers_rgba`、缩略图 `render_layer_thumbnail_argb`。 |
| `layer.rs` | `Layer` 元数据、`BlendMode` 枚举（Normal=0 … Saturation=12）。 |
| `blend.rs` | 13 种混合模式纯函数参考实现，与 GLSL 片元着色器逐条公式一致。 |
| `brush.rs` / `brush_preset.rs` | 工具类型、笔触点、8 种参数化预设，CPU 光栅化（压感、硬度、流量、湿边、颗粒、DstOut 擦除）。 |
| `flood_fill.rs` | 跨瓦片扫描线填充，支持容差、全层参考与 3×3 抗锯齿边缘。 |
| `history.rs` | 20 步撤销/重做，每个条目保存受影响瓦片的 Arc 替换前后值及图层元数据。 |
| `stabilizer.rs` / `viewport.rs` | 虚拟弹簧 + EMA 防抖；缩放/平移/旋转视口与坐标变换。 |
| `engine.rs` | 单线程命令循环（`EngineCmd`），管理文档、历史、预览状态、GPU 脏瓦片、自动保存、内容版本号 `contentRevision` 与 UI JSON 快照。 |
| `renderer.rs` | Android 专用 EGL/GLES 3.2 渲染器：瓦片纹理图集/缓存、混合模式 Ping-Pong A/B FBO 管线、棋盘格透明背景、画布显示与取色。 |
| `project_v2.rs` / `project.rs` / `psd.rs` | `.coniproj` 工程读写与旧版迁移、旧版 `CONI`/PNG、PSD 导入导出。 |
| `jni_bridge.rs` | 所有 `native*` JNI 导出：生命周期、触摸、视口、笔刷、图层、工程、导出等。 |

## 3. 引擎线程与状态同步

- Kotlin 侧通过 JNI 将命令发送到 Rust 引擎命令循环；需要返回值的命令（如新建图层、缩略图、取色、撤销/重做）通过 `crossbeam-channel` reply 同步等待。
- UI 通过 `nativeGetStateJson()` 获取 `UiSnapshot` JSON（画布尺寸、工具、进行中的图层、消息队列、图层数组等）。`EngineController.refresh()` 在每个命令 wrapper 后立即调用，Compose 侧另有周期性轮询。
- 图层快照自顶向下输出（`layers[0]` 为最上层），每层包含 `id/name/isVisible/isLocked/opacity/solidColor/isBackground/selected/tileCount/blendMode/alphaLocked/contentRevision`。
- `contentRevision` 在笔画结束、油漆桶填充、清空、合并、复制、底色切换等改变像素内容时递增，UI 图层缩略图以 `layer.id + contentRevision` 为 key 异步重绘。

## 4. 渲染管线（OpenGL ES 3.2）

1. **Stage 1**：将背景纸层（或透明底）渲染到纹理 A。
2. **Stage 2**：按自底向上顺序遍历可见绘制图层，每层用 GLSL 混合着色器（与 `blend.rs` 相同公式）将当前合成结果与图层瓦片纹理混合到另一张 Ping-Pong 纹理（A↔B）；`front_is_b` 跟踪当前最终合成位于哪张纹理。
3. **Stage 3**：将最终合成纹理绘制到屏幕，叠加透明棋盘格并应用视口变换。

瓦片按需上传并缓存为 GL 纹理；图层结构、隐藏或合并等变化会触发 GPU 缓存失效。混合模式预览（`PreviewLayerBlendMode`）直接修改文档内图层的当前模式并重绘，取消时通过快照恢复，确认时才写入历史。

## 5. 图层与历史模型

- 文档 `layers` 自底向上：索引 0 为锁定的背景纸层；绘制图层最多 30 个。
- 图层列表 UI 自顶向下展示，显示索引与文档索引换算为 `docIndex = layers.size - 1 - displayIndex`；`MoveLayer` 使用文档索引，背景层不可移动、不可拖到其下方。
- 合并与混合合成遵循预乘 Alpha；向下合并校验下方不是背景/隐藏层，结果烘焙为正常模式、不透明度 1、未 Alpha 锁定。
- 结构操作与笔画共享同一个 History 栈，20 步上限；低内存回调会压缩历史并释放 GPU 缓存。

## 6. Android UI 层

- `MainActivity` 负责窗口、存储目录注入、崩溃恢复（存在 session 时直接重开上次工程）与生命周期保存。
- `CompactPainterScreen`（宽度 < 600dp）使用底部图层抽屉；`TabletPainterScreen` 使用常驻右侧 280dp 图层面板。
- `Controls.kt` 包含 `LayerPanel`：缩略图、混合模式下拉、拖拽排序、快捷胶囊、双指 Alpha 锁手势、选中层不透明度滑块与背景纸层底色行。
- `PainterSurfaceView` 承载 EGL Surface 与触摸事件；`Magnifier`、`ColorPicker`、`StabilizerPreview`、`GalleryScreen` 等为独立 Compose 组件。


## v0.7 笔刷系统与 GPU 实例化

- `brush_studio.rs`：35 款内置 `BrushDescriptor`（8 大分类）、`DynamicMapping` 五维映射、Xoshiro256++ 确定性 `V07StrokeGenerator`、程序化/自定义 256² 单通道笔尖纹理注册表、128×128 波形 PNG 缩略图缓存（并行预热）、`BrushLibrary` 原子持久化与 `.conibrush` LZ4+CRC32 笔刷包编解码。
- `document.rs`：v0.7 笔画走独立 `begin_stroke_v07` / `stamp_v07_dab` 路径（旋转椭圆笔尖、纹理采样、湿边、纸纹模式 0 高度裁剪/1 正片叠底、色彩抖动、橡皮 DstOut、Alpha 锁定与撤销瓦片），与旧版 8 预设共享同一文档/历史模型。
- `engine.rs`：新增 v0.7 `EngineCmd`、`brush_library.json` 生命周期与防抖原子保存、`v07Active`/`activeBrushUuid`/`brushLibraryVersion` 状态字段。
- `renderer.rs`：`InstancedDabBatcher` 以单次 `glDrawArraysInstanced` 绘制预测笔画（每实例 36 字节，单帧上限 1500 dabs），仅渲染临时预测层，不写入瓦片或撤销历史。
- Android：`BrushStudio.kt` 提供笔刷库（分类导航 + 波形卡片 + 分组拖拽 + `.conibrush` 分享/导入）与笔刷工坊（六维页签、实时试画板、手机全屏/平板对话框）。
