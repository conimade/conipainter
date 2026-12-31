# ConiPainter v1.0.3 技术架构与修复规范 (TECH_SPEC)

- **文档版本**：v1.0.3
- **关联文档**：`./docs/v1.0.3/PRD.md`、`./docs/ARCHITECTURE.md`、`./AGENTS.md`
- **涉及模块**：
  - `core/src/stylus.rs`、`core/src/stabilizer.rs`、`core/src/viewport.rs`
  - `core/src/brush.rs`、`core/src/brush_studio.rs`、`core/src/tile.rs`、`core/src/paper.rs`
  - `core/src/renderer.rs`、`core/src/engine.rs`、`core/src/jni_bridge.rs`
  - `app/src/main/java/com/conipainter/app/ui/BrushStudio.kt`、`CanvasInputHandler.kt`

## 1. 根因分析与架构对齐策略

v1.0.2 中试画板（Brush Studio Preview）与主画布（Main Canvas）出现轨迹与笔触差异的根本原因在于两条绘制路径存在三处管线割裂：

1. **输入变换与时间步长割裂**：试画板直接消费未旋转/未缩放的局部 View 坐标（1:1 逻辑像素），而主画布经过 Viewport 逆变换与 MotionEvent 历史批处理时，丢失了侧锋方位角（Azimuth）的视口旋转补偿，且防抖器（Stabilizer）未按真实采样 Δt 归一化。
2. **光栅化边界与 Alpha 空间割裂**：试画板在单张连续缓冲纹理上绘制；主画布将单个 Dab 拆分至多个 256×256 稀疏瓦片（Tile）光栅化时，跨瓦片包围盒（AABB）坐标偏移与预乘 Alpha（Premultiplied RGBA）混合顺序存在边界误差。
3. **预览着色器与落盘公式割裂**：主画布落笔过程中的预测笔画（InstancedDabBatcher GLSL Shader）与抬笔落盘的瓦片光栅化（`brush.rs`）在硬度（Hardness）衰减曲线、流量累积及参数上下文同步上未完全同源。

本次 v1.0.3 的核心技术策略是：抽离“输入归一化 → 笔画插值 → Dab 生成”为单一共享前端管线（Unified Stroke Frontend），并严格对齐 GPU 预测 Shader 与 CPU/GPU 瓦片光栅化器的数学公式。

## 2. 核心模块技术改造设计

### 2.1 输入管线与视口逆变换对齐（FR-1031）

#### 1. 统一样本结构与视口旋转补偿（`core/src/viewport.rs` & `core/src/stylus.rs`）

在 `Viewport` 中扩展 `screen_to_canvas_sample` 方法，确保屏幕点转换为画布点时，同步修正笔刷尺寸缩放与侧锋方位角：

```rust
// core/src/viewport.rs
pub struct TransformedSample {
    pub canvas_x: f32,
    pub canvas_y: f32,
    pub pressure: f32,
    pub tilt_rad: f32,
    pub canvas_azimuth_rad: f32, // 补偿画布旋转后的画布空间方位角
    pub timestamp_ms: u64,
}

impl Viewport {
    pub fn screen_to_canvas_sample(&self, raw: &RawStylusSample) -> TransformedSample {
        let (cx, cy) = self.screen_to_canvas(raw.screen_x, raw.screen_y);
        // 视口顺时针旋转 rotation_rad 时，画布坐标系下的笔杆方位角需减去 rotation_rad
        let canvas_azimuth_rad = (raw.azimuth_rad - self.rotation_rad).rem_euclid(std::f32::consts::TAU);
        TransformedSample {
            canvas_x: cx,
            canvas_y: cy,
            pressure: raw.pressure,
            tilt_rad: raw.tilt_rad,
            canvas_azimuth_rad,
            timestamp_ms: raw.timestamp_ms,
        }
    }
}
```

请谨慎使用此类代码。

#### 2. MotionEvent 历史采样排序与防抖时间步长归一化（`core/src/stabilizer.rs`）

- **历史批处理单调性校验**：在 JNI 接收批量采样点（`jni_bridge.rs`）时，强制校验 `timestamp_ms` 单调递增；对于时间戳倒退或重复的异常采样点执行丢弃或微步插值，消除高刷屏下的“回头线”。
- **虚拟弹簧 + EMA 时间无关化**：将 `Stabilizer::update` 改为基于 `dt_sec = ((sample.timestamp_ms - last_ts).clamp(1, 50) as f32) / 1000.0` 的指数衰减步进，使 60Hz、120Hz 与试画板具有完全一致的阻尼轨迹与收笔渐尖（Taper）长度。

### 2.2 跨 256×256 稀疏瓦片无缝光栅化（FR-1032）

#### 1. Dab 跨瓦片包围盒（AABB）与局部坐标精度修复（`core/src/brush.rs` & `core/src/tile.rs`）

单个笔刷印章（Dab）中心为 `(dab.x, dab.y)`，外接半径为 `R`（考虑侧锋椭圆长轴与旋转角度后的保守包围半径）：

- 计算覆盖的瓦片索引范围：
  - `tx_min = ((dab.x - R).floor() as i32).div_euclid(256)`
  - `tx_max = ((dab.x + R).ceil() as i32).div_euclid(256)`
  - `ty_min = ((dab.y - R).floor() as i32).div_euclid(256)`
  - `ty_max = ((dab.y + R).ceil() as i32).div_euclid(256)`
