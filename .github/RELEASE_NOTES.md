## 更新日志（中文）

### WePost v0.1.0
- **轻量原生 API 客户端**：基于 Tauri v2 + Rust (`reqwest`/`tokio`) + React 19 + CodeMirror 6，支持 HTTP、GraphQL、SSE、WebSocket、原生 Rust gRPC 与可扩展插件（含 Java RPC 插件）。
- **内置 Rust 本地 Mock Server**：零依赖一键启动本地 Mock 服务（支持 `:id` / `{{id}}` 路径参数、模拟延迟、动态假数据模板 `{{uuid}}`/`{{timestamp}}`/`{{randomInt}}`/`{{randomName}}`/`{{randomEmail}}`、自动 CORS 与实时请求日志）。
- **离线交互式 HTML 文档 & OpenAPI 3.0 导出**：一键导出单文件离线交互式 HTML API 文档（含搜索、深浅色切换、参数表与 cURL 复制）及标准 OpenAPI 3.0.3 JSON。
- **多接口场景编排（Test Flow）**：支持多接口串行执行、从 JSONPath/Header 提取变量自动传递给后续步骤、循环次数/间隔/遇错中断与断言汇总，并附带 GitHub Actions 定时巡检模板。
- **本地优先与 AI 原生**：支持 `.wepost` 文件工作区与零依赖 MCP Server（`cli/wepost-mcp.mjs`），可直接接入 Antigravity / Claude Code / Cursor 进行接口调试。
- **安全与跨平台优化**：自动更新启用严格 TLS 校验与 `SHA256SUMS.txt` 哈希校验；适配 Windows/Linux 标题栏与快捷键提示；优化前端分包体积。

### 安装说明
- **macOS**：下载对应架构的 `.dmg`（Apple Silicon 选 `aarch64`，Intel 选 `x64`）拖入 Applications；首次打开如遇提示可执行 `xattr -cr /Applications/WePost.app`。
- **Windows / Linux**：下载 `.exe`/`.msi` 或 `.AppImage`/`.deb`/`.rpm` 直接安装。

---

## Release Notes (English)

### WePost v0.1.0
- **Lightweight Native API Client**: Built with Tauri v2 + Rust (`reqwest`/`tokio`) + React 19 + CodeMirror 6, supporting HTTP, GraphQL, SSE, WebSocket, native gRPC, and extensible plugins (including Java RPC).
- **Built-in Rust Local Mock Server**: One-click local HTTP Mock Server with parameterized routes (`:id` / `{{id}}`), configurable latency, dynamic fake data templates (`{{uuid}}`, `{{timestamp}}`, `{{randomInt}}`, `{{randomName}}`, `{{randomEmail}}`), automatic CORS, and live hit logs.
- **Offline Interactive HTML Docs & OpenAPI 3.0 Export**: Export any collection as a standalone offline HTML documentation site (searchable, dark/light theme, copyable cURL) or standard OpenAPI 3.0.3 JSON.
- **Multi-Step Test Flow Orchestration**: Chain requests sequentially with JSONPath/Header variable extraction across steps, loop/delay/stop-on-error controls, assertion summaries, and a scheduled GitHub Actions API monitor template.
- **Local-First & AI-Native**: Plain-text `.wepost` workspace sync and a zero-dependency stdio MCP Server (`cli/wepost-mcp.mjs`) for AI coding agents.
- **Security & Cross-Platform Polish**: Strict TLS verification + `SHA256SUMS.txt` checksum validation for updates, Windows/Linux topbar & shortcut adaptation, and split vendor chunks for faster startup.

### Installation Notes
- **macOS**: Download the matching `.dmg` (`aarch64` for Apple Silicon, `x64` for Intel) and drag `WePost.app` to Applications.
- **Windows / Linux**: Install via `.exe`/`.msi` or `.AppImage`/`.deb`/`.rpm`.
