# AGENTS.md — ConiPainter 项目开发与安全宪章

本文件是 AI Coding Agents（OpenCode / Claude Code / Cursor 等）在 ConiPainter 仓库工作的**最高优先级行为准则**。在编写、修改或删除任何代码、配置与脚本前，必须严格遵守以下条款。


## Build & Toolchain Rules
- **Cargo Wrapper (`mbx`)**: 本环境已配置 `mr-boxington` (`mbx`) 全局编译缓存垫片。`Get-Command cargo` 解析到 `mbx` 的 shim 路径属于**正常预期行为**，严禁将其视为损坏环境，也不要修改构建脚本去硬编码绕过它（如强行替换为 `~/.cargo/bin/cargo.exe`）。
- 仅当直接执行 `cargo --version` 返回非零退出码时，才允许回退使用 `$HOME\.cargo\bin\cargo.exe`。


## Windows Shell Rules
- Current OS is Windows , You can use ( `pwsh.exe`), if failed, then `powershell.exe`. Never generate Linux/POSIX commands (`grep`, `sed`, `awk`, `cat`, `head`, `tail`, `ls -la`, `rm -rf`, `export`, `which`).
- Prefer OpenCode built-in tools (`read`, `edit`, `write`, `glob`, `grep`) for file reading and searching instead of shell commands.
- When shell commands are needed, use native PowerShell cmdlets (`Get-Content`, `Select-String`, `Get-ChildItem`, `Remove-Item -Recurse -Force`, `$env:VAR=...`).
- all python code/script/file should using `uv` to run, if `uv` not install, install `uv` first

## PowerShell Environment Rules (`pwsh` 7+ vs. `powershell` 5.1)

1. **Check the Host Version First**
   - Always check `$PSVersionTable.PSVersion.Major` if environment behavior is uncertain.
   - `pwsh.exe` = PowerShell 7+ (.NET Core / .NET 8+).
   - `powershell.exe` = Windows PowerShell 5.1 (.NET Framework 4.x).

2. **Syntax & Operators (Do NOT use PS 7+ syntax in PS 5.1)**
   - **Ternary operator (`?:`)**: Supported in `pwsh` 7+, **syntax error** in 5.1. Use `if (...) { ... } else { ... }`.
   - **Pipeline chain operators (`&&` and `||`)**: Supported in `pwsh` 7+, **invalid** in 5.1. Use `; if ($LASTEXITCODE -eq 0) { ... }` or `-ErrorAction Stop` with `try/catch`.
   - **Null-coalescing (`??` and `??=`)**: Supported in `pwsh` 7+, **syntax error** in 5.1. Use `if ($null -eq $var) { ... }`.

3. **File Encoding (Crucial for UTF-8 & Non-ASCII Characters)**
   - **`pwsh` 7+**: Defaults to **UTF-8 without BOM** across `Out-File`, `Set-Content`, and `>`.
   - **`powershell` 5.1**: Defaults to **UTF-16 LE** (`>` / `Out-File`) or **Windows ANSI/GBK** (`Set-Content`), and reads UTF-8 files without BOM as ANSI (causing garbled text).
   - **Rule**: When writing scripts compatible with both, explicitly pass `-Encoding UTF8` (or use `[System.IO.File]::WriteAllText($path, $text, [System.Text.UTF8Encoding]::new($false))` for strict UTF-8 without BOM).

4. **Cmdlet Parameter & Behavior Differences**
   - **`Invoke-RestMethod` / `Invoke-WebRequest`**:
     - In `powershell` 5.1, `Invoke-WebRequest` uses Internet Explorer's DOM parser unless `-UseBasicParsing` is passed (which fails in headless/Server Core environments). Always include `-UseBasicParsing` if 5.1 compatibility is needed.
     - In `pwsh` 7+, HTTP errors throw an exception by default, and `-SkipHttpErrorCheck` is available (not in 5.1).
   - **`ConvertFrom-Json`**:
     - `-AsHashtable` exists in `pwsh` 7+ only; `powershell` 5.1 only outputs `PSCustomObject`.
   - **`Get-ChildItem` / `Remove-Item`**:
     - Symbolic links and junctions behave differently (`-FollowSymlink` and `-Depth` edge cases). In 5.1, `Remove-Item -Recurse` on directory junctions can traverse into target folders if not handled carefully.
   - **`Start-Process`**:
     - `-ArgumentList` in 5.1 struggles with empty strings or nested quotes compared to `pwsh` 7+.

5. **Module & Execution Policy**
   - `pwsh` 7+ and `powershell` 5.1 have **separate module paths** (`Documents\PowerShell\Modules` vs. `Documents\WindowsPowerShell\Modules`) and **separate `$PROFILE` paths**.
   - Windows-only legacy modules (like older WMI `Get-WmiObject`) are removed in `pwsh` 7+; always prefer CIM cmdlets (`Get-CimInstance`), which work in both.


## 1. 执行纪律与防死循环规范（Execution Rules）

- **行动优先（Action Over Deliberation）**：调用工具前，分析思考不超过 3 句话。立即通过读取文件、运行命令或局部修改来验证假设，禁止空想。
- **拒绝分析瘫痪（No Analysis Paralysis）**：遇到多种实现方式时，选择最简单、可工作的方案直接落地，通过编译器和测试结果来验证，而非在思考中反复权衡。
- **严格循环限制（Strict Loop Limit）**：在没有产生实质性状态变更（如修改代码、运行新测试、切换排查方向）之前，严禁重复相同的推理步骤或反复重读同一份文件。

## 2. 工作区导航与必读顺序（Context Navigation）

