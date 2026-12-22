# ConiPainter

ConiPainter 是一款面向 Android 平板与手机的手绘/绘画应用：底层为高性能 **Rust 核心引擎**（稀疏瓦片存储、EGL/OpenGL ES 3.2 渲染、JNI 桥接），上层为 **Jetpack Compose** 原生界面，支持手机底部抽屉与平板常驻右侧面板两套布局。

当前版本：**v0.7.0**（versionCode 7）。完整版本记录见 [CHANGELOG.md](CHANGELOG.md)。

---

## 功能特性

### 绘制与画笔
- 画笔（含喷枪等 8 种预设）、橡皮、油漆桶填充、吸管取色与 **ColorDrop** 拖拽倒色；同时兼容旧版 8 预设与 v0.7 笔刷库。
- **v0.7 笔刷库（FR-701）**：35 款内置笔刷（8 大分类：素描、水墨、水彩、油画、粉彩、喷枪、特效、橡皮），波形缩略图卡片、复制、自定义分组与长按拖拽移动、分组导出；内置笔刷可编辑（橙色修改标记）、不可删除、可重置。
- **v0.7 笔刷工坊（FR-702/703）**：六维参数（笔尖/路径/动态/纸纹/湿边/色彩）、顶部实时压感/速度/倾斜试画板、自定义相册/画布笔尖导入与一键反相、256² 单通道纹理、起收笔渐尖。
- **v0.7 笔刷包（FR-704）**：`.conibrush` 自包含 LZ4 + CRC32 压缩包，支持单支/分组导出、系统分享面板与 Intent 打开导入；损坏文件安全拒绝。
- **v0.7 GPU 实例化**：`InstancedDabBatcher` 单 DrawCall 渲染预测笔画（每实例 36 字节，上限 1500 dabs），橡皮自动切换 DstOut 混合。
- 笔刷/橡皮擦光栅化采用预乘 RGBA，支持压感、硬度、流量、湿边、颗粒（高度裁剪/正片叠底）、重叠加深与 DstOut 擦除。
- 防抖稳定器（虚拟弹簧 + EMA），带实时波形预览。
- 跨瓦片扫描线油漆桶：0–100% 容差、全部图层参考采样、3×3 抗锯齿边缘、瓦片快速路径。

### 画布与视口
- 2048×2048 新建画布，稀疏 256×256 瓦片存储；画布支持缩放、平移、360° 旋转与 90° 磁吸。
- 放大镜取色器、移动端/平板自适应布局、深色专业绘画主题。

### 图层系统（v0.4）
- 最多 **30 个绘制图层**（另有锁定的背景纸层，可切换纯白/米白/灰/黑等底色）。
- **13 种混合模式**：正常、正片叠底、滤色、叠加、柔光、强光、变暗、变亮、颜色减淡、颜色加深、差值、色相、饱和度；CPU 参考实现与 GLSL FBO 管线一致。
- 混合模式下拉列表滚动即实时预览，点击外部取消并恢复原模式，确认后仅产生一步撤销记录。
- **Alpha 锁定**（FR-402）：快捷胶囊开关或图层行双指右滑切换；蓝灰棋盘 + 蓝锁徽标 + 触觉/Toast 反馈；锁定后画笔、喷枪、油漆桶仅影响已有非透明像素，橡皮擦无效。
- 长按拖拽手柄排序（浮动卡片 + 阴影 + 蓝色插入线，不可拖到背景层下方）。
- 零拷贝 Arc 图层复制（Ctrl/Cmd 风格“副本”）、向下合并（烘焙精确视觉结果并重置为正常模式）、合并可见（排除背景且保留隐藏层）、清空图层。
- 内容自适应缩略图：按内容紧致裁剪居中并 4×4 超采样生成，笔画/填充后异步刷新。
- 绘制与图层结构操作共享 **20 步撤销/重做历史**。

