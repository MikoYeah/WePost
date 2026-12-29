//! WePost core library — exposes all protocol, storage, security, codec, diff,
//! AI streaming, MCP Server & MCP Client engines cleanly for reuse by the GPUI
//! desktop app, the native `wepost-cli` binary, and end-to-end integration tests.

pub use wepost_core;

pub mod ai_stream;
pub mod codegen;
pub mod curl_import;
pub mod diff;
pub mod exporters;
pub mod flow_runner;
pub mod grpc_engine;
pub mod grpc_proto;
pub mod http_engine;
pub mod i18n;
pub mod importers;
pub mod json_tree;
pub mod jsonpath;
pub mod mcp_client;
pub mod mcp_server;
pub mod mock_server;
pub mod model;
pub mod model_gen;
pub mod plugins;
pub mod realtime;
pub mod script_engine;
pub mod security;
pub mod ssh_tunnel;
pub mod storage;
pub mod toolbox;
pub mod vault;
pub mod wsdl;