修改代码前，必须按顺序检查以下项目文档（若文件存在）：

1. **需求与架构设计**：阅读 `README.md` 与 `CHANGELOG.md`，确认当前版本（v1.0.2 / versionCode 12）的功能范围与架构边界，将其作为唯一真实来源（Source of Truth）。
2. **开发与安全宪章**：阅读本文件（`AGENTS.md`），确认数据安全红线与技术栈约束。
3. **原子化任务清单**：
   - 若存在 `TASKS.md`，每次**仅领取 1 个未完成的 `[ ]` 任务**。完成编码并验证通过后，标记为 `[x]`，git commit 后再进入下一个任务。已经完成的任务移动到 archives 里面，然后从 TASKS.md 里面删除。
   - 在修复代码库中的问题后，阅读根目录下的 **[`PROBLEMS_REPORTS_SPEC.md`](./PROBLEMS_REPORTS_SPEC.md)**, 标准化地记录问题分析与修复过程。所有修复的问题都必须在 `problems/` 目录下生成对应的分析报告，以便于知识沉淀、代码审查和后续回溯。

## 3. 数据安全与持久化红线（最高优先级）

保障用户数据（数据库、本地文件、工程存档、配置项、笔刷包 `.conibrush`）的完整性与向后兼容性是最高原则：

1. **严禁破坏性数据库与存储操作**
   - 禁止自动清空/重建：严禁使用 `fallbackToDestructiveMigration()`（Android Room）、`DROP TABLE`、`TRUNCATE` 或在 Schema 变更时直接删除旧表/旧文件重建。
   - **强制增量迁移（Migration）**：任何数据结构变更（表字段、JSON/二进制存档结构、`.conibrush` 包格式版本、笔刷描述符 JSON 字段）必须编写显式的无损迁移脚本，确保旧版本用户数据平滑升级，新增字段必须提供安全默认值。
   - **逻辑删除优先**：业务层用户数据删除默认采用软删除（`is_deleted` 标记或移入回收站），除非用户明确要求物理删除且代码中有二次确认机制。

2. **严禁直接覆盖写入用户文件（防损坏原则）**
   - **强制原子写入（Atomic Write）**：保存或修改任何用户文件（工程存档、配置、导出缓存、笔刷包）时，绝对禁止直接打开原文件覆盖写入。
   - **标准写入流程**：`写入临时文件 (.tmp) → 校验完整性/刷盘 (fsync) → 备份旧文件 (.bak，可选) → 原子重命名覆盖原文件 (rename)`。

3. **并发与主线程安全**
   - 文件 I/O、网络请求、大批量数据解析与重计算必须在后台线程或异步运行时执行，严禁阻塞 Android UI 主线程或 Rust 核心渲染/事件循环。

4. **密钥与敏感信息隔离**
   - 严禁在代码中硬编码任何 API Key、私钥、密码或 Token，严禁将敏感凭证写入日志或提交至 Git 仓库。

## 4. 变更前强制确认机制（Stop-and-Ask Gate）

执行以下高风险操作前，**必须停止编码，向开发者列出影响范围与迁移/回滚方案，获得明确批准后再动手**：

1. **核心契约与 Schema 变更**：修改数据库表结构、公共 API 接口签名、JNI 桥接契约、`.conibrush` 包格式版本或笔刷描述符 JSON 的持久化结构。
2. **底层存储与迁移逻辑变更**：修改数据保存、读取、序列化及版本升级的底层核心代码。
3. **批量数据操作**：编写涉及全表更新（`UPDATE`）或批量删除/清理文件（`DELETE`）的逻辑。
4. **核心工程配置变更**：修改受保护的核心目录（如 `migrations/`、`scripts/`、CI/CD 配置）。

## 5. 架构边界与技术栈约束

- **技术栈锁定**：严格遵循 **Rust 核心引擎（稀疏瓦片存储、EGL/OpenGL ES 3.2 渲染、JNI 桥接）+ Jetpack Compose（Kotlin）** 的技术栈，严禁擅自引入未经批准的重型框架、外部渲染引擎或冲突依赖。
- **职责解耦**：保持 Compose UI 层、业务逻辑层与 Rust 核心引擎/存储层的边界清晰。禁止在 Compose 胶水层或 ViewModel 中掺杂核心绘制算法或底层瓦片存储逻辑。

## 6. 调试隔离与命令行操作禁令

1. **严禁污染真实数据**：编写测试代码、Mock 脚本或使用 ADB 调试时，必须使用独立的临时目录或独立的测试包名/存储路径，严禁读写用户的真实业务目录。
2. **禁止破坏现场式调试**：排查 Bug 时，**严禁建议或执行卸载重装、`pm clear` 清除应用数据等破坏现场的操作**，必须通过日志分析与无损修复解决问题。
3. **高危 Git 与代码操作禁令**：
   - **严禁执行** `git reset --hard`、`git clean -fd`、`rm -rf` 或 `git push --force`。
   - **严禁**为了绕过编译或 CI 报错而删除已有单元测试、注释断言、关闭静态检查或吞掉异常/错误。

## 7. 单任务原子化验证门禁（Verification Gate）

每次仅完成 1 个任务，修改完成后必须运行项目对应的自动化校验命令，全部通过后方可结束当前任务：

- **Rust 核心测试**（不依赖 Android 设备）：
  ```bash
  cargo test
  ```
- **Android 构建与测试**：
  ```bash
  ./gradlew assembleDebug
  ./gradlew testDebugUnitTest
  ```
- **本地安装验证**（如涉及 UI 或 JNI 层变更）：
  ```bash
  adb install -r app/build/outputs/apk/debug/app-debug.apk
  ```