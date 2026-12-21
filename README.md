# WePost

A lightweight, native macOS API client crafted with **Tauri v2**, **Rust (`reqwest` / `tokio`)**, **React 19**, **Tailwind CSS v4**, and **CodeMirror 6**.

Fast startup, crisp native typography, and a ~5.7 MB macOS `.dmg` bundle — designed for calm, focused HTTP, SSE, and WebSocket debugging.

## Highlights

- **Native & Ultra-Light**: Powered by Tauri v2 + Rust async networking (`reqwest` / `tokio`), with a ~5.7 MB Apple Silicon `.dmg` installer and low memory footprint.
- **Refined macOS Workspace**:
  - Attached browser-style tab strip with drag-to-reorder, right-click context menu, and quick tab switcher.
  - Minimalist collection tree with smooth pointer-event drag & drop for reordering and moving requests/folders across collections.
  - Independently collapsible Sidebar, Request, and Response panes that adapt seamlessly between vertical and horizontal split layouts.
  - Graphite dark mode & light mode, bilingual UI (**English / 简体中文**), plus customizable UI/editor fonts, sizes, density, and tree indent.
- **Focused Request Authoring**:
  - Auto-expanding 4-column spreadsheet editors for Query Params, Headers, Form URL-Encoded, and Multipart Form (with inline file uploads) + Bulk Edit mode.
  - **Native gRPC Workbench (`GRPC`)**: Built-in `.proto` parser, pure Protobuf binary wire codec over Rust HTTP/2 (TLS & plaintext `h2c`), sample JSON message generator, Metadata editor, Hex frame viewer, and optional `grpcurl` Server Reflection.
  - Grouped Body selector (`Multipart Form`, `Form URL Encoded`, `JSON`, **`GraphQL` with Query/Variables split & Schema Introspection Explorer**, `Text`, `No Body`).
  - Enterprise Authentication & Security: `Inherit` (collection/folder inheritance), `Bearer`, `Basic`, **`Digest` (RFC 7616 MD5/SHA-256 auto challenge-response)**, `API Key`, **`OAuth 2.0` (Client Credentials / Password / Auth Code + PKCE)**, **`AWS Signature v4` (WebCrypto HMAC-SHA256)**, Cookie Jar, Proxy modes, and **mTLS Client Certificates + Custom CA Root PEM**.
  - Instant cURL paste & import, Postman Collection v2.x & OpenAPI 3.x / Swagger 2.0 JSON import, and **14-Language Code Generation** (`cURL`, `HTTPie`, `Fetch`, `Axios`, `Python requests`, `Go net/http`, `Rust reqwest`, `Java HttpClient`, `C# HttpClient`, `PHP cURL`, `Swift URLSession`, `Ruby Net::HTTP`, `Dart http`, `Raw HTTP/1.1`) with one-click `{{variable}}` toggle.
- **Multi-Format Response Inspector & Timing Waterfall**:
  - Automatic & manual format switching: `JSON`, `HTML`, `XML`, `JavaScript`, `Raw`, `Hex`, `Base64`, plus on-demand visual `Preview` for HTML, SVG, and images.
  - **Request Timeline Waterfall & Wire Echo**: Real phase breakdown (`Prepare`, `DNS Lookup`, `Connect & TTFB`, `Download`), HTTP protocol & TLS badges, remote IP, proxy path, redirect chain, transfer sizes, and exact sent request headers/body echo.
  - Trackpad pinch, `⌘ + Wheel`, and `⌘+ / ⌘- / ⌘0` font-size zoom with HUD feedback.
  - Built-in search, word-wrap toggle, one-click download/copy, SSE event stream timeline, and WebSocket dual-pane debugging.
- **Declarative Assertions, Data-Driven Runner & Zero-Dependency CLI**:
  - **Assert Tab**: Zero-code declarative rules (`res.status`, `res.time`, `res.headers.*`, JSONPath `res.body.*`) with 15 operators and quick presets, round-tripping natively into `.wepost` files.
  - Pre-request and post-response scripting with assertions, console output, and environment variable chaining.
  - **Data-Driven Collection Runner**: Upload CSV or JSON datasets for multi-iteration testing and export standalone **JSON / HTML Test Reports**.
