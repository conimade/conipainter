
# ConiPainter v1.0.3 原子开发任务清单 (TASKS)

- **关联文档**：`./docs/v1.0.3/PRD.md`、`./docs/v1.0.3/TECH_SPEC.md`、`./AGENTS.md`
- **执行规范**：
  1. **单任务闭环**：每次仅认领并完成 1 个任务条目（`[ ]` → `[x]`），完成代码修改后必须运行 `cargo test --manifest-path core/Cargo.toml` 确保全绿。
  2. **数据安全红线**：严禁修改 `.coniproj`（v4）与 `.conibrush`（v3）二进制格式；所有文件持久化必须使用“临时文件 → fsync → 原子重命名”；测试严禁触碰真实用户存储路径。

## 阶段一：输入管线与视口坐标对齐（FR-1031）

- [x] **T-103-01：实现带侧锋方位角旋转补偿的 `Viewport::screen_to_canvas_sample`**
  - **涉及文件**：`core/src/viewport.rs`、`core/src/stylus.rs`
  - **改动细节**：
    1. 定义 `TransformedSample` 结构体，包含 `canvas_x`、`canvas_y`、`pressure`、`tilt_rad`、`canvas_azimuth_rad`、`timestamp_ms`。
    2. 在 `Viewport` 中实现 `screen_to_canvas_sample(&self, raw: &RawStylusSample)`，在完成平移/缩放/旋转逆变换的同时，执行 `canvas_azimuth_rad = (raw.azimuth_rad - self.rotation_rad).rem_euclid(TAU)`。
    3. 确保笔刷大小（Radius）在画布空间下与试画板逻辑像素比例一致，不受屏幕物理分辨率（DPI）异常放大/缩小影响。
  - **验收与测试**：新增单元测试覆盖 0°、90°、135°、270° 画布旋转下的坐标与方位角逆变换精度（误差 < 1e-4）。

- [x] **T-103-02：修复 MotionEvent 历史采样乱序与防抖时间步长（Δt）归一化**
  - **涉及文件**：`core/src/stabilizer.rs`、`core/src/jni_bridge.rs`、`core/src/engine.rs`
  - **改动细节**：
    1. 在批处理接收采样点入口增加时间戳单调性校验，过滤时间戳倒退或重复点，消除高刷新率屏幕下的折线/回头线。
    2. 修改 `Stabilizer::update` 虚拟弹簧与 EMA 算法，引入真实时间步长 `dt_sec = ((ts - last_ts).clamp(1, 50) as f32) / 1000.0` 进行指数衰减归一化，确保 60Hz/120Hz 与试画板阻尼及收笔渐尖（Taper）长度一致。
  - **验收与测试**：新增单元测试模拟 60Hz 与 120Hz 两种采样序列输入同一标准圆弧，断言两者的平滑轨迹与收笔渐尖长度偏差 < 1.0px。

## 阶段二：跨 256×256 稀疏瓦片无缝光栅化与预乘校验（FR-1032）

- [x] **T-103-03：修复 Dab 跨 256×256 瓦片包围盒（AABB）与全局像素中心采样**
  - **涉及文件**：`core/src/brush.rs`、`core/src/tile.rs`、`core/src/paper.rs`
  - **改动细节**：
    1. 重写单个 Dab 的受影响瓦片索引计算逻辑，使用 `div_euclid(256)` 精确计算 `tx_min..=tx_max` 与 `ty_min..=ty_max`（含负数越界安全钳制）。
    2. 瓦片内局部像素 `(lx, ly)` 统一映射为全局像素中心 `px = (tx * 256 + lx) as f32 + 0.5`、`py = (ty * 256 + ly) as f32 + 0.5`，消除跨瓦片亚像素截断偏移。
    3. 审计 `paper.rs` 纸纹采样入口，确保全部使用全局像素中心 `(px, py)` 计算世界 UV，禁止对瓦片局部坐标取模。
  - **验收与测试**：新增跨 4 块瓦片交界点 `(256.0, 256.0)` 的大尺寸（200px）笔刷光栅化测试，校验接缝两侧像素连续无阶跃。

