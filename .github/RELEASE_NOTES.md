## 更新日志（中文）

### WePost v0.1.1
- **原生 WSDL / SOAP 导入与调用支持**：支持通过 `?wsdl` URL 拉取（走 Rust 后端无跨域、兼容代理与内网）、选择本地 `.wsdl`/`.xml` 文件或直接粘贴 XML；自动解析 WSDL 1.1/2.0 与 XSD 复杂类型，识别 SOAP 1.1/1.2 并生成带 `SOAPAction` 与完整 XML 信封的可调用请求集合。
- **SOAP / XML 请求体高亮**：当请求体为 XML/SOAP 或 `Content-Type` 包含 `xml` 时，编辑器自动启用 XML 语法高亮与折叠。
- **设置内一键导入原 Vela 数据**：打开「设置 → 工作区」可自动探测本机原 Vela（`com.vela.apiclient`）数据，点击即可无损一键迁移工作区、接口集合、环境变量、Cookie、历史记录、偏好设置及已安装插件（不修改原 Vela）。

### 安装说明
- **macOS**：在 `v0.1.0` 中点击「检查更新 → 立即更新并重启」即可静默升级至 `v0.1.1`，或下载对应架构的 `.dmg` 安装。
- **Windows / Linux**：下载 `.exe`/`.msi` 或 `.AppImage`/`.deb`/`.rpm` 直接安装。

---

## Release Notes (English)

### WePost v0.1.1
- **Native WSDL / SOAP Import & Calling**: Fetch from `?wsdl` URLs (via Rust backend with full proxy/intranet support and zero CORS issues), upload local `.wsdl`/`.xml` files, or paste raw WSDL XML; parses WSDL 1.1/2.0 and XSD complex types, auto-detects SOAP 1.1/1.2, and generates ready-to-send SOAP XML envelopes with `SOAPAction` headers.
- **XML / SOAP Syntax Highlighting**: Automatically enables CodeMirror XML syntax highlighting and folding for XML/SOAP request payloads.
- **One-Click Migration from Vela**: Added an automatic detector and one-click importer under **Settings → Workspace** to migrate workspaces, requests, environments, cookies, history, preferences, and installed plugins from a local Vela installation without modifying original Vela data.

### Installation Notes
- **macOS**: Click **Check for Updates → Update & Restart** in `v0.1.0` for silent in-place upgrade to `v0.1.1`, or download the matching `.dmg`.
- **Windows / Linux**: Install via `.exe`/`.msi` or `.AppImage`/`.deb`/`.rpm`.
