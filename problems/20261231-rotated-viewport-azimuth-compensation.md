# 问题记录：旋转画布下侧锋铅笔/水彩的椭圆朝向错误

## 作者
- DeepSeek（AI Coding Agent）

## 现象
- **环境**：Android 平板/手机，ConiPainter v1.0.2，画布旋转 90°/135°/270°。
- **操作步骤**：旋转画布后使用 2B 侧锋铅笔或水彩笔刷倾斜绘制。
- **预期结果**：笔尖椭圆朝向与屏幕上的手写笔侧锋方向一致，笔刷尺寸按画布逻辑像素保持稳定。
- **实际结果**：椭圆朝向未补偿视口旋转，屏幕方位角被直接当作画布方位角使用，侧锋方向随画布旋转偏转。

## 根因
- **核心原因**：输入采样只做了屏幕坐标到画布坐标的逆变换，没有对 `RawStylusSample.azimuth_rad` 做视口旋转补偿；同时缺少统一的采样变换结构。
- **代码定位**：`core/src/viewport.rs` 的视口逆变换路径；`core/src/stylus.rs` 的 `RawStylusSample`。
- **诊断佐证**：新增单测覆盖 0°/90°/135°/270° 旋转，修复前方位角偏差等于画布旋转角。

## 修复
- **修改方案**：新增 `TransformedSample` 与 `Viewport::screen_to_canvas_sample`，统一完成坐标、压感、倾角、方位角和时间戳映射。
- **代码变更**：`core/src/viewport.rs`、`core/src/stylus.rs`；方位角按 `(raw.azimuth_rad - rotation).rem_euclid(TAU)` 归一化，`Viewport` 记录 `canvas_w/canvas_h`。
- **边界处理**：`rem_euclid` 保证角度落在 `[0, TAU)`；笔刷半径仍在画布逻辑像素空间计算，不随屏幕 DPI 变化。

## 本机验证
- **自动化测试**：`cargo test --manifest-path core/Cargo.toml` 全绿，覆盖多角度坐标/方位角逆变换精度（误差 < 1e-4）。
- **构建与部署**：`cargo check --manifest-path core/Cargo.toml --target aarch64-linux-android` 通过。
- **手动验证场景**：1. 0° 旋转绘制侧锋铅笔；2. 90°/135°/270° 旋转后同方向倾斜绘制；3. 调整屏幕密度确认笔刷逻辑尺寸一致。
