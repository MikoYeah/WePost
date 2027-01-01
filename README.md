<div align="center">

<img src="assets/icons/icon.png" width="96" height="96" alt="WePost Logo" />

# WePost

**让人顺手，让 AI 好用** · *Built for engineers, ready for AI*

极速、零账号、纯 Rust + GPUI 原生 GPU 渲染的全协议 AI-Native 桌面 API 客户端

Cold start in **~0.2s** · Memory **45–95 MB** · Installer **~12 MB** · **100% Local-First & Offline**

[![Release](https://img.shields.io/github/v/release/MikoYeah/WePost?style=flat-square&color=3b82f6)](https://github.com/MikoYeah/WePost/releases)
[![CI](https://img.shields.io/github/actions/workflow/status/MikoYeah/WePost/ci.yml?style=flat-square&label=CI)](https://github.com/MikoYeah/WePost/actions)
[![License: GPL-3.0-only](https://img.shields.io/badge/License-GPL--3.0--only-blue.svg?style=flat-square)](LICENSE)
[![Rust 2024](https://img.shields.io/badge/Rust-2024%20Edition-orange.svg?style=flat-square)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-macOS%20%7C%20Windows%20%7C%20Linux-6366f1.svg?style=flat-square)](https://github.com/MikoYeah/WePost/releases)

[设计哲学](#-设计哲学为什么不是又一个-postman) · [下载安装](#-下载与安装) · [客观对比与选型](#-为什么选择-wepost客观对比与选型) · [AI 源码到联调闭环](#-ai-native-与双向-mcp-真实工作流) · [政企内网与跳板机](#-国企--金融--封闭内网优势) · [CLI 与 Git 协作](#-原生-rust-wepost-cli-与-git-协作)

</div>

---

## 🎯 设计哲学：为什么不是“又一个 Postman”？

许多开发者第一次看到 WePost 同时具备 **全协议调试 + Typora 级文档/原生 Mermaid + 脚本 `callApi` 编排 + 双向 MCP + AI 评测矩阵** 时，都会问同一个问题：*“把这么多能力装进一个客户端，会不会变得臃肿难维护？”*

WePost 的答案建立在三条严格的工程纪律之上：

1. **界面做薄（Yaak 级的日常克制），能力按需下沉**：
   日常高频发请求永远只有清爽的「**集合树 · 请求/文档 · 响应**」三栏主干，无账号弹窗、无云端广告、无多余视觉噪音；并发压测、Mock 服务、WSDL 导入、MCP 调试器、AI 多模型横评等重武器全部收敛在二级面板与 `⌘K` 命令面板中，不用时零干扰。
2. **颠覆“人伺候工具”的工作流（AI 读源码 → 桌面 UI 实时落盘）**：
   传统轻量工具再简洁，仍需要人手填几十个字段、手写加签脚本、事后再去别的软件补接口文档。WePost 将**接口调试、可视化流程图文档与双向 MCP Server** 放进同一个原生进程，是为了形成真正的 **AI 共创闭环**：
   ```mermaid
   flowchart LR
       A["AI Agent 阅读后端源码"] -->|"双向 MCP 实时推送"| B["WePost 自动生成接口 + 前置加签/callApi 脚本"]
       B -->|"同屏生成"| C["Typora 级文档 + 原生 Mermaid 业务流程图"]
       C -->|"工程师只做一件事"| D(["审阅并点击「发送」联调"])
   ```
3. **内核做厚、UI 解耦（纯 Rust `libwepost` + ~200 项跨平台测试门禁）**：
   放弃 Electron / WebView 并非炫技，而是为了在 **600+ 接口大集合、25,000 行大响应 JSON 折叠、长驻后台** 时依然保持 **~0.2s 冷启动与 45–95 MB 内存**。所有协议、脚本沙箱、加密 Vault、语义 Diff、MCP 引擎均沉淀在零 UI 依赖的 `libwepost` / `wepost-core` 核心库，由桌面端与单文件 `wepost-cli` 共用，并通过近 200 项单元与端到端集成测试在 Ubuntu / Windows / macOS 多平台验证。

---

## 🖼️ 界面预览

![WePost v3.2.3 Desktop Showcase](assets/showcase/hero-dark.png)

<table>
  <tr>
    <td width="50%">
      <img src="assets/showcase/docs-mermaid-light.png" alt="Typora-grade Docs & Native Mermaid Flowchart" />
      <p align="center"><sub>Typora 级接口文档 · 可视化表格 · 原生 Mermaid 流程图 · 响应折叠</sub></p>
    </td>
    <td width="50%">
      <img src="assets/showcase/ai-mcp-eval.png" alt="AI Multi-Model Eval Matrix" />
      <p align="center"><sub>AI 多模型并发评测矩阵（TTFT / tok/s / USD 成本横评）</sub></p>
    </td>
  </tr>
  <tr>
    <td colspan="2" align="center">
      <img src="assets/showcase/diff-auth-security.png" width="72%" alt="Semantic JSON Diff & Auth" />
      <p align="center"><sub>语义 JSON Diff · OAuth 2.0 PKCE & AWS SigV4 · 10 语言代码生成</sub></p>
    </td>
  </tr>
</table>

---

## ✨ 为什么选择 WePost？（客观对比与选型）

| 维度 | **WePost v3.2.3** | **Yaak** | **Bruno** | **Hoppscotch** | **Postman / Apifox** |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **底层架构** | **Pure Rust + GPUI 0.3（GPU 直绘，零 WebView）** | Tauri + WebView | Electron | Web / PWA / Tauri | Electron（重型） |
| **冷启动 / 内存** | **~0.2s / 45–95 MB** | 优 / ~120–200 MB | 中 / ~200 MB+ | 视浏览器而定 | 慢 / 400 MB–1.8 GB |
| **本地优先 & 隐私** | **零账号、100% 离线、导出默认脱敏** | 本地加密 + Git | 纯文件 `.bru` Git | 云端或自建后端 | 强绑定云端账号 |
| **内网跳板机穿透** | **单接口级 SSH 跳板机隧道（禁转发自动回退）** | 无内置 SSH 跳板机 | 无内置 SSH 跳板机 | 依赖代理 / Agent | 无内置 SSH 跳板机 |
| **脚本联动编排** | **一行 `callApi("目录/接口")` 复用已有接口与代理** | 基础脚本 / 链式引用 | JS 脚本 | JS 脚本 | `pm.sendRequest`（需手写全套参数） |
| **接口文档与流程图** | **Typora 级实时表格 + 原生 Mermaid + `[[接口引用]]`** | 基础 Markdown | 基础 Markdown | 基础文档 | 重度云端文档 |
| **协议覆盖** | **HTTP/GQL/WS/SSE/原生 gRPC/WSDL/Java RPC/MCP** | HTTP/GQL/WS/SSE/gRPC | HTTP/GQL/WS/gRPC | HTTP/GQL/WS/SSE/MQTT | HTTP/GQL/WS/gRPC/Dubbo |
| **AI & Agent 协同** | **12 工具双向 MCP Server（实时改 UI）+ Eval 矩阵** | 基础 / 插件 | 基础 / 无 | 云端 AI 辅助 | Postbot / 云端 AI |
| **Git 协作 & CI** | **确定性排序 Git 目录双向同步 + 零 Node 单文件 CLI** | Git 目录同步 | `.bru` Git + Node CLI | 自托管团队共享 | 云端同步 + Node CLI |

### 🧭 坦诚的选型建议
- 如果你只调标准公网 REST 接口、偏好成熟 WebView 生态且完全不需要文档流程图、SSH 跳板机或 AI Agent 联动：**Yaak** 和 **Bruno** 都是非常优秀的轻量工具。
- 如果你处于 **中大型后端研发、政企/金融内网、存量多协议混合、或重度 AI 辅助开发（Cursor / Claude / Antigravity）** 场景——需要**挂 SSH 跳板机直连内网测试服、调 Java RPC / WSDL / 原生 gRPC、前置自动加签与跨接口 `callApi` 取 Token、把复杂祖传业务逻辑沉淀为同屏 Mermaid 流程图文档、且数据绝不能上公有云**——**WePost 就是专门为你造的利器**。

---

## 🏢 国企 / 金融 / 封闭内网优势

在断网、强保密、存量协议复杂的封闭内网环境中，WePost 相比强制登录上云的 Postman 具备显著合规与效率优势：

- **单接口级 SSH 跳板机直连（免手工开终端隧道）**：可直接为指定接口或环境绑定内网白名单 SSH 跳板机（支持公私钥/密码与预设持久化），自动按需建立本地 SOCKS5 动态转发；若远端 `sshd` 配置了 `AllowTcpForwarding=no`，自动无感回退为受控远程调用，重启后保持绑定状态。
- **数据 100% 不出内网**：零账号体系、零云端同步、零遥测外联；支持自定义内网根证书 CA（`WEPOST_CA_CERT_PEM`）与便携模式（`WEPOST_DATA_DIR`）。
- **Vault `enc:v2` 本地加密与默认脱敏**：采用 RFC 5869 HKDF-SHA256 独立加密/MAC 子密钥 + AAD 上下文绑定 + `Zeroizing` 内存清零；导出 Markdown / OpenAPI / Postman / Git 目录默认将密钥替换为 `{{REDACTED}}`。
- **全屏防泄密动态水印**：支持自定义 SVG 与动态工作区/环境/时间戳水印，满足投屏评审、外包驻场联调的防截屏泄密要求。
- **存量政企协议开箱即用**：内置 **SOAP / WSDL 导入**、**Java RPC 插件（含 JEP-290 风格反序列化白名单与 `--daemon` 常驻）**、**GBK / GB18030 自动解码**。
- **断网 CI 单文件落地**：原生 Rust `wepost-cli` 无 Node.js/npm 运行时依赖，直接放入内网 Jenkins / GitLab Runner 即可执行回归并输出 JUnit XML。

---

## 🚀 v3.2.3 核心特性

### 1. Typora 级接口文档与原生 Mermaid 流程图
- **所见即所得 Markdown 编辑器**：支持 `阅读 / 编辑 / 源码` 无缝切换、全文档统一 `⌘Z / ⌘⇧Z` 撤销重做、CJK IME 组合输入光标跟随与安全代码块围栏编辑。
- **就地可视化表格编辑**：直接在网格中编辑表格，无需面对原始 `|---|` 管道符；支持 `6 × 8` 维度网格选择器、单元格右键行列菜单与 `Tab` / `⌘↩` / `⌘⇧↑` 等全键盘操作。
- **跨文档 `[[接口名]]` 双向引用**：在文档中通过 `+ 插入 → 引用接口` 写入 `[[接口名]]` WikiLink，点击即可无缝跳转到目标接口文档，并支持 `← 返回` 历史导航栈与可点击引用卡片。
- **自适应文档大纲（TOC）**：宽屏/放大模式（`≥ 960px`）自动在正文右侧停靠常驻目录轨，窄屏/分栏模式自动切换为悬浮目录气泡，点击章节平滑滚动定位。
- **纯 Rust GPUI 原生 Mermaid 流程图引擎**：内置 `flowchart TD / LR` 矢量布局与渲染引擎，支持自适应多行换行、避障正交连线、异常状态（4xx/5xx）高亮，以及**阅读模式流水脉动动效**（可在设置页开关与调节流速）。

### 2. 全协议原生引擎
- **Pure-Rust 原生动态 gRPC（零 `grpcurl` 依赖）**：基于 `h2` + `tokio-rustls`（ALPN `h2`）实现明文 `h2c` 与 TLS 调用；内置 `.proto` 解析器与 `FileDescriptorProto` 二进制解析器，支持 **Server Reflection（`v1` / `v1alpha` 自动回退）**、Unary、Client Streaming 与 Server Streaming 多帧响应解码，以及 16MB gzip 解压炸弹保护。
- **HTTP / HTTPS / HTTP2**：全局 Keep-Alive 连接池复用、双向参数与 URL 同步、Form-Data / URL-Encoded / JSON / XML / Text、自动 `Set-Cookie` 捕获管理。
- **WebSocket (`WS`) / SSE (`SSE`)**：纯 Rust `tokio-tungstenite` (`rustls`)，事件驱动 `async_channel` 唤醒 + 33ms 批合并渲染、30s Ping 心跳与优雅 Close 握手。
- **GraphQL (`GQL`)**：Query / Mutation + Variables JSON 双区编辑器。
- **WSDL / SOAP & Java RPC 插件**：一键解析 WSDL 生成请求集合；外部插件支持独立 Fat JAR 与 `pluginConfig` 透传。

### 3. AI-Native 与双向 MCP 真实工作流
- **内置双向 MCP Server（12 个 AI 工具 · 桌面 UI 实时热同步）**：
  - 不只是“让 AI 查接口”，而是让 Cursor / Claude / Antigravity / Cline **在阅读后端 Controller / Proto / Service 源码的同时，直接操作你正在使用的 WePost 桌面界面**：自动创建/更新接口（`upsert_request`）、注入前置加密与依赖编排脚本（`set_request_scripts`）、撰写带 Mermaid 流程图的接口文档（`set_request_docs`）、发起真实联调并读取响应排障（`execute_request` / `get_last_response`）、回填响应字段中文注释字典（`update_field_notes`）。
  - 默认启用 **256-bit 持久化 Bearer 鉴权**、严格回环 `Host` 校验（防 DNS Rebinding）与默认拒绝跨源 CORS（可通过 `WEPOST_MCP_ALLOW_ORIGINS` 按需放行）。
  ```json
  {
    "mcpServers": {
      "wepost": {
        "url": "http://127.0.0.1:4524",
        "headers": {
          "Authorization": "Bearer <在设置页一键复制>"
        }
      }
    }
  }
  ```
- **原生 MCP Client 调试器（`PowerTab::McpClient`）**：一键填入本机 WePost MCP 或连接任意外部 HTTP MCP Server，发现 Tools / Resources / Prompts 并发起参数化实时调用。
- **AI 流式观测与多模型并发评测矩阵（`PowerTab::AiEval`）**：支持 OpenAI / Anthropic / Gemini / Ollama 协议的 TTFT、tok/s、Thinking 推理链、ToolCall 追踪与 USD 成本估算；同一 Prompt 并发横评多个模型，横向对比延迟、吞吐与费用。

### 4. 研发提效、脚本联动编排与企业级鉴权
- **脚本内一键调用工作区接口（`callApi` 轻量代码编排）**：
  - 告别 Postman `pm.sendRequest` 手写整套 URL/Headers/Body 的繁琐——通过脚本栏 **`+ 引入接口`** 搜索选中工作区已有接口，一行 `let res = callApi("授权认证/登录接口");` 即可自动复用该接口的环境变量、Headers、代理/SSH 跳板机及前后置脚本（带循环调用拦截与 3 层嵌套保护），拿到 `res.json` 或 `jsonPathOf(res, "$.data.token")` 直接注入当前请求。
- **语法高亮脚本引擎（Pre / Post Scripts）**：内置行号、当前行高亮与实时 JS/Rhai 语法高亮编辑器；前置脚本支持读取 `req_body` 并通过 `setBody()` / `setUrl()` / `setParam()` 在发送前动态改写请求（如明文密码自动转 SHA-256 摘要、动态 HMAC 加签）。
- **工作区专注放大模式（Zen Mode `⌘⇧F`）**：一键最大化主工作区（独立隐藏侧边栏、顶栏与状态栏），专注长文档阅读或复杂响应排查。
- **SSH 跳板机与多协议代理持久化**：支持 HTTP / HTTPS / SOCKS5 代理与 SSH 跳板机隧道，重启自动保留选中状态。
- **大响应体虚拟滚动与 JSON 折叠**：最高支持 25,000 行虚拟滚动响应体与统一层级折叠箭头，兼具 64KB 超长行保护。
- **双响应语义 Diff（`RespTab::Diff`）**：将任意响应固定为基准（或对比已保存示例），支持「语义 JSON 变更卡片（ADD / DEL / CHG / TYPE）」与「Unified 文本行级 Diff」瞬切。
- **OAuth 2.0 PKCE (S256) & AWS SigV4**：一键生成 RFC 7636 `code_verifier` / `code_challenge`；发送时自动对最终 URL 与请求体计算 `AWS4-HMAC-SHA256` 并注入签名头。
- **RFC 9535 JSONPath**：支持过滤表达式 `[?(@.price >= 30 && @.inStock == true)]`、嵌套通配、递归查询及深度/命中数安全限流。
- **响应字段注释字典 → 4 语言实体 + OpenAPI Schema 推断**：一次填写中文注释，全工作区自动展示行内 `// 注释`，并联动生成 **Java `@Data`**、**TypeScript Interface**、**Go Struct**、**Rust Struct**。
- **10 语言代码生成（防命令注入）**：`cURL`、`Python requests`、`Python httpx`、`JS fetch`、`TS fetch`、`Go net/http`、`Rust reqwest`、`Java OkHttp`、`C# HttpClient` 以及专用 `WS`（`websocat`）/ `GRPC`（`grpcurl`）。
- **全格式导入导出**：支持 **Postman v2.1**、**Apifox**、**Bruno**、**Insomnia**、**HAR 1.2**、**OpenAPI 3.0 JSON & YAML**、**Swagger 2.0**、**Windows cmd/PowerShell/POSIX cURL**；支持确定性排序 Git 目录双向协作导出与 Flow Runner **JUnit XML** 报告导出。
- **工具箱升级**：内置 Base64、URL 编解码、JWT 解码与 **HS256 验签**、MD5 / SHA-256 / HMAC-SHA256、Hex、UUID v4、Unix ↔ ISO-8601。
- **流畅桌面体验**：4 大主题预设（`Antigravity` / `Fluent` / `Linear` / `Bruno`）、CJK IME 组合输入下划线渲染、Windows `AltGr` 兼容、虚拟列表 + 64KB 超长行保护、轻量 `ui_state.json` 拆分落盘、350ms 防抖原子写入。

---

## ⚡ 原生 Rust `wepost-cli` 与 Git 协作

集合支持导出为**确定性排序（Deterministic Git Directory）的纯文本目录结构**（自动剥离敏感凭据为 `{{REDACTED}}`），方便直接提交 Git 进行干净的 PR Diff 评审；配合**零 Node.js 运行时依赖**的单文件 `wepost-cli`，在任何断网 Linux / Windows CI Runner 上开箱即跑：

```bash
# 运行集合并输出 JUnit XML 报告（支持环境变量注入）
wepost-cli run ./my-api --env prod --var TOKEN=$API_TOKEN --reporter junit --output report.xml

# 安全体检（检测硬编码密钥与泄露风险）
wepost-cli audit ./my-api

# 导出为 Postman / OpenAPI / Markdown / JSON（默认脱敏）
wepost-cli export ./my-api --format openapi --output openapi.json

# 语义级 JSON / 文本差异对比
wepost-cli diff baseline.json latest.json

# 探测外部 MCP Server
wepost-cli mcp-probe http://127.0.0.1:4524 --token "$MCP_TOKEN"
```

---

## 📦 下载与安装

前往 [GitHub Releases](https://github.com/MikoYeah/WePost/releases) 下载对应平台安装包（含 `SHA256SUMS.txt` 与 SLSA 构建溯源证明）：

- **macOS (Apple Silicon)**：`WePost-3.2.3-macos-arm64.dmg`
- **macOS (Intel)**：`WePost-3.2.3-macos-x64.dmg`
- **Windows (x64 免管理员安装版)**：`WePost-3.2.3-windows-x64-setup.exe`
- **Linux (Debian/Ubuntu 22.04+)**：`WePost-3.2.3-linux-amd64.deb`
- **CLI & 插件**：`wepost-cli-*`、`wepost-plugin-java-rpc.jar`

> **Homebrew (macOS)**：见 [packaging/wepost.rb](packaging/wepost.rb)。  
> macOS 如安装未公证预发布包时提示「无法验证开发者」，可执行：
> ```bash
> xattr -cr /Applications/WePost.app
> ```
> 正式双端签名与 Apple 公证配置指引见 [packaging/RELEASE_SIGNING.md](packaging/RELEASE_SIGNING.md)。

---

## 🏗️ 工程架构与源码构建

```text
crates/
└── wepost-core/        # 纯 Rust 协议与模型核心 crate
src/
├── lib.rs              # 零 GPUI 核心库 (libwepost)：复用给桌面端、CLI 与集成测试
├── markdown.rs         # Typora 级 Markdown 解析、表格模型、WikiLink 与大纲提取
├── mermaid.rs          # 纯 Rust GPUI 原生 Mermaid 流程图布局、避障连线与流水动效引擎
├── script_engine.rs    # 前置/后置脚本引擎 (Rhai/JS 兼容、SHA-256/HMAC 与请求改写)
├── grpc_proto.rs       # 纯 Rust 动态 Protobuf wire / .proto / FileDescriptorProto 编解码
├── grpc_engine.rs      # 原生 HTTP/2 (h2 + rustls) gRPC 与 Server Reflection 引擎
├── mcp_server.rs       # 12 工具双向实时 MCP Server (Bearer + Host/CORS 防护)
├── mcp_client.rs       # 原生 HTTP / Stdio MCP Client 调试引擎
├── diff.rs             # 语义 JSON Diff & 有界 LCS 文本 Diff
├── vault.rs / storage.rs  # enc:v2 HKDF+AAD 加密 Vault、原子落盘与确定性 Git 导出
├── bin/wepost_cli.rs   # 原生 Rust CLI 二进制
├── main.rs             # GPUI 桌面应用入口
└── ui/                 # 模块化界面 (auth_panel / diff_view / mcp_eval_tabs / sidebar / power_modal / settings_modal / modals)
```

需要 Rust 1.85+（2024 Edition）：

```bash
git clone https://github.com/MikoYeah/WePost.git
cd WePost

# 启动桌面端
cargo run --release

# 构建原生 CLI
cargo build --release --bin wepost-cli

# 运行全部单元测试与端到端集成测试
cargo test --locked
```

---

## 🔒 安全与开源协议

- 漏洞报告与安全策略请查阅 [SECURITY.md](SECURITY.md)。
- WePost 自 2026-12-18 起采用 [GNU General Public License v3.0 (GPL-3.0-only)](LICENSE) 开源协议（2026-12-18 之前的历史版本继续适用原 MIT 协议），并提供商业双许可授权（详见 [CONTRIBUTING.md](CONTRIBUTING.md) 与 [CLA.md](CLA.md)）。
