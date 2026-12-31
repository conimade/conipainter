# 问题记录：预测笔画与落盘瓦片衰减公式/实例布局不一致导致抬笔跳变

## 作者
- DeepSeek（AI Coding Agent）

## 现象
- **环境**：ConiPainter v1.0.2，Android GPU 预测渲染。
- **操作步骤**：落笔拖动时观察预测笔画，抬笔落到 CPU 瓦片。
- **预期结果**：预测 FBO 与落盘瓦片的边缘硬度衰减、颜色、方向和混合结果一致，抬笔零跳变。
- **实际结果**：GLSL 与 CPU 衰减函数不同，实例结构字段/字节布局与 36 字节契约不完全对齐，预测笔画边缘与落盘存在差异。

## 根因
- **核心原因**：预测着色器与 CPU `brush.rs` 各自实现径向衰减公式；`InstancedDabBatcher` 传递的字段与约定布局未完全统一。
- **代码定位**：`core/src/renderer.rs`、`core/src/brush.rs`、`core/src/document.rs`。
- **诊断佐证**：新增公式一致性测试 `dab_falloff_matches_glsl_smoothstep_formula_within_1_255` 校验相同参数下 CPU/GLSL 权重误差 ≤ 1/255。

## 修复
- **修改方案**：`brush.rs` 新增 `smoothstep_f32`/`dab_falloff`，统一公式 `falloff = 1 - smoothstep(hardness * 0.98, 1, d)`；`renderer.rs` 定义 `#[repr(C)] DabInstance`（36 字节：center/radii/angle/hardness/flow/color_rgba8/flags_grain），从 RGBA8 生成预乘颜色；GLSL 顶点/片元按新布局与公式输出；预测 FBO 保持普通 `ONE/ONE_MINUS_SRC_ALPHA`、橡皮 `ZERO/ONE_MINUS_SRC_ALPHA`。
- **代码变更**：`core/src/brush.rs`、`core/src/renderer.rs`、`core/src/document.rs`；`DAB_INSTANCE_FLOATS` 保持 9。
- **边界处理**：适配既有测试 `eraser_uses_dst_out` 的采样点至新 smoothstep 边缘内的完全不透明区域；不改变 JNI/工程格式。

## 本机验证
- **自动化测试**：`cargo test --manifest-path core/Cargo.toml` 全绿（含衰减公式一致性测试）。
- **构建与部署**：`cargo check --manifest-path core/Cargo.toml --target aarch64-linux-android` 通过（仅有既有 warnings）。
- **手动验证场景**：1. 硬边圆笔预测到落盘；2. 橡皮预测擦除落盘；3. 纸纹开启下观察预测与瓦片边缘。
