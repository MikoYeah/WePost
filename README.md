# WePost

> **极速、零账号、纯 Rust + GPUI 原生 GPU 渲染的全协议桌面 API 客户端**
>
> Cold start in **~0.2s** · Memory **45–95 MB** · Binary **~9–14 MB** · **100% Local-First & Offline**

[![Release](https://img.shields.io/github/v/release/MikoYeah/WePost?style=flat-square&color=6366f1)](https://github.com/MikoYeah/WePost/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/MikoYeah/WePost/ci.yml?style=flat-square&label=CI)](https://github.com/MikoYeah/WePost/actions)
[![License: GPL-3.0-only](https://img.shields.io/badge/License-GPL--3.0--only-blue.svg?style=flat-square)](LICENSE)

---

## ✨ 为什么选择 WePost？

| 维度 | **WePost (Pure Rust · GPUI)** | Postman / Apifox | Bruno / Insomnia |
| :--- | :--- | :--- | :--- |
| **底层架构** | **纯 Rust + GPUI (GPU 原生渲染)** | Electron + WebView | Electron + WebView |
| **冷启动速度** | **~0.2 秒** | 3 ~ 6 秒 | 1.5 ~ 4 秒 |
| **内存占用** | **45 ~ 95 MB** | 500 MB ~ 1.8 GB | 200 ~ 900 MB |
| **登录与隐私** | **零账号、零云端强绑定、100% 离线** | 强制登录 + 云同步 | 本地 / 部分强登 |
| **企业内网协议** | **原生支持 JRPC 插件 (Fat JAR) + WSDL/SOAP** | 不支持 / 需手拼 | 不支持 |
| **响应字段注释** | **行内 `// 注释` + 工作区共享词典 + 一键生成实体** | 仅 Apifox Schema | 不支持 |

---

## 🚀 核心特性

### 1. 全协议调试引擎
- **HTTP / HTTPS / HTTP2**：全局 Keep-Alive 连接池复用、自动 GBK / GB18030 / Shift-JIS 字符集解码、双向参数与 URL 同步、批量粘贴与批量编辑、Form-Data / URL-Encoded / JSON / XML / Text。
- **WebSocket (`WS`)**：基于纯 Rust `tokio-tungstenite` (`rustls`)，支持 `ws://` / `wss://` 实时双向消息流与自定义握手请求头。
- **SSE 流式响应 (`SSE`)**：实时事件流解析，适配 AI / LLM 流式输出调试。
- **GraphQL (`GQL`)**：专属 Query / Mutation + Variables (JSON) 上下双区编辑器。
- **gRPC (`GRPC`)**：纯 Rust 本地 `.proto` 文件解析自动生成 JSON 模板 + Server Reflection 反射探测 + 明文 h2c / TLS 切换。
- **WSDL / SOAP**：一键解析 WSDL 服务定义并生成可调用 SOAP 请求集合。
- **私有协议插件（JRPC 等）**：支持外部插件与独立 Fat JAR 加载，轻松调试 Java 内部 RPC 服务。

### 2. 高效联调与开发提效
- **响应字段行内 `// 注释` + 工作区共享词典**：在「响应示例」中为字段填写一次中文备注，同工作区所有接口响应自动显示行内 `// 注释`。
- **一键生成强类型实体模型**：结合响应 JSON 与已填字段注释，一键生成 **Java Entity (`@Data` + Javadoc)**、**TypeScript Interface**、**Go Struct**、**Rust Struct**。
- **JSONPath 实时提取过滤**：支持 `$.data.list[*].name`、`$..id` 实时过滤并一键复制。
- **7 种语言调用代码生成**：一键生成并复制 `cURL`、`Java (OkHttp)`、`Java (Hutool)`、`Python (requests)`、`JS (fetch)`、`Go (net/http)`、`Rust (reqwest)`。
- **智能编辑器体验**：无边框带行号高亮、JSON 代码块折叠（`▸`/`▾`）、实时 JSON 语法校验、括号/引号自动补全、跨行鼠标拖选与 `Shift+方向键` 选区、触控板双指捏合缩放、`{{` 环境变量实时补全、URL 栏粘贴 `curl` 自动识别。
- **Cookie 自动捕获与可视化管理**：按域名自动捕获 `Set-Cookie` 并随请求携带，状态栏直达管理。

### 3. 自动化测试、压测、Mock 与安全
- **前置 / 后置脚本（Rhai 沙箱）**：内置 `md5` / `sha256` / `hmacSha256` / `base64` / `jsonPath` / `assertStatus` / `extract`，带操作步数与内存上限安全防护。
- **跨集合编排（Flow Runner）+ 并发压测 + 本地 Mock Server + 内置 MCP Server**。
- **安全体检与合规**：JWT 过期实时预警、硬编码 Token/密码/API Key 一键安全体检、响应异常堆栈/密码泄露提示、W3C `traceparent` 自动注入、截屏脱敏模式、回收站可视化还原、便携绿色版（`wepost-portable`）。
- **多格式导入导出**：支持 Postman v2.1 / OpenAPI 3.0 / cURL / WSDL / 原 Vela·WePost 数据一键导入，以及 Postman v2.1 / OpenAPI 3.0 / Markdown API 文档 / Git 友好目录导出。

---

## 📦 下载与安装

前往 [GitHub Releases](https://github.com/MikoYeah/WePost/releases) 下载对应平台安装包：

- **macOS (Apple Silicon)**：`WePost-x.x.x-macos-arm64.dmg`
- **macOS (Intel)**：`WePost-x.x.x-macos-x64.dmg`
- **Windows (x64 安装版)**：`WePost-x.x.x-windows-x64-setup.exe`
- **Linux (Debian/Ubuntu 安装版)**：`WePost-x.x.x-linux-amd64.deb`

> macOS 首次打开如提示「无法验证开发者」，在终端执行：
> ```bash
> xattr -cr /Applications/WePost.app
> ```

---

## 🛠️ 从源码构建

需要 Rust 1.85+（2024 Edition）：

```bash
git clone https://github.com/MikoYeah/WePost.git
cd WePost
cargo run --release
```

运行单元测试：

```bash
cargo test
```

---

## 📄 开源协议

WePost 自 2026-12-18 起采用 [GNU General Public License v3.0 (GPL-3.0-only)](LICENSE) 开源协议（2026-12-18 之前的历史版本继续适用原 MIT 协议），并提供商业双许可授权（详见 [CONTRIBUTING.md](CONTRIBUTING.md) 与 [CLA.md](CLA.md)）。