- **AI-Native MCP Server (`cli/wepost-mcp.mjs`), Smart Updates & Cross-Platform Releases**:
  - Zero-dependency **Model Context Protocol (MCP)** stdio server (`wepost_list_requests`, `wepost_get_request`, `wepost_list_environments`, `wepost_run_request`, `wepost_create_request`) so Antigravity, Claude Code, Cursor, or Codex can inspect, scaffold, and execute `.wepost` API tests directly.
  - Built-in **Release Update Checker**: Quietly checks GitHub Releases, surfaces a subtle version indicator in the status bar, shows release notes, and downloads the exact matched installer for your OS & CPU architecture into `Downloads`.
  - Built-in Script Standard Library (`wepost.uuid()`, `wepost.md5()`, `wepost.sha256()`, `wepost.hmacSha256()`, `wepost.base64Encode/Decode()`, `wepost.jsonPath()`, `wepost.sleep()`) — zero npm setup required.
  - Automated `.github/workflows/release.yml` for cross-platform builds (**macOS Apple Silicon & Intel**, **Windows**, **Linux**).

## Tech Stack

- **Desktop / Backend**: Tauri v2, Rust (`reqwest`, `tokio`, `serde`)
- **Frontend**: React 19, TypeScript, Vite, Tailwind CSS v4, CodeMirror 6, Lucide Icons
- **Linting**: Oxlint

## Development

### Prerequisites

- Node.js 20+
- Rust toolchain (stable)
- Xcode Command Line Tools (macOS)

### Commands

```bash
# Install dependencies
npm install

# Run in Tauri desktop dev mode
npm run tauri dev

# Build frontend & lint
npm run build
npm run lint

# Start WePost MCP server for AI coding agents
npm run mcp -- --workspace ./my-workspace

# Run .wepost collection tests in CI / terminal
npm run cli -- run ./my-workspace --env Local --reporter junit --output report.xml

# Package macOS .dmg installer
npm run tauri build -- --bundles dmg
```

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `⌘ ↵` | Send request |
| `⌘ S` | Save current request |
| `⌘ K` | Command palette / quick switch |
| `⌘ +` / `⌘ -` / `⌘ 0` | Zoom editor font size in / out / reset |
| `⌘ B` | Toggle sidebar |
| `⌘ \` | Toggle horizontal / vertical split layout |

## Installation & Platform Notes

Download the latest native installer from [GitHub Releases](https://github.com/MikoYeah/WePost/releases):

- **macOS (`aarch64` / `x64` `.dmg`)**: If macOS Gatekeeper warns on first launch, right-click `WePost.app` → **Open**, or run `xattr -cr /Applications/WePost.app`.
- **Windows (`x64` `.exe` / `.msi`)**: If Windows warns on unsigned open-source builds, check file Properties → **Unblock** or use the `.msi` installer.
- **Linux (`.AppImage` / `.deb` / `.rpm`)**: Ready to run natively via WebKitGTK.

## Code Signing & Privacy Policy

- **Code Signing**: Free code signing for Windows open-source releases is being configured via [SignPath.io](https://about.signpath.io/) with certificates by [SignPath Foundation](https://signpath.org/).
- **Team Roles**: Maintainer & Reviewer — `@MikoYeah`.
- **Privacy**: WePost is a 100% local-first desktop API client. It collects zero analytics or telemetry. Network traffic is strictly limited to user-initiated API requests and optional checks against GitHub Releases for app updates.

## License

WePost is licensed under the [GNU General Public License v3.0](LICENSE) (GPL-3.0-only).

Versions released before 2026-12-18 were available under the MIT License; that grant remains valid for those versions. From this change onward, the project is distributed under the GPL-3.0-only.

Contributions are welcome and are accepted under our [Contributor License Agreement](CLA.md) — see [CONTRIBUTING.md](CONTRIBUTING.md).

## Version

Current release: **`v0.1.1`**
