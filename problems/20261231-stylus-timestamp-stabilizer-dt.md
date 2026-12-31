# 问题记录：高刷新率屏幕下手写笔折线回头与防抖长度不一致

## 作者
- DeepSeek（AI Coding Agent）

## 现象
- **环境**：Android 高刷新率（120Hz）设备，ConiPainter v1.0.2。
- **操作步骤**：快速绘制圆弧/折线，或分别在 60Hz 与 120Hz 屏幕使用相同防抖参数绘制同一圆弧。
- **预期结果**：采样按时间单调处理，不出现折线回头；60Hz 与 120Hz 的平滑轨迹及收笔渐尖长度一致。
- **实际结果**：历史采样偶发乱序/重复导致轨迹折返；防抖按固定步长更新，不同刷新率下阻尼与渐尖长度存在差异。

## 根因
- **核心原因**：批处理入口缺少时间戳单调性过滤；`StrokeStabilizer` 未按真实 Δt 归一化弹簧与 EMA。
- **代码定位**：`core/src/stabilizer.rs`、`core/src/jni_bridge.rs`、`core/src/engine.rs`。
- **诊断佐证**：60Hz/120Hz 对比单测在修复前轨迹偏差明显；新增时间戳倒退样本测试验证过滤。

## 修复
- **修改方案**：批处理入口校验时间戳单调性并过滤倒退/重复点；防抖器新增 `begin_at`/`filter_at`/`filter_with_dt_ms`，按 1–50ms 夹取的 Δt 与 60Hz 归一化做子步插值；JNI 同时兼容 6/7 float 时间戳样本。
- **代码变更**：`core/src/stabilizer.rs`、`core/src/jni_bridge.rs`、`core/src/engine.rs`；新增 `TimedStylusSample`、`parse_packed_timed_samples`、`EngineCmd::StylusBatchTimed`；Kotlin `PainterSurfaceView` 发送 7 floats。
- **边界处理**：保留旧 6-float 封包解析兼容；跨批时间戳单调校验，避免重放旧批次污染笔画。

## 本机验证
- **自动化测试**：`cargo test --manifest-path core/Cargo.toml` 全绿，覆盖 60Hz/120Hz 圆弧轨迹与渐尖长度偏差 < 1.0px。
- **构建与部署**：`cargo check --manifest-path core/Cargo.toml --target aarch64-linux-android` 通过。
- **手动验证场景**：1. 60Hz 模拟序列绘制圆弧；2. 120Hz 模拟序列绘制同一圆弧；3. 注入时间戳倒退/重复样本确认被过滤。