- [ ] **T-103-04：全笔刷管线预乘 RGBA（Premultiplied Alpha）输出与混合审计**
  - **涉及文件**：`core/src/brush.rs`、`core/src/watercolor.rs`、`core/src/blend.rs`
  - **改动细节**：
    1. 审计普通画笔、水彩沉积、混色涂抹及厚涂底色写入 Tile 的色彩输出，确保严格满足预乘不变量 `r <= a && g <= a && b <= a`。
    2. 修复半透明边缘在低流量（Flow < 20%）多次叠加时因重复乘以 Alpha 导致的发黑/灰边问题。
  - **验收与测试**：新增属性断言测试，对半透明红/蓝笔刷在透明与半透明背景上连续叠加 20 笔，校验输出无黑边且严格满足预乘不变量。

## 阶段三：GPU 预测渲染与落盘瓦片对齐（FR-1033）

- [ ] **T-103-05：对齐 InstancedDabBatcher 着色器与 CPU 瓦片光栅化衰减公式**
  - **涉及文件**：`core/src/renderer.rs`、`core/src/brush.rs`
  - **改动细节**：
    1. 核对 36 字节 DabInstance 布局（`center`、`radii`、`angle`、`hardness`、`flow`、`color_rgba8`、`flags_grain`），确保传入的 `angle` 已包含视口方位角补偿。
    2. 将 GLSL 片元着色器中的径向硬度衰减公式与 `brush.rs` 统一为 `falloff = 1.0 - smoothstep(hardness * 0.98, 1.0, d)`。
    3. 确认预测 FBO 混合模式在普通模式下为 `GL_ONE, GL_ONE_MINUS_SRC_ALPHA`，橡皮模式下为 `GL_ZERO, GL_ONE_MINUS_SRC_ALPHA`。
  - **验收与测试**：执行 `cargo check --target aarch64-linux-android`（若环境支持）及 CPU 端公式一致性单元测试，校验相同参数下两者输出衰减权重误差 <= 1/255。

## 阶段四：笔刷工坊状态同步与回归测试（FR-1034 & FR-1035）

- [ ] **T-103-06：打通笔刷工坊（Brush Studio）与主画布引擎单一数据源同步**
  - **涉及文件**：`core/src/brush_studio.rs`、`core/src/engine.rs`、`app/src/main/java/com/conipainter/app/ui/BrushStudio.kt`
  - **改动细节**：
    1. 确保试画板与主画布共享完全相同的 `BrushDescriptor` 配置结构与光栅化核心逻辑。
    2. 在笔刷工坊任意六维参数（笔尖、路径、动态、纸纹、湿边、色彩）或混色/水彩/厚涂开关变更及面板关闭时，触发 `EngineCommand::UpdateActiveBrush`，完整更新 Engine 当前激活笔刷与 GPU Uniform 缓存。
  - **验收与测试**：新增状态同步单元测试，模拟在工坊修改纸纹开关、湿边浓度及压感曲线后，验证主画布读取到的 `active_brush` 配置与工坊 100% 一致。

- [ ] **T-103-07：新增试画板 vs 主画布跨管线渲染一致性回归测试套件**
  - **涉及文件**：`core/tests/preview_canvas_parity.rs`
  - **改动细节**：
    1. 构造涵盖“基础圆笔、2B 侧锋铅笔、颗粒水彩、半透明喷枪、厚涂猪鬃刷”的测试集。
    2. 分别送入试画板虚拟画布（100% 缩放、0° 旋转）与跨越 4 块 256×256 瓦片的主画布（150% 缩放、37° 旋转），输入包含压感渐变与倾角变化的完整笔画序列。
    3. 对主画布结果执行逆变换采样并与试画板输出逐像素比对，断言最大 RGBA 单通道误差 <= 2。
  - **验收与测试**：运行 `cargo test --manifest-path core/Cargo.toml` 全部测试通过。

