# Changelog

## v1.0.3

- **FR-1031 视口旋转换算与侧锋方位角补偿**：新增 `Viewport::screen_to_canvas_sample` 与 `TransformedSample`，在平移/缩放/旋转逆变换的同时将屏幕方位角补偿为画布方位角 `(azimuth - rotation).rem_euclid(TAU)`；笔刷尺寸保持画布逻辑像素，不受屏幕 DPI 影响。
- **FR-1031 手写笔时间戳与防抖归一化**：批量采样入口新增时间戳单调性校验（兼容 6/7 float 旧/新封包），过滤倒退与重复点；`StrokeStabilizer` 引入真实 `dt`（1–50ms 夹取）与 60Hz 归一化子步插值，使 60Hz/120Hz 屏幕的平滑轨迹与收笔渐尖长度一致。
- **FR-1032 跨 256×256 瓦片无缝光栅化**：Dab 受影响瓦片范围改用 `div_euclid(256)` 的精确 AABB；瓦片局部坐标统一映射为全局像素中心，纸纹采样全部基于全局世界坐标，消除跨瓦片接缝与亚像素台阶。
- **FR-1032 预乘 RGBA 与低流量叠加修复**：普通画笔、水墨/水彩沉积、混色/厚涂及 Alpha 锁定写入统一钳制 `r,g,b <= a`，修复半透明笔刷低流量多次叠加的发黑/灰边现象。
- **FR-1033 预测渲染与落盘公式同源化**：`InstancedDabBatcher` 对齐 36 字节 `DabInstance` 布局（`center`/`radii`/`angle`/`hardness`/`flow`/`color_rgba8`/`flags_grain`），CPU 与 GLSL 统一使用 `falloff = 1.0 - smoothstep(hardness * 0.98, 1.0, d)`，普通/橡皮 FBO 混合分别保持预乘 SrcOver 与 DstOut。
- **FR-1034 笔刷工坊与主画布单一数据源同步**：新增 `EngineCmd::UpdateActiveBrush` 与 JNI `nativeUpdateActiveBrushJson`，笔刷工坊修改任意六维参数、混色/水彩/厚涂开关、面板完成或取消时实时同步激活笔刷、笔刷库、纸纹/柳叶/GPU 参数缓存，消除“预览已改、主画布仍旧”的不一致。
- **FR-1035 试画板 vs 主画布回归测试套件**：新增 `core/tests/preview_canvas_parity.rs`，覆盖基础圆笔、2B 侧锋铅笔、颗粒水彩、半透明喷枪、厚涂猪鬃刷，在 100%/0° 试画板与 150%/37°、跨 4 块 256×256 瓦片主画布间执行逆变换逐像素比对，最大 RGBA 误差 ≤ 2。
- **兼容性与版本**：`.coniproj`（v4）与 `.conibrush` 二进制布局保持不变；应用 versionCode 13 / versionName `1.0.3`，Rust crate 版本 `1.0.3`。

## v1.0.2

- **FR-WL01 柳叶笔（Lasso Fill / Willow Leaf）实时闭合区域绘制**：任意姿态或徒手闭合轮廓在抬手时一次性反走样填充到当前图层，并作为单个写时复制（COW）撤销/重做记录提交；落笔拖动期间仅生成实时预览，不修改图层瓦片。
- **FR-WL02 双模式轮廓生成**：模式 A（`LassoEnvelope`）以平滑后的手势轮廓直接闭合；模式 B（`PressureProfile`）沿压感骨架生成“尖—宽—尖”对称/非对称柳叶包络，支持压力动态宽度与首尾渐尖。
- **FR-WL03 Brush Studio 独立参数与内置预设**：新增第 8 个【柳叶】页签，可启用柳叶笔并调节 `fill_mode`、`winding_rule`（NonZero / EvenOdd）、`max_width_px`、`taper_sharpness`、`contour_smooth`、`edge_feather_px`（0–20px），最小触发位移 <3px 自动丢弃；新增内置预设 `经典柳叶剪影笔`、`发丝精细柳叶笔`、`水墨飞白柳叶笔`（水墨分类）与 `柳叶橡皮`（橡皮分类）。
- **FR-WL04 画布能力联动**：柳叶填充遵循既有 Alpha 锁、剪贴蒙版、纸纹颗粒与厚涂高度通道；4× SSAA 覆盖率光栅化保证柔顺边缘，支持可分离盒式羽化。
- **FR-WL05 柳叶橡皮**：抬手时对闭合区域执行 Destination-Out 透明擦除；Alpha 锁定时安全无操作，预览以半透明高亮显示。
- **兼容性与接口**：新增 JNI `nativeSetWillowBrushParams`，笔刷描述符 JSON 追加 `willow` 块（旧 JSON 缺省自动禁用）；`.conibrush` 笔刷包升级为 v4，仍无损兼容导入 v1/v2/v3 旧包；应用 versionCode 12 / versionName `1.0.2`，Rust crate 版本 `1.0.2`。

