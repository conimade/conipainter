# 工程文件格式与兼容性

ConiPainter 涉及以下磁盘格式：旧版 v0.1 `CONI` 工程、`.coniproj` v1（v0.2/v0.3）、v2（v0.4/v0.5）、v3（v0.6+）、独立笔刷库 `brush_library.json` 与 `.conibrush` 笔刷包（v0.7）。所有写入均采用原子写入流程，读取路径均为只读，不会修改或删除旧文件。

## 1. `.coniproj` v3（当前写入格式）

magic：`CONIPROJ`（8 字节）；`PROJECT_VERSION = 3`；`MIN_READ_VERSION = 1`。32 字节头部与 v2 完全一致（version 字段为 3），纸纹块紧跟在头部之后、缩略图之前：

| 偏移/区段 | 内容 |
| --- | --- |
| `[0..8)` | `CONIPROJ` magic |
| `[8..12)` | `u32` version（当前为 3） |
| `[12..16)` | `u32` width |
| `[16..20)` | `u32` height |
| `[20..24)` | `u32` dpi |
| `[24..28)` | `u32` 缩略图字节数 |
| `[28..32)` | 保留标志位 |
| 接下来 | `u32 paper_len` + LZ4 压缩的 bincode `PaperBlockMeta { config: PaperConfig }` |
| 接下来 | `u32 custom_len` + LZ4 压缩的 512×512 单通道高度图（262144 字节，无自定义纸纹时为 0） |
| 接下来 | 256×256 JPEG 封面缩略图（JPEG 质量 85），画廊列表仅读取该区段 |
| 接下来 | `u32 meta_len` + LZ4 压缩的 bincode `ProjectMeta`（与 v2 结构相同） |
| 接下来 | `u32 tile_count` + 逐瓦片：`layer_id`、`x`、`y`、`u32 len`、LZ4 压缩像素（256×256 预乘 RGBA） |

纸纹块不包含在 `ProjectMeta` 中，因此 v2 元数据 schema 保持不变。读取 v3 时，若自定义纸纹缺失或损坏则回退到默认“细纹素描纸”配置。

## 2. `.coniproj` v2（v0.4/v0.5，只读兼容）

magic 与 32 字节头部同 v3，version 字段为 2，头部后直接是缩略图（无纸纹块）。读取时默认使用 `FineSketchPaper` 纸纹配置；画廊重命名/复制工程时原样保留 v2 字节布局，首次在 v0.6 中编辑并保存时写入 v3。

`ProjectMeta` 字段：`name`、`width`、`height`、`dpi`、`bg_color`、`stabilizer_level`、`active_layer_id`、`next_layer_id`、`next_layer_number`、`created_at_ms`、`modified_at_ms`、`layers[]`。每个 `LayerMeta` 包含 `id`、`name`、`is_visible`、`is_locked`、`opacity`、`solid_color`、`is_background`、`tile_count`，以及 v2 新增的：

- `blend_mode`：`BlendMode` 序列化值（0–12）
- `alpha_locked`：布尔

## 3. `.coniproj` v1（v0.2/v0.3，只读兼容）

整体布局、magic 与 v3 相同，version 字段为 1。元数据使用独立的 `ProjectMetaV1` / `LayerMetaV1` 影子结构体反序列化，再转换为当前 `ProjectMeta`，并默认使用 `FineSketchPaper` 纸纹：

- 缺失的 `blend_mode` 默认 `Normal`（0）；
- 缺失的 `alpha_locked` 默认 `false`。

读取时按 header 中 version 分支（`version <= 1` 走 V1 影子读取），因此旧工程可直接打开并继续编辑，再次保存时写入 v3。已有测试验证 v1/v2 文件可读且视觉像素不变。

## 4. 旧版 v0.1 `CONI` 工程

v0.1 使用 `CONI` magic（`core/src/project.rs`）与旧 `ProjectFileV1` 编码。读取路径保留在 `project::load_project` 中，用于：

- 测试与离线工具兼容；
- 首次启动/画廊迁移 `project_v2::migrate_legacy_autosave`：若存储目录存在旧 `autosave.coniproj` 且尚未迁移，则只读解析并另存为 `projects/<timestamp>_<suffix>.coniproj`，随后写入 `.legacy_v01_migrated` 标记；原旧文件不被修改或删除。

## 5. 原子写入

`project_v2::atomic_write_stream` 与 `project::atomic_write` 统一流程：

1. 在目标文件同目录创建临时文件（`.tmp`）；
2. 流式写入全部内容并 `flush` + `sync_all`（fsync）；
3. 关闭后重命名覆盖目标文件（Windows 下使用替换语义）；
4. 中途失败清理临时文件，保证原文件始终完整。

该原则同样适用于自动保存、PSD 导出等文件写入操作，详见根目录 [AGENTS.md](../AGENTS.md)。

## 6. 自动保存与崩溃恢复

- 引擎在内容变更后安排防抖自动保存；应用进入后台（`onStop`）时通过 `nativeFlushAutosave` 同步刷盘，低内存时压缩历史并释放 GPU 缓存。
- 当前打开工程记录在 session 中；进程异常退出后重新启动会直接恢复该工程，若文件损坏则清理 session 回到画廊，不覆盖已有工程。

## 7. 兼容性约定

- 不修改 `ProjectMetaV1`/`LayerMetaV1` 与 v1 字节布局；新增字段只追加到当前版本结构体，并通过 serde 默认值/转换函数保证旧文件可读。
- 不提高 `MIN_READ_VERSION` 以丢弃旧版本；若未来需要新格式，必须保留旧版本读取路径或提供显式无损迁移。


## 6. v0.7 笔刷库与 `.conibrush` 笔刷包

- 笔刷库独立存储于应用存储目录的 `brush_library.json`（schema 版本、内置笔刷覆盖项、自定义笔刷、自定义分组、分组归属、当前选中 UUID、下一个纹理 ID、自定义笔尖映射），写入遵循 `.tmp` → `fsync` → 原子重命名；旧 `brush_presets.json` 与 `.coniproj` v3 格式保持不变。若该文件缺失或损坏，内存回退到 35 款内置笔刷且不覆盖原文件，直到用户下次显式保存前先备份为 `.bak`。
- 自定义 256×256 单通道笔尖纹理存放于 `brushes/textures/<texture_id>.png`，自定义纹理 ID 从 1000 开始；内置纹理 ID 为 0（程序化圆形）与 101–104、201–202、301–304、401–405、501–505、601–603、701–704。
- `.conibrush` 笔刷包为自包含格式：

| 区段 | 内容 |
| --- | --- |
| 头部 `[0..8)` | magic `CONIBRSH`（8 字节） |
| `u16` | 版本号（当前为 1） |
| `u16` | 标志位（保留，0） |
| `u32` | 笔刷数量 |
| `u32` | 压缩 payload 字节长度 |
| `u32` | 未压缩 bincode payload 的 CRC32 |
| 接下来 | `lz4_flex::compress_prepend_size` 压缩的 bincode payload：`Vec<BrushDescriptor>`、128×128 波形 PNG 缩略图、去重的 256×256 单通道自定义笔尖纹理表 |

导入时先在内存完成头部、CRC32 与反序列化校验，失败不修改笔刷库；校验通过后才原子写入库文件与纹理文件。
