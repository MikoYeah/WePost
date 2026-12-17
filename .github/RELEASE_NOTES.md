## 更新日志（中文）

### WePost v0.8.5
- **轻量原生 API 调试客户端**：基于 Tauri v2 + Rust (`reqwest`/`tokio`) + React 19 + CodeMirror 6，支持 HTTP、GraphQL、SSE、WebSocket、原生 gRPC 与可扩展插件（含 Java RPC 插件）。
- **本地优先与 AI 原生**：支持 `.wepost` 文件工作区与零依赖 MCP Server（`cli/wepost-mcp.mjs`），可直接接入 Antigravity / Claude Code / Cursor 进行接口测试。
- **体验与安全优化**：常驻滚动条与加宽拖拽热区、自定义背景图（含位置/透明度/模糊度调节与防溢出校验）、自动更新启用严格 TLS 证书校验。

### 安装说明
- **macOS**：下载对应架构的 `.dmg`（Apple Silicon 选 `aarch64`，Intel 选 `x64`）拖入 Applications；首次打开如遇提示可执行 `xattr -cr /Applications/WePost.app`。
- **Windows / Linux**：下载 `.exe`/`.msi` 或 `.AppImage`/`.deb`/`.rpm` 直接安装。

---

## Release Notes (English)

### WePost v0.8.5
- **Lightweight Native API Client**: Built with Tauri v2 + Rust (`reqwest`/`tokio`) + React 19 + CodeMirror 6, supporting HTTP, GraphQL, SSE, WebSocket, native gRPC, and extensible plugins (including Java RPC).
- **Local-First & AI-Native**: Plain-text `.wepost` workspace sync and a zero-dependency stdio MCP Server (`cli/wepost-mcp.mjs`) for AI coding agents.
- **UX & Security Improvements**: Persistent scrollbars with wider grab targets, customizable workspace backgrounds with validation, and strict TLS verification for app updates.

### Installation Notes
- **macOS**: Download the matching `.dmg` (`aarch64` for Apple Silicon, `x64` for Intel) and drag `WePost.app` to Applications.
- **Windows / Linux**: Install via `.exe`/`.msi` or `.AppImage`/`.deb`/`.rpm`.