### 手写笔与平板体验（v0.5）
- **历史采样批处理 + 运动预测**：批量上传 `MotionEvent` 历史采样与 `MotionEventPredictor` 预测点；预测笔画仅渲染到每帧清空的临时 FBO，不写入瓦片/撤销历史（FR-501）。
- **256 级贝塞尔压感曲线**：轻柔/线性/硬朗预设 + 200dp×200dp 双控制点曲线编辑器 + 压感测试绘制区；倾角 >15° 时 2B 铅笔/水彩侧锋按朝向椭圆化，0° 退化为圆头（FR-502）。
- **掌托防误触**：手写笔活动状态机与 350ms 冷却；支持智能手写笔优先/纯手写笔绘画；橡皮笔尖自动临时切换橡皮并恢复；侧键可映射临时橡皮/吸管/撤销/无（FR-503）。
- **GPU 悬浮笔尖光标**：悬停 1~15mm 显示 1:1 双色反色笔尖轮廓，倾斜时拉伸为侧锋椭圆（FR-504）。
- **可分离平板面板与全屏**：取色轮/图层面板拖出为半透明悬浮窗，靠近左右边缘 <24dp 吸附停靠；四指轻点或按钮进入 180ms 淡入淡出的纯画布全屏；支持 B/E/G/I、`[`/`]`、Ctrl+Z、Ctrl+Shift+Z、Space+拖动等键盘快捷键（FR-505）。
- 手写笔配置单独持久化到 `stylus_settings.json`（原子写入）；`.coniproj` v2 工程格式保持不变。

### 纸纹系统（v0.6）
- **15 款内置纸纹**：512×512 单通道无缝高度图（GL_R8，按需懒生成/上传，显存 ≤256KB），灰度高浮雕缩略图网格一键切换；历史笔画像素已干燥，切换纸纹只影响后续笔画。
- **纸纹控制台**：120dp 实时墨水微粒预览（25%/55%/90% 压力，60fps 重绘）、缩放/对比度/亮度/旋转滑块、凹凸反转与纸纹微浮雕开关；手机底部抽屉，平板可分离浮动面板（顶部栏显示当前纸纹名）。
- **物理纸纹穿透**：世界坐标 UV 跨瓦片连续采样，`threshold = 1 - effectiveInk` 平滑阶跃阈值模型；每支画笔独立保存纸纹开关/穿透强度/压感联动（铅笔、水彩默认开启，G 笔默认关闭）。
- **自定义纸纹**：相册照片降采样→灰度→高通→64px 边缘无缝融合生成 512² 高度图，自动生成卡片并应用；嵌入 `.coniproj` v3 并原子缓存到 `custom_paper_v1.raw`。
- **背景微浮雕**：约 3% 法线差异纸纹浮雕（可关，透明 PNG 导出忽略）。

### 工程、存储与导出
- 工程格式 `.coniproj`：v3 在 v2 基础上追加纸纹配置块与内嵌自定义纸纹高度图；只读兼容 v0.1–v0.5 的全部旧工程（缺失纸纹默认“细纹素描纸”），首次保存时无损升级，原文件不删除。
- 自动保存（防抖）+ 原子写入（`.tmp` → `fsync` → 原子重命名覆盖），应用被杀后可恢复上次画布。
- 画廊管理（重命名、复制、删除、导入/导出）。
- PNG 导出、Adobe PSD（8BPS v1，8-bit RGB/RGBA，原始与 PackBits RLE 图层）导入与分图层导出到系统 Downloads。
- 低内存时修剪撤销栈并释放 GPU 瓦片缓存；后台时同步刷盘自动保存。

---

## 技术架构

