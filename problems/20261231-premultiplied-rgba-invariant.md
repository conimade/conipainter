# 问题记录：半透明笔刷低流量多次叠加出现发黑/灰边

## 作者
- DeepSeek（AI Coding Agent）

## 现象
- **环境**：ConiPainter v1.0.2，透明或半透明背景。
- **操作步骤**：使用半透明红/蓝笔刷且 Flow < 20%，连续叠加 20 笔。
- **预期结果**：输出严格满足预乘不变量 `r,g,b <= a`，无黑边/灰边。
- **实际结果**：部分写入路径输出非预乘 RGB（通道值大于 alpha 或重复乘 alpha），低流量多次叠加后透明边缘发黑/发灰。

## 根因
- **核心原因**：各光栅化/合成路径（普通操作、legacy、v0.7、Alpha 锁定、水彩沉积与湿压干）未统一钳制预乘通道，部分路径直接写入未约束的 RGB。
- **代码定位**：`core/src/brush.rs`、`core/src/document.rs`、`core/src/watercolor.rs`、`core/src/blend.rs`。
- **诊断佐证**：新增属性断言测试 `premultiplied_invariant_and_low_flow_multi_stroke_halo` 在修复前检测到 `r/g/b > a`。

## 修复
- **修改方案**：`brush.rs` 新增 `clamp_premul_pixel` 与 `source_over_premul_pixel`，所有像素写入/合成入口统一走预乘钳制；水彩湿沉积、湿压干合成及普通/legacy/v0.7/Alpha 锁定路径全部强制 `r,g,b <= a`。
- **代码变更**：`core/src/brush.rs`、`core/src/document.rs`、`core/src/watercolor.rs`、`core/src/blend.rs`。
- **边界处理**：保持既有混合公式与透明背景行为；不改变 `.coniproj` 瓦片二进制存储格式，仅约束运行时写入值。

## 本机验证
- **自动化测试**：`cargo test --manifest-path core/Cargo.toml` 全绿，含 20 笔低流量叠加预乘不变量与无黑边断言。
- **构建与部署**：`cargo check --manifest-path core/Cargo.toml --target aarch64-linux-android` 通过。
- **手动验证场景**：1. 半透明红笔低流量叠加 20 笔；2. 半透明蓝笔叠加于透明背景；3. Alpha 锁定图层上绘制并导出检查边缘。