- 遍历每个受影响瓦片 `(tx, ty)` 时，瓦片内像素 `(lx, ly)`（`0..256`）对应的全局画布像素中心坐标必须严格定义为：
  - `px = (tx * 256 + lx) as f32 + 0.5`
  - `py = (ty * 256 + ly) as f32 + 0.5`
- 禁止在瓦片裁剪阶段对 `dab.x` / `dab.y` 做取整截断，避免跨越瓦片边界时印章中心产生亚像素偏移，从而消除接缝裂纹或重影。

#### 2. 纸纹世界坐标 UV 连续性（`core/src/paper.rs`）

- 纸纹采样严格基于全局画布像素中心 `(px, py)` 与纸纹缩放/旋转矩阵计算 UV，禁止使用瓦片局部坐标 `(lx, ly)` 取模，确保跨瓦片过渡时颗粒高度场 100% 连续。

#### 3. 严格预乘 RGBA 输出与混合约束

- 所有笔刷内核（普通、水彩沉积、混色涂抹、厚涂底色）在写入 Tile 前，其输出颜色 `(r, g, b, a)` 必须满足预乘不变量：`r <= a && g <= a && b <= a`（浮点 `0.0~1.0` 域）。
- 使用统一的预乘 Porter-Duff SrcOver 公式与 DstOut（橡皮）公式，消除半透明笔触边缘发黑现象。

### 2.3 GPU 实例化预测与落盘瓦片公式对齐（FR-1033）

#### 1. InstancedDabBatcher 36 字节实例结构对齐（`core/src/renderer.rs`）

确保预测笔画 FBO 渲染与瓦片光栅化使用完全相同的 Dab 参数定义：

| 偏移 (Bytes) | 字段名 | 类型 | 说明 |
|---|---|---|---|
| 0..8 | `center` | `vec2<f32>` | 画布空间中心坐标 `(dab.x, dab.y)` |
| 8..16 | `radii` | `vec2<f32>` | 侧锋长短半轴 `(rx, ry)` |
| 16..20 | `angle` | `f32` | 旋转角（弧度，已含方位角补偿） |
| 20..24 | `hardness` | `f32` | 归一化硬度 `[0.0, 1.0]` |
| 24..28 | `flow` | `f32` | 单印章流量 `[0.0, 1.0]` |
| 28..32 | `color_rgba8` | `u32` | 预乘 RGBA8 颜色 |
| 32..36 | `flags_grain` | `u32` | 高 16 位混合标志，低 16 位纸纹穿透强度 |

#### 2. 硬度衰减与抗锯齿函数同源化

- 将 CPU 端（`brush.rs`）与 GLSL 片元着色器（`dab_instanced.frag`）的径向衰减函数统一为相同的平滑阶跃公式：
  - 归一化椭圆距离 `d = length(local_pos / radii)`
  - 内核边缘 `inner = hardness * 0.98`
  - 衰减因子 `falloff = 1.0 - smoothstep(inner, 1.0, d)`
- 预测 FBO 混合状态严格配置为 `glBlendFunc(GL_ONE, GL_ONE_MINUS_SRC_ALPHA)`（预乘 SrcOver），橡皮配置为 `glBlendFunc(GL_ZERO, GL_ONE_MINUS_SRC_ALPHA)`（DstOut），与瓦片落盘混合完全一致，实现落笔到抬笔零跳变。

### 2.4 笔刷工坊状态同步与诊断模式（FR-1034 & FR-1035）

#### 1. 单一数据源同步闭环（`core/src/brush_studio.rs` & `core/src/engine.rs`）

- 重构 `BrushStudio` 编辑流程：试画板与主画布共享同一 `BrushDescriptor` 结构体及 `StrokeRasterizer` 实例（试画板本质为一张固定 1×1 缩放、0° 旋转、尺寸为试画板视口大小的虚拟单层画布）。
- 用户在笔刷工坊修改任意六维参数或混色/水彩/厚涂参数时，触发 `EngineCommand::UpdateActiveBrush(BrushDescriptor)`，原子替换 Engine 中的激活笔刷配置，并同步刷新渲染器 GPU Uniform 与预览状态，杜绝“预览参数已改、主画布仍用旧缓存”的问题。

#### 2. 自动化回归一致性测试（`core/tests/preview_canvas_parity.rs`）

- 新增集成测试 `test_studio_preview_matches_main_canvas`：
  1. 构造相同的 `BrushDescriptor`（覆盖基础圆笔、2B 侧锋铅笔、颗粒水彩、厚涂猪鬃刷、半透明喷枪）。
  2. 分别送入“试画板虚拟画布”与“跨 4 块 256×256 瓦片的主画布（含 150% 缩放与 37° 旋转）”。
  3. 对主画布输出执行逆变换重采样后，逐像素比对两者的 RGBA 值，断言最大单通道误差 `<= 2`（8-bit 域），并确保无任何瓦片边界异常跳变。

## 3. 数据安全与兼容性保障

1. **格式零破坏**：`.coniproj`（v4）与 `.conibrush`（v3）二进制布局保持不变，无需迁移脚本。
2. **原子写入**：笔刷库自定义修改持久化继续通过 `brushes.json.tmp → fsync → rename` 执行。
3. **隔离测试**：所有新增像素比对与瓦片渲染测试均在内存中运行，不读写任何用户工程目录。