- [ ] **T-103-08：更新版本号至 v1.0.3 并完善 CHANGELOG.md**
  - **涉及文件**：`app/build.gradle.kts`、`README.md`、`CHANGELOG.md`
  - **改动细节**：
    1. 将 `versionName` 更新为 `"1.0.3"`，`versionCode` 递增为 `13`。
    2. 在 `CHANGELOG.md` 中补充 v1.0.3 修复条目（跨瓦片光栅化对齐、旋转侧锋方位角补偿、防抖步长归一化、预测与落盘公式同源化、工坊参数同步闭环）。
  - **验收与测试**：执行全量 `cargo test --manifest-path core/Cargo.toml` 验证无回归问题。

# TASKS.md — ConiPainter 形式化验证与高可靠工程任务清单

## AI Coding Agent 执行协议（强制约束）

1. **单任务闭环**：每次会话仅认领并完成 1 个 T-FV-XX 任务；严禁跨任务修改无关模块。
2. **数据与测试安全**：所有测试与 Fuzz 语料必须运行在 `tempfile::tempdir()` 隔离目录，严禁触碰真实画廊或设备存储；工程迁移测试必须保持原始 `.coniproj` / CONI 只读。
3. **隔离原则**：Verus 规范代码（`verus! { ... }` 或 `#[cfg(verus_keep_ghost)]`）不得影响 `scripts/build-rust.ps1` 的 Android NDK Release 编译产物性能与二进制兼容性。
4. **验收门禁**：任务完成前必须执行对应验证命令（`verus`、`quint` 或 `cargo test`），通过后方可勾选 `[x]` 并提交。

---

## 阶段一：形式化验证基础设施与工具链隔离

- [ ] **T-FV-01：搭建 Verus 隔离验证环境与双模式编译脚手架**
  - 目标文件：`core/Cargo.toml`、`core/src/lib.rs`、`scripts/verify-verus.ps1`、`AGENTS.md`
  - 执行步骤：
    1. 在 `core/Cargo.toml` 中添加 `vstd` 条件依赖与 `verus` feature gate，确保默认 `cargo test` 与 `scripts/build-rust.ps1`（aarch64-linux-android）零额外开销且能正常编译。
    2. 创建 `core/src/verus_specs/mod.rs` 作为形式化规约与证明辅助模块入口。
    3. 编写 `scripts/verify-verus.ps1`，自动检测 verus 二进制并运行 core 核心逻辑的静态证明检查。
  - 验收标准：`cargo test --manifest-path core/Cargo.toml` 全绿；`./scripts/verify-verus.ps1` 可执行并输出 `verified: 0 errors`。

- [ ] **T-FV-02：搭建 Quint 模型检测与 CI/本地验证脚本**
  - 目标文件：`formal/quint/`、`scripts/verify-quint.ps1`
  - 执行步骤：
    1. 初始化 `formal/quint/` 目录结构，包含 `engine_lifecycle.qnt`、`watercolor_curing.qnt`、`stylus_palm.qnt` 占位模板。
    2. 编写 `scripts/verify-quint.ps1`，支持一键执行 `quint typecheck`、`quint run --max-steps=50` 随机模拟及 `quint verify`（Apalache 模型检测）。
  - 验收标准：`./scripts/verify-quint.ps1` 对基础模板运行无报错。

---

## 阶段二：Rust 核心引擎算法层形式化证明（Verus）