## v1.0.1

- **左侧工具栏横向调节**：平板/手机左侧的 大小 / 透明（混色时为力度）/ 防抖 改为点击按钮后弹出横向拖动条（最小宽度为屏幕宽度的 35%），移除原竖向滑杆；拖动按整数像素/整数百分比量化，画笔大小范围扩展至 1–300px（1px 步进，非线性映射 0–50%→1–30px、50–100%→30–300px），透明度与防抖按 1% 步进；弹窗打开时实时显示 1:1 笔尖预览并阻挡画布触摸。
- **左侧工具栏滚动与紧凑布局**：工具栏支持纵向滚动，并在顶部/底部各增加向上/向下滚动按钮（不可滚动方向自动禁用并淡化）；左侧工具按钮与参数按钮尺寸缩小至原来的 75%。
- **核心与接口**：Rust 核心笔刷直径上限同步提升至 300px（`brush.rs`、`brush_preset.rs`、`engine.rs`），滑块映射及相关测试同步更新；应用 versionCode 11 / versionName `1.0.1`，Rust crate 版本 `1.0.1`。

## v1.0.0

- **FR-1001 厚涂 Impasto 独立高度通道**：油画厚涂/粉彩/画刀笔刷拥有与 RGBA 分离的高度瓦片（256×256 GL_R16F，f16 每瓦片 128KB，仅厚涂笔刷懒分配；新增 `impasto_depth` 字段并随笔刷库持久化，笔刷包升级 PACK_VERSION 3 且兼容读取 v1/v2 包）。内置 `厚涂猪鬃刷`（oil-16）、`金属画刀（Palette Knife）`（oil-19）等厚涂笔刷；画刀压平并重塑原有起伏，在单侧留下高光脊线。
- **FR-1001 厚涂光照**：GPU 高度累积到 RGBA16F 屏幕高度场，`ImpastoLighting.frag` 以 3×3 Sobel 重建法线并计算 Blinn-Phong：`clamp(dot(normal, lightDir), 0.35, 1.15)`、`specPower = mix(8, 96, glossiness)`、`spec = pow(max(dot(normal, halfVec), 0), specPower) * glossiness * 0.65`，`litRgb = baseColor.rgb * diff + vec3(spec) * baseColor.a`，alpha ≤ 1e-4 原样通过；新增【厚涂光照 💡】浮动面板（平板可分离停靠/浮动，手机底部抽屉），含可拖动虚拟光照球（中心=85° 仰角、边缘=15°、圆周=方位角）、高度深度 0~2 与光泽度 5%~100% 滑杆，拖动实时重绘。
- **FR-1002 剪贴蒙版**：`Layer.is_clipped` 按 Photoshop 语义锁定到下方最近的非剪贴基底图层 alpha（`out_rgba *= base.a`），保留自身混合模式与不透明度；基底隐藏时同步隐藏；最多 15 层链式剪贴；移动基底离开时自动解除上方连续剪贴图层，删除基底同样自动解除；图层面板 16dp 缩进与 ↳ 标记、`[剪贴蒙版 ↳]` 胶囊、双指右滑（已开启 Alpha 锁时切换剪贴，否则切换 Alpha 锁）；全链操作进入撤销/重做。
- **FR-1003 磁盘溢出撤销/重做**：历史容量提升至 250 步（移除 20 步上限）；最新 20 步常驻内存，更早快照由后台 I/O 线程以 `bincode + lz4_flex` 溢出到私有缓存 `undo_spill/step_XXXX.bin`；后台预取使冷恢复 <15ms；热内存占用 ≤40MB；空闲磁盘 <150MB 时动态降为 30 步上限；关闭/切换工程时清理全部溢出文件并保留顺序恢复。
- **FR-1004 50 图层与 4K 商用工程**：绘制图层上限提升至 50（界面显示 `(x/50)`），支持 4096×4096 画布；`.coniproj` 升级为 **v4**：`LayerMeta` 追加 `is_clipped`/`impasto_tile_count`，`ProjectMeta` 追加 `impasto_settings`，RGBA 瓦片流后追加高度瓦片流（f16 + LZ4）；仍只读兼容 v1/v2/v3 与旧版 v0.1 `CONI` 工程，仅在保存时无损迁移；PSD 导入/导出、复制与缩略图路径保持兼容。
- **接口与版本**：新增 JNI `nativeSetImpastoGlobalSettings`、`nativeSetLayerClipped`、`nativeGetUndoRedoHistoryCount`；应用 versionCode 10 / versionName `1.0.0`，Rust crate 版本 `1.0.0`。

## v0.9.0

