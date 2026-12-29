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