- [ ] **T-FV-03：稀疏瓦片坐标映射与内存边界安全证明（tile.rs / viewport.rs）**
  - 目标文件：`core/src/tile.rs`、`core/src/viewport.rs`、`core/src/verus_specs/tile_bounds.rs`
  - 形式化规约：
    1. 证明任意画布坐标 $(x, y) \in [0, 4096) \times [0, 4096)$ 映射到 $256 \times 256$ 瓦片索引 $(tx, ty)$ 与局部偏移 $(lx, ly)$ 时，$lx \times 256 + ly < 65536$ 恒成立，彻底消除瓦片缓冲区越界 Panic。
    2. 证明 Tile 的 COW（Copy-on-Write）克隆与写时分配在多图层/历史快照共享 Arc 时引用计数与所有权不变量成立。
  - 验收标准：Verus 验证 `tile_bounds.rs` 0 错误；原有 tile 单元测试全部通过。

- [ ] **T-FV-04：预乘 RGBA 混合模式数值不变量与 Alpha 锁定证明（blend.rs）**
  - 目标文件：`core/src/blend.rs`、`core/src/verus_specs/blend_invariants.rs`
  - 形式化规约：
    1. 证明所有 13 种混合模式在预乘 RGBA 空间下的输出结果严格满足预乘不变量：$0 \le R_{out}, G_{out}, B_{out} \le A_{out} \le 255$（杜绝亮边、溢出或颜色反转）。
    2. 证明 Alpha 锁定（FR-402）激活时，任意混合操作后的输出像素恒满足 $A_{out} == A_{dst}$，且当 $A_{dst} == 0$ 时 $RGB_{out} == (0, 0, 0)$。
  - 验收标准：Verus 证明 13 种混合模式核心算子无算术溢出且满足预乘与 Alpha 锁定后置条件。

- [ ] **T-FV-05：剪贴蒙版链防环路与上限不变量证明（document.rs / layer.rs）**
  - 目标文件：`core/src/document.rs`、`core/src/layer.rs`、`core/src/verus_specs/clipping_chain.rs`
  - 形式化规约：
    1. 形式化建模图层栈（上限 50 层绘制层 + 1 层锁定背景层）及剪贴蒙版（FR-1002，连续上限 15 层）。
    2. 证明任意结构操作（新增、删除、拖拽排序、向下合并、切换剪贴）执行后：
       - 图层总数 $\le 50$ 且背景层永远位于索引 0（不可被剪贴、不可被拖至其下方）。
       - 剪贴蒙版指向严格单调向下，不存在环路，连续链长 $\le 15$，且删除/移走基底图层时上方连续剪贴自动解除。
  - 验收标准：Verus 证明所有图层树状态迁移保持结构不变量。

- [ ] **T-FV-06：250 步磁盘溢出撤销栈容量与状态一致性证明（history.rs）**
  - 目标文件：`core/src/history.rs`、`core/src/verus_specs/history_invariants.rs`
  - 形式化规约：
    1. 证明热内存栈步数恒 $\le 20$，总步数（内存 + 磁盘溢出）在磁盘充足时 $\le 250$、低磁盘模式（$<150\text{MB}$）下动态收缩至 $\le 30$。
    2. 证明 `push -> undo -> redo` 序列对文档状态的可逆性，以及新分支写入时重做栈（含磁盘 `undo_spill/step_XXXX.bin` 索引）被完整清理，无悬空文件引用。
  - 验收标准：Verus 验证通过，`cargo test` 中 history 相关测试全绿。

- [ ] **T-FV-07：扫描线油漆桶与纸纹/水彩质量守恒不变量证明（flood_fill.rs / paper.rs / watercolor.rs）**
  - 目标文件：`core/src/flood_fill.rs`、`core/src/paper.rs`、`core/src/watercolor.rs`
  - 形式化规约：
    1. `flood_fill.rs`：证明扫描线算法在任意 $4096 \times 4096$ 画布与 0–100% 容差下访问集合单调递增且有界，算法必然终止（Termination Proof）。
    2. `paper.rs`：证明世界坐标 UV 跨瓦片映射的连续性与物理阈值公式 `threshold = 1 - effectiveInk` 的边界单调性（$[0, 1]$ 闭区间）。
    3. `watercolor.rs`：证明活跃湿瓦片数量恒 $\le 24$，且相邻瓦片水分扩散与颜料迁移满足非负性与局部质量守恒（无 NaN / 无负颜料）。
  - 验收标准：Verus 证明终止性与数值有界性通过。

---

## 阶段三：跨端并发与状态机模型检测（Quint + Kotlin 状态重塑）

- [ ] **T-FV-08：发动机线程命令队列与自动保存/EGL 生命周期 Quint 建模**
  - 目标文件：`formal/quint/engine_lifecycle.qnt`
  - 模型范围：
    1. 建模 Android UI 线程、Rust 渲染/引擎线程、后台 I/O 线程三者间的命令队列、EGL 上下文销毁/重建、`onTrimMemory` 低内存裁剪及应用退后台同步刷盘自动保存。
    2. 验证时序不变量：
       - **无竞态写盘**：同一 `.coniproj` 路径在任意时刻最多只有一个活跃 `.tmp -> fsync -> rename` 原子写入事务。
       - **销毁安全**：EGL Surface 销毁后，渲染线程不会解引用已释放的 FBO/纹理句柄；切后台前未保存脏标记必被刷盘或安全排队。
  - 验收标准：`quint verify formal/quint/engine_lifecycle.qnt` 在所有状态空间路径下不变量成立。

- [ ] **T-FV-09：真实水彩湿润层与自动固化状态机 Quint 建模（FR-903）**
  - 目标文件：`formal/quint/watercolor_curing.qnt`
  - 模型范围：
    1. 建模湿润层生命周期：水彩落笔（激活湿瓦片 $\le 24$）→ 定时步进扩散蒸发 → 触发自动固化事件（切换图层、结构操作、保存、一键吹干、湿态撤销）。
    2. 验证核心安全属性：
       - 执行「撤销进行中的湿扩散」后，活跃湿瓦片清空且画布像素严格恢复到笔画前快照，绝不残留半干湿膜。
       - 执行「保存工程」或「切换图层」前，湿瓦片必已 100% 固化合并入干瓦片，确保持久化一致性。
  - 验收标准：`quint verify formal/quint/watercolor_curing.qnt` 0 反例。

- [ ] **T-FV-10：手写笔防误触、笔尖橡皮切换与面板停靠 Quint 建模（FR-503 / FR-505）**
  - 目标文件：`formal/quint/stylus_palm.qnt`
  - 模型范围：
    1. 建模手写笔悬停/落笔状态机、350ms 掌托冷却窗口、橡皮笔尖/侧键临时工具覆盖栈、以及预测笔画（临时 FBO）与正式笔画（瓦片提交）的同步。
    2. 验证核心属性：
       - 手写笔冷却期内触摸事件绝不触发误触落笔或误触发双指剪贴/Alpha 锁手势。
       - 临时切换橡皮/吸管结束后，工具状态必精确恢复到切换前的笔刷与参数（不丢失用户当前选中的笔刷）。
  - 验收标准：`quint verify formal/quint/stylus_palm.qnt` 0 反例。

- [ ] **T-FV-11：按 Quint 规约重塑 Kotlin UI 状态机与单向数据流（app/）**
  - 目标文件：`app/src/main/java/com/conipainter/app/engine/EngineController.kt`、`app/src/main/java/com/conipainter/app/ui/`
  - 执行步骤：
    1. 对照 `engine_lifecycle.qnt` 与 `stylus_palm.qnt` 的状态变迁表，梳理 `EngineController.kt` 中手写笔状态、面板停靠吸附（$<24\text{dp}$）、全屏模式与引擎快照同步的状态机。
    2. 消除可变散乱标志位，提取纯函数式状态转换器 `reduceUiState(state, event)`，确保与 Quint 模型一一对应，并补充 JUnit 状态转移测试。
  - 验收标准：Kotlin 单元测试覆盖 Quint 导出的关键轨迹，`./gradlew.bat testDebugUnitTest` 通过。