- **FR-901 5 款真实水彩笔刷**：内置 `湿润晕染 Wet Wash`、`水痕洗染 Fringe Brush`、`盐粒结晶 Salt Texture`、`干刷飞白 Dry Brush`、`清水稀释 Clear Water`（纯水膜、不沉积颜料），位于笔刷库既有“水彩”分类。
- **FR-902 实时水分扩散物理**：参数 `wetness` 0.05~1.0、`diffusion_speed` 0~1、`fringe_intensity` 0~1、`paper_absorbency` 0.1~1.0、`pigment_density` 0.1~1.0；水流沿 v0.6 纸纹高度场优先渗入纸谷，湿区颜料混入既有湿场；湿边界蒸发加速 1.8×并回吸悬浮颜料形成边缘沉淀（+20%~45%）；自然蒸发约 12~25 秒（随吸水率变化），吹干后以预乘透明罩染叠加到干颜料。
- **FR-903 湿润层模拟与自动固化**：仅活跃湿瓦片参与模拟（`dry_tiles` + `water_map` + 预乘 `wet_pigment`，活跃湿瓦片上限 24，最早瓦片优先加速固化）；图层切换、结构操作与工程保存自动固化湿态并保持 `.coniproj` v3 向后兼容；进行中的湿扩散撤销会直接取消模拟并恢复笔画前快照，无残留。
- **水彩界面**：工具栏参数胶囊 [水量][扩散][边缘沉淀][吹干画布💨]、实时物理参数滑杆、自动提示“新建水彩层（💧）”、图层菜单入口与 `💧湿润流动中` / `☀已干燥固化` 状态徽标；一键吹干带 300ms 暖风扫光，手机底部 5 款真实水彩笔刷面板，平板顶栏显示水量/扩散/沉淀/吹干。
- **接口与版本**：新增 JNI `nativeAddWatercolorLayer`、`nativeSetWatercolorParams`、`nativeSetWatercolorParamsFull`、`nativeDryActiveWatercolorLayer`、`nativeDryAllWatercolorLayers`、`nativeIsLayerWet`、`nativeIsWatercolorLayer`、`nativeSelectWatercolorBrush`；应用 versionCode 9 / versionName `0.9.0`。

## v0.8.0

- **FR-801 涂抹与混色器**：新增 6 款混色器预设（只加水、柔和涂抹、粗毛刷推色、颗粒融合、刮刀涂抹、手指晕染）；工具栏独立 [混色器] 入口 + 6 款抽屉，混色时第二个滑杆变为 **混色力度 1%~100%**；引擎新增 `Tool::Blender`（toolType 4）与 `BrushReservoir` 首笔拾色储色器，笔尖首次落点即从画布吸取颜料，随后按 `pickup_drag` 拖拽颜料并叠加前景色。
- **FR-802 混色物理**：`BrushBlendParams`（补水率 0~1、颜料流失 0~1、拖拽取样 0.50~0.99、取样所有图层），笔刷工坊新增第 7 个 **[混色]** 页签（滑块 + 取样开关 + 红蓝双色试画板）；所有参数随 `brush_library.json` 与 `.conibrush` 持久化，旧版文件缺失字段时按默认值无损迁移（包版本升到 2，仍可读 v1 包）。
- **FR-803 跨瓦片混色与安全**：采样走双线性跨瓦片查询，画布边缘按边缘像素钳制（不出现黑边）；笔画开始时冻结读取快照（单层 Arc 克隆 / 多层 `SampleAllLayersCache`），不读取本次笔画自身的写入；预乘 alpha 混合避免透明边缘发黑；Alpha 锁定下混色只改 RGB、不越界新增像素；混色笔画逐步直绘并完整进入撤销/重做。
- **接口与版本**：新增 JNI `nativeSelectBlenderPreset`、`nativeSetBrushBlendParams`、`nativeSetBrushBlendEnabled`、`nativeSetBlenderStrength`；应用 versionCode 8 / versionName `0.8.0`。

## v0.7.0

