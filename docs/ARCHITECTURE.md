# WePost Architecture Overview (ADR)

## 1. Workspace & Crate Boundaries
- `crates/wepost-core`: Zero-UI domain primitives (`WePostError`, `DomainError`, `CommandAction`, `SchemaMigrationStep`, `WorkspaceSummary`).
- `src/lib.rs` (`wepost`): Pure-Rust engines shared by both the GPUI desktop app and `wepost-cli`:
  - **Protocols**: `http_engine.rs`, `grpc_engine.rs`, `grpc_proto.rs`, `realtime.rs`, `wsdl.rs`, `ssh_tunnel.rs`.
  - **Automation & AI/MCP**: `script_engine.rs`, `flow_runner.rs`, `mock_server.rs`, `ai_stream.rs`, `mcp_server.rs`, `mcp_client.rs`, `plugins.rs`.
  - **Security & Storage**: `vault.rs` (v2 AAD + key rotation + PBKDF2), `security.rs` (secret scan, leak audit, SHA-256 hash-chained compliance log, enterprise policy, PII masking), `storage.rs` (atomic writes, cross-process lock, `history.jsonl`/`trash.json`/`cookies.json` sidecars, workspace sharding, GFS backups, corrupt JSON salvage).
  - **Data & Localization**: `importers.rs`, `exporters.rs`, `curl_import.rs`, `codegen.rs`, `model_gen.rs`, `jsonpath.rs`, `json_tree.rs`, `diff.rs`, `toolbox.rs`, `i18n.rs` + `assets/i18n/*.json`.
- `src/ui/*`: Modular GPUI UI components (`stores.rs`, `components.rs`, `state.rs`, `sidebar.rs`, `auth_panel.rs`, `req_proxy_panel.rs`, `diff_view.rs`, `mcp_eval_tabs.rs`, `modals.rs`, `settings_modal.rs`, `power_modal.rs`, `context_menus.rs`, `realtime_pane.rs`, `overlays.rs`, `ux_helpers.rs`).
- `src/bin/wepost_cli.rs`: Native headless CLI (`run`, `audit`, `mock`, `bench`, `export`, `diff`, `plugin`, `init-ci`, `mcp-probe`).
