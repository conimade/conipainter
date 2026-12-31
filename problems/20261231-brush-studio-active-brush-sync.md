# 问题记录：笔刷工坊参数修改后主画布仍使用旧缓存

## 作者
- DeepSeek（AI Coding Agent）

## 现象
- **环境**：ConiPainter v1.0.2，Brush Studio 面板。
- **操作步骤**：在工坊修改纸纹开关、湿边浓度、压感曲线等参数（或在取消/完成面板时）。
- **预期结果**：试画板与主画布共享同一 `BrushDescriptor`，主画布立即使用新参数，GPU/纸纹/柳叶缓存同步更新。
- **实际结果**：工坊仅编辑本地状态，部分参数/面板完成或取消时未同步到 Engine 激活笔刷；主画布笔画仍读取旧描述符。

## 根因
- **核心原因**：Engine 每次笔画临时从 `brush_library.selected()` 读取描述符，缺少显式激活笔刷单一数据源及工坊实时更新命令。
- **代码定位**：`core/src/engine.rs`、`core/src/jni_bridge.rs`、`app/src/main/java/com/conipainter/app/ui/BrushStudio.kt`、`EngineController.kt`。
- **诊断佐证**：新增 `brush_studio_update_active_brush_syncs_single_source` 在修复前无法通过激活笔刷通道核验纸纹/湿边/压感修改。

## 修复
- **修改方案**：Engine 新增 `active_brush` 单一数据源与 `EngineCmd::UpdateActiveBrush`/`QueryActiveBrushJson`；新增 `apply_brush_studio_update` 原子更新笔刷库、激活笔刷、纸纹、柳叶与笔刷参数缓存并调度持久化；`begin_engine_stroke` 与预测路径改读 `active_brush_descriptor()`；JNI 新增 `nativeUpdateActiveBrushJson`，Kotlin 在六维参数变更与面板完成/取消时同步，并保留回滚逻辑。
- **代码变更**：`core/src/engine.rs`、`core/src/jni_bridge.rs`、`app/src/main/java/com/conipainter/app/engine/ConiPainterJNI.kt`、`app/src/main/java/com/conipainter/app/engine/EngineController.kt`、`app/src/main/java/com/conipainter/app/ui/BrushStudio.kt`。
- **边界处理**：`UpdateBrushDescriptorJson` 与混色开关/自定义笔尖导入路径统一走同步逻辑；UUID 校验与描述符清洗保持；持久化仍走 `.tmp → fsync → rename`。

## 本机验证
- **自动化测试**：`cargo test --manifest-path core/Cargo.toml --quiet` 全绿（126 passed）；集成测试 `core/tests/preview_canvas_parity.rs` 1 passed。
- **构建与部署**：`cargo check --manifest-path core/Cargo.toml --target aarch64-linux-android` 通过。
- **手动验证场景**：1. 工坊切换纸纹开关并立即在主画布绘制；2. 调整湿边浓度后落笔；3. 修改压感曲线后取消面板确认恢复原值。