- **FR-701 笔刷库**：内置 35 款笔刷（素描 5、水墨 5、水彩 5、油画 5、粉彩 5、喷枪 4、特效 4、橡皮 2），完整六维 `BrushDescriptor` 参数；支持 8 大分类导航 + 波形缩略图卡片、复制/自定义分组、长按拖拽跨分组、分组导出；内置笔刷可编辑并显示橙色修改标记、不可删除、一键重置出厂；独立 `brush_library.json` 原子持久化（失败时内存回退且不覆盖损坏文件）。
- **FR-702 笔刷工坊**：左侧 `[笔尖][路径][动态][纸纹][湿边][色彩]` 纵向页签 + 右侧波形/滑块；顶部 110–140dp 实时压感/速度/倾斜试画板（保留历史试画轨迹、支持一键 `清空试画`）；Xoshiro256++ 确定性随机；`DynamicMapping` 压力/速度/倾斜/随机/最低值映射；`[重置]`/`[完成]`/`[取消]`、橙色修改标记；手机全屏编辑、平板对话框。
- **FR-703 自定义笔尖与渐尖**：从相册或当前画布导入笔尖图片，自动亮度映射（白=墨、黑=透明）、3×3 边缘柔化、双线性缩放至 256×256 单通道纹理，支持一键反相与 256px 自定义笔尖导出；`taper_start`/`taper_end` 起收笔渐尖。
- **FR-704 `.conibrush` 笔刷包**：`CONIBRSH` 头部 + 版本 + 数量 + LZ4 压缩 payload（`BrushDescriptor`、128×128 波形 PNG 缩略图、去重 256×256 自定义笔尖纹理表）+ CRC32 校验；单支/分组导出与 Android 分享面板，FileProvider + VIEW/SEND Intent 打开导入安装；损坏/不兼容文件在内存校验失败后不污染笔刷库。
- **GPU 实例化渲染**：新增 `InstancedDabBatcher`，单次 `glDrawArraysInstanced` 绘制预测笔画实例（36 字节/实例），橡皮自动切换 `GL_ZERO, GL_ONE_MINUS_SRC_ALPHA` 混合，单帧动态上限 1500 dabs；预测笔画仍与 CPU/瓦片权威光栅化及撤销历史完全隔离。
- **纸纹联动**：`grain_blend_mode` 支持 0=高度裁剪、1=正片叠底，与 v0.6 世界坐标纸纹 UV 系统统一采样；新增湿边强度/宽度与色相/饱和度/明度抖动。
- **性能与接口**：100 支笔刷（35 内置 + 65 自定义）与波形预览冷加载 <180ms、切换 <5ms；新增 v0.7 JNI 接口（选择/读取全部笔刷与分组 JSON、读取/更新描述符、复制、重置、删除、自定义笔尖导入、笔刷包导出/导入、分组增删改与移动）；应用 versionCode 7 / versionName `0.7.0`。

## v0.6.0

- **FR-601 纸纹系统**：内置 15 款 512×512 单通道（GL_R8）无缝高度图纸纹（冷压/热压水彩纸、细纹素描纸、粗糙炭笔纸、亚麻画布、和纸、棉浆纸等），按需懒生成与上传，当前纸纹显存占用 ≤256KB；纸纹卡片网格带灰度浮雕缩略图，一键切换，旧笔画像素视为已干燥不受切换影响。
- **FR-602 纸纹控制台**：新增 `PaperConfig`（缩放 0.25–4.0、对比度 0.1–2.0、亮度偏移 -0.5–0.5、旋转 0–360°、凹凸反转、纸纹微浮雕开关）与 `BrushGrainParams`（纸纹穿透开关、穿透强度、压感联动）；铅笔/水彩默认开启 0.55 穿透，G 笔默认关闭；控制台顶部 120dp 实时墨水微粒预览（25%/55%/90% 三档压力，随参数 60fps 重绘），手机端为底部抽屉，平板端为可拖出/吸附停靠的可分离浮动面板，顶部工具栏显示当前纸纹名称。
- **FR-603 物理纸纹算法**：以世界坐标 UV（`world_to_paper_uv`）跨瓦片连续采样，CPU 光栅化与预测笔画着色器采用同一物理阈值模型 `threshold = 1 - effectiveInk`、`smoothstep(threshold-0.15, threshold+0.15, h)`、`effectiveInk = clamp(grainPenetration * mix(1, pressure, pressureToGrain), 0.02, 1)`，轻压仅挂住纸峰、重压填满纸谷；每支画笔独立记忆纸纹参数并随 `brush_presets.json` 向后兼容保存。
- **FR-604 自定义纸纹与 v0.6 工程格式**：可从相册选择照片，降采样 512²、灰度、高通滤波、64px 边缘对称融合生成无缝高度图，导入后自动生成卡片并立即应用；转换 PNG 经 JNI 导入，独立缓存原子写入 `custom_paper_v1.raw`。`.coniproj` 升级为 **v3**：在 32 字节头部后追加 `PaperConfig` 块与可选内嵌 LZ4 压缩 512² 高度图；仍只读兼容 v0.1–v0.5 工程（缺失纸纹默认“细纹素描纸”），仅在首次保存时无损升级。
- **纸纹微浮雕**：背景纸面由 GPU 着色器按约 3% 法线差异叠加微浮雕（透明 PNG 导出自动忽略），可在纸纹面板开关。
- 新增 JNI 接口：`nativeSetActivePaper`、`nativeUpdatePaperParams`、`nativeSetBrushGrainParams`、`nativeImportCustomPaper`，以及辅助预览/缩略图接口 `nativeRenderPaperThumbnail`、`nativeRenderPaperPreview`。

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