```
conipainter/
├── core/                 # Rust 核心引擎（rlib + cdylib：libconipainter_core.so）
│   ├── src/
│   │   ├── blend.rs      # 13 种混合模式 CPU 参考实现
│   │   ├── brush.rs      # 笔刷光栅化与工具定义
│   │   ├── brush_preset.rs
│   │   ├── brush_studio.rs # v0.7 35 笔刷/六维描述符/笔刷库/.conibrush
│   │   ├── document.rs   # 文档模型、图层/混合/合并/缩略图、合成
│   │   ├── engine.rs     # 引擎线程与命令队列、UI 状态快照
│   │   ├── flood_fill.rs # 扫描线填充与容差/全层采样
│   │   ├── history.rs    # 基于 Arc COW 的撤销/重做
│   │   ├── jni_bridge.rs # Android JNI 导出（仅 Android 目标）
│   │   ├── layer.rs      # Layer / BlendMode
│   │   ├── project.rs    # 旧版 v0.1 "CONI" 工程 + PNG 导出 + 原子写入
│   │   ├── paper.rs      # v0.6 纸纹：内置生成/自定义导入/UV 与物理纸纹阈值
│   │   ├── project_v2.rs # ".coniproj" v1/v2/v3 工程读写与旧版迁移
│   │   ├── psd.rs        # PSD 导入/分图层导出
│   │   ├── renderer.rs   # EGL/OpenGL ES 3.2 渲染器（仅 Android 目标）
│   │   ├── stabilizer.rs # 防抖
│   │   ├── stylus.rs     # 手写笔采样/LUT/倾斜/悬浮光标/设置
│   │   ├── tile.rs       # 256×256 预乘 RGBA 瓦片
│   │   └── viewport.rs   # 缩放/平移/旋转视口
│   └── examples/         # 离线工具示例
├── app/                  # Android Compose 应用
│   └── src/main/java/com/conipainter/app/
│       ├── MainActivity.kt
│       ├── engine/       # JNI 封装、EngineController、ProjectStore、GalleryExport
│       └── ui/           # 手机 CompactScreen、平板 TabletScreen、BrushStudio、Controls 等
├── scripts/build-rust.ps1 # 使用 NDK 交叉编译 Rust 核心并复制到 jniLibs
├── docs/                 # 架构与工程格式补充文档
├── CHANGELOG.md
└── AGENTS.md             # 项目数据安全开发规范
```

更详细的模块职责、渲染管线与线程模型见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)；工程文件二进制布局与兼容性策略见 [docs/PROJECT_FORMAT.md](docs/PROJECT_FORMAT.md)。

---

## 构建与运行

### 环境要求
- Android SDK（compileSdk 36）与 Android NDK（脚本会自动查找 `ANDROID_NDK_HOME` 或 `%ANDROID_HOME%\ndk` 下最新版本）
- JDK 17、Gradle（使用仓库自带 wrapper）
- Rust 工具链（stable）并安装 Android 目标：
  ```powershell
  rustup target add aarch64-linux-android
  ```
- 默认仅构建 `arm64-v8a`，minSdk 29，targetSdk 35

### 构建 APK
Gradle 的 `preBuild` 会自动调用 `scripts/build-rust.ps1` 编译 Rust release 库并复制到 `app/src/main/jniLibs/arm64-v8a/`：

```powershell
.\gradlew.bat assembleDebug
```

产物位于 `app/build/outputs/apk/debug/app-debug.apk`。安装到连接的设备：

```powershell
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

### 运行核心测试
Rust 单元/集成测试不依赖 Android 设备（渲染器/JNI 仅在 Android 目标编译）：

```powershell
cargo test --manifest-path core/Cargo.toml
```

测试覆盖：瓦片 COW 与撤销重做、笔刷预设/防抖/视口、油漆桶、PSD 导入导出、旧版工程迁移与原子写入、v0.4 的 13 种混合模式误差 ≤±1 校验、Alpha 锁定、30 层限制、复制/合并/排序/清空、缩略图裁剪居中、v0.5 手写笔预测/压感/掌托/设置、v0.6 的 15 款无缝纸纹、物理纸纹阈值、自定义纸纹导入与性能、`.coniproj` v1/v2/v3 兼容与读写、v0.7 的 35 笔刷配置/确定性/纸纹模式/自定义笔尖/`.conibrush` 往返与损坏隔离/100 笔刷加载性能。

---

## 数据安全规范

本项目将用户工程数据安全置于最高优先级，详细规则见 [AGENTS.md](AGENTS.md)，实现要点：

- 工程/配置文件只通过“临时文件 → 刷盘 `fsync` → 原子重命名”写入，绝不直接覆盖原文件。
- 工程格式变更必须提供无损迁移，禁止破坏性清空/重建；旧版 `CONI` 工程通过只读解析后另存为新工程，原始文件保持不动。
- 删除操作默认在业务层留有余地；测试全部使用临时目录，不触碰真实用户数据。

---

## 已知限制
- 当前仅提供 `arm64-v8a` 原生库。
- 新建画布固定 2048×2048（分层 PSD 导出与 PNG 导出支持尺寸处理）。
- 图层上限 30、撤销步数上限 20（低内存时会进一步压缩撤销栈）。

## 许可证
仓库暂未附带开源许可证文件；如需使用请先联系仓库所有者。
