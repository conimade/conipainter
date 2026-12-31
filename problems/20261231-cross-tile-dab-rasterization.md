# 问题记录：大尺寸笔刷跨越 256×256 瓦片交界处出现接缝与亚像素台阶

## 作者
- DeepSeek（AI Coding Agent）

## 现象
- **环境**：ConiPainter v1.0.2，任意画布使用大尺寸笔刷经过瓦片边界。
- **操作步骤**：以 200px 笔刷在 `(256.0, 256.0)` 四块瓦片交界处绘制，或连续跨瓦片扫过纸纹区域。
- **预期结果**：接缝两侧像素连续无阶跃，纸纹世界坐标跨瓦片连续，越界安全钳制。
- **实际结果**：受影响瓦片索引计算在边界/负坐标时偏差，瓦片局部坐标直接参与像素中心与纸纹采样，导致跨瓦片亚像素偏移和纸纹接缝。

## 根因
- **核心原因**：AABB 到瓦片范围的索引使用截断除法而非欧几里得除法；局部像素坐标未映射到全局像素中心，纸纹 UV 也未统一基于全局坐标。
- **代码定位**：`core/src/tile.rs`、`core/src/document.rs`、`core/src/watercolor.rs`、`core/src/paper.rs`。
- **诊断佐证**：跨四瓦片 200px 光栅化测试在修复前出现接缝阶跃或漏瓦片。

## 修复
- **修改方案**：`tile.rs` 新增 `global_pixel_center` 与 `tile_range_for_aabb`，使用 `div_euclid(256)` 计算 `tx_min..=tx_max`/`ty_min..=ty_max` 并安全钳制负坐标；所有光栅化路径改用全局像素中心；纸纹采样统一调用全局 `grain_mask_at(gx, gy, pressure)`。
- **代码变更**：`core/src/tile.rs`、`core/src/document.rs`、`core/src/watercolor.rs`、`core/src/paper.rs`。
- **边界处理**：覆盖普通画笔、legacy/v0.7、水彩与混色路径；越界像素被钳制，不产生越界瓦片访问。

## 本机验证
- **自动化测试**：`cargo test --manifest-path core/Cargo.toml` 全绿，含 `cross_tile_200px_dab_rasterizes_seamlessly_across_four_tiles`。
- **构建与部署**：`cargo check --manifest-path core/Cargo.toml --target aarch64-linux-android` 通过。
- **手动验证场景**：1. 四瓦片交界处 200px 圆点；2. 跨瓦片长笔画纸纹连续性；3. 画布负坐标侧越界绘制安全无崩溃。