---

## 阶段四：跨语言边界契约与二进制格式模糊测试（Fuzz & Property Testing）

- [ ] **T-FV-12：JNI 跨语言边界契约与异常隔离测试（jni_bridge.rs）**
  - 目标文件：`core/src/jni_bridge.rs`、`core/tests/jni_contract_tests.rs`
  - 执行步骤：
    1. 为所有 JNI 导出函数建立入口前置条件契约（句柄有效性校验、数组长度边界校验、NaN/Inf 浮点坐标拦截、UTF-8 路径合法性校验）。
    2. 编写基于 proptest 的边界属性测试，向手写笔批量采样、视口矩阵变换、滑块参数（$1\sim300\text{px}$ / $0\sim100\%$）注入极端/非法输入，确保 Rust 侧永不触发跨 FFI `panic!`（全部优雅降级或返回错误码）。
  - 验收标准：`cargo test --manifest-path core/Cargo.toml --test jni_contract_tests` 10,000 次随机输入 0 Panic。

- [ ] **T-FV-13：.coniproj（v1~v4）与旧版 CONI 无损迁移属性测试（project.rs / project_v2.rs）**
  - 目标文件：`core/src/project.rs`、`core/src/project_v2.rs`、`core/tests/project_migration_proptest.rs`
  - 执行步骤：
    1. 编写基于 proptest 的往返（Round-trip）属性测试：随机生成多图层（含剪贴蒙版、厚涂高度通道、自定义纸纹、水彩层）工程，验证 `serialize -> deserialize` 像素与元数据完全无损。
    2. 验证旧版 CONI 及 `.coniproj` v1/v2/v3 只读解析后升级为 v4 时，原始输入字节流零修改，且缺失字段按规范填充默认值。
  - 验收标准：`cargo test --manifest-path core/Cargo.toml --test project_migration_proptest` 全绿。

- [ ] **T-FV-14：.conibrush 笔刷包与 Adobe PSD 解析器模糊测试（brush_studio.rs / psd.rs）**
  - 目标文件：`core/fuzz/`（`fuzz_conibrush.rs`、`fuzz_psd.rs`、`fuzz_coniproj.rs`）
  - 执行步骤：
    1. 引入 `cargo-fuzz`（libFuzzer）配置，针对外部不可信文件入口（`.conibrush` LZ4+CRC32 压缩包、外部 `.psd` 8BPS/PackBits RLE 流、损坏的 `.coniproj` 文件）编写模糊测试目标。
    2. 验证任意畸形字节流（截断头部、虚假解压长度、超限图层数、CRC32 篡改）均被安全拒绝并返回 `Err`，无 OOM、无整数溢出、无 Panic。
  - 验收标准：每个 Fuzz 目标连续运行至少 60 秒无 Crash / Leak，并将典型恶意语料沉淀至 `core/tests/corpus/` 纳入常规回归测试。

---

## 阶段五：文档同步与回归门禁收口

- [ ] **T-FV-15：验证报告输出与 AGENTS.md / docs/ARCHITECTURE.md 规范同步**
  - 目标文件：`docs/FORMAL_VERIFICATION.md`、`docs/ARCHITECTURE.md`、`AGENTS.md`、`README.md`
  - 执行步骤：
    1. 编写 `docs/FORMAL_VERIFICATION.md`，记录 Verus 证明覆盖的数学不变量清单、Quint 模型检测状态空间边界以及 Fuzz 语料库说明。
    2. 更新 `AGENTS.md` 与 `docs/ARCHITECTURE.md`，将 `scripts/verify-verus.ps1` 与 `scripts/verify-quint.ps1` 纳入修改 `core/` 核心模块后的标准自检清单。
  - 验收标准：文档与仓库实际路径、脚本名称完全一致；全量 `cargo test --manifest-path core/Cargo.toml` 绿灯通过。