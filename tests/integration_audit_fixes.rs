//! End-to-end integration tests verifying all Phase A / Phase B / Phase C
//! security, protocol, storage, exporter, parser, diff, AI, and MCP audit fixes.

use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use wepost::ai_stream::estimate_llm_cost_usd;
use wepost::codegen::{CodeLang, generate_code};
use wepost::curl_import::{looks_like_curl, parse_curl_to_node};
use wepost::diff::{JsonChangeKind, diff_responses, format_unified_diff};
use wepost::exporters::{
    export_markdown_docs, export_openapi_3, export_postman_v21, export_wepost_json,
    export_wepost_json_with_redaction,
};
use wepost::flow_runner::{FlowStepResult, export_flow_junit_xml, parse_data_driven_rows};
use wepost::http_engine::{build_curl_command, compute_aws_sigv4_headers, generate_pkce_pair};
use wepost::importers::{import_postman_or_openapi, parse_yaml_to_json};
use wepost::jsonpath::{eval_jsonpath, eval_jsonpath_pretty_opt};
use wepost::mcp_client::{call_http_mcp_tool, probe_http_mcp_server};
use wepost::mcp_server::{McpBridge, mcp_auth_token, run_mcp_http_server};
use wepost::model::{AuthConfig, EnvConfig, KVItem, TreeNode, WorkspaceRecord, new_id};
use wepost::model_gen::{ModelLang, generate_model};
use wepost::storage::{
    export_workspace_git_dir, import_workspace_git_dir_with_envs, redact_node_for_export,
    redact_text_secrets_for_export,
};
use wepost::toolbox::{
    base64_encode, decode_jwt, generate_uuid_v4, hash_md5_hex, hash_sha256_hex, hex_decode_str,
    hex_encode_str, hmac_sha256_hex, strip_json_comments, unix_timestamp_to_iso8601,
    verify_jwt_hs256,
};
use wepost::vault::{decrypt_secret_with_aad_checked, encrypt_secret_with_aad, is_encrypted_value};

fn sample_workspace_with_secrets() -> WorkspaceRecord {
    let col_id = "col_auth".to_string();
    let req_id = "req_user_create".to_string();
    let mut env_vars = HashMap::new();
    env_vars.insert(
        "base_url".to_string(),
        "https://api.example.com".to_string(),
    );
    env_vars.insert(
        "api_secret_key".to_string(),
        "sk_live_9876543210abcdef".to_string(),
    );

    let mut resp_notes = HashMap::new();
    resp_notes.insert("$.user.id".to_string(), "用户唯一标识".to_string());
    resp_notes.insert("email".to_string(), "用户邮箱地址".to_string());

    let mut shared_notes = HashMap::new();
    shared_notes.insert("trace_id".to_string(), "全局链路追踪 ID".to_string());

    let col = TreeNode {
        id: col_id.clone(),
        parent_id: None,
        node_type: "collection".to_string(),
        name: "Auth APIs".to_string(),
        method: None,
        url: None,
        params: Vec::new(),
        headers: Vec::new(),
        body: None,
        body_type: None,
        form_params: Vec::new(),
        auth: None,
        docs: Some("Collection docs for Auth APIs".to_string()),
        pre_script: None,
        post_script: None,
        plugin_protocol: None,
        plugin_payload: None,
        is_draft: None,
        saved_example: None,
        response_notes: HashMap::new(),
    };

    let req = TreeNode {
        id: req_id,
        parent_id: Some(col_id),
        node_type: "request".to_string(),
        name: "Create User".to_string(),
        method: Some("POST".to_string()),
        url: Some("{{base_url}}/v1/users?token=secret_query_val".to_string()),
        params: vec![KVItem {
            id: new_id(),
            key: "api_key".to_string(),
            value: "secret_param_999".to_string(),
            enabled: true,
            description: None,
        }],
        headers: vec![
            KVItem {
                id: new_id(),
                key: "Authorization".to_string(),
                value: "Bearer super_secret_bearer_token_12345".to_string(),
                enabled: true,
                description: None,
            },
            KVItem {
                id: new_id(),
                key: "Content-Type".to_string(),
                value: "application/json".to_string(),
                enabled: true,
                description: None,
            },
        ],
        body: Some(r#"{"user":{"id":1001,"email":"dev@example.com"},"active":true}"#.to_string()),
        body_type: Some("json".to_string()),
        form_params: Vec::new(),
        auth: Some(AuthConfig {
            auth_type: "bearer".to_string(),
            token: Some("top_secret_oauth_token".to_string()),
            username: None,
            password: None,
            api_key_name: None,
            api_key_value: None,
            api_key_in: None,
            oauth2_token_url: None,
            oauth2_client_id: None,
            oauth2_client_secret: None,
            oauth2_scope: None,
            ..Default::default()
        }),
        docs: Some("Create a new user account.\n```json\n{\"ok\":true}\n```".to_string()),
        pre_script: None,
        post_script: None,
        plugin_protocol: None,
        plugin_payload: None,
        is_draft: None,
        saved_example: Some(
            r#"{"user":{"id":1001,"email":"dev@example.com"},"trace_id":"abc-123"}"#.to_string(),
        ),
        response_notes: resp_notes,
    };

    WorkspaceRecord {
        id: "ws_test".to_string(),
        name: "Integration Workspace".to_string(),
        nodes: vec![col, req],
        envs: vec![EnvConfig {
            id: "env_prod".to_string(),
            name: "Prod".to_string(),
            vars: env_vars,
        }],
        active_env_id: "env_prod".to_string(),
        disk_path: None,
        shared_field_notes: shared_notes,
    }
}

#[test]
fn vault_v2_hkdf_aad_and_tamper_resistance() {
    let ct = encrypt_secret_with_aad("my-prod-secret-token", "env:prod:API_KEY")
        .expect("vault encrypt should succeed");
    assert!(ct.starts_with("enc:v2:"));
    assert!(is_encrypted_value(&ct));

    let pt = decrypt_secret_with_aad_checked(&ct, "env:prod:API_KEY")
        .expect("matching AAD must decrypt");
    assert_eq!(pt, "my-prod-secret-token");

    // Wrong AAD must be rejected (prevents ciphertext transplant across fields)
    assert!(decrypt_secret_with_aad_checked(&ct, "env:dev:OTHER_KEY").is_err());
}

#[test]
fn exporters_redact_secrets_and_infer_openapi_schemas() {
    let ws = sample_workspace_with_secrets();

    let md = export_markdown_docs(&ws);
    assert!(!md.contains("super_secret_bearer_token_12345"));
    assert!(!md.contains("top_secret_oauth_token"));
    assert!(!md.contains("secret_param_999"));
    assert!(md.contains("全局链路追踪 ID"));
    assert!(md.contains("Auth APIs"));

    let pm = export_postman_v21(&ws);
    assert!(!pm.contains("super_secret_bearer_token_12345"));
    assert!(!pm.contains("top_secret_oauth_token"));

    let oa = export_openapi_3(&ws);
    let oa_json: serde_json::Value = serde_json::from_str(&oa).expect("valid OpenAPI JSON");
    assert_eq!(oa_json["openapi"], "3.0.3");
    // Request and response JSON schemas should be inferred automatically
    let post_op = &oa_json["paths"]["/v1/users"]["post"];
    assert_eq!(
        post_op["requestBody"]["content"]["application/json"]["schema"]["type"],
        "object"
    );
    assert_eq!(
        post_op["responses"]["200"]["content"]["application/json"]["schema"]["properties"]["trace_id"]
            ["description"],
        "全局链路追踪 ID"
    );

    let wp_redacted = export_wepost_json(&ws);
    assert!(!wp_redacted.contains("sk_live_9876543210abcdef"));
    assert!(!wp_redacted.contains("top_secret_oauth_token"));

    let wp_raw = export_wepost_json_with_redaction(&ws, false);
    assert!(wp_raw.contains("top_secret_oauth_token"));
}

#[test]
fn storage_git_export_deterministic_and_secret_safe() {
    let ws = sample_workspace_with_secrets();
    let redacted_node = redact_node_for_export(&ws.nodes[1]);
    assert_eq!(
        redacted_node.auth.as_ref().and_then(|a| a.token.as_deref()),
        Some("{{REDACTED}}")
    );
    assert_eq!(
        redact_text_secrets_for_export("Authorization: Bearer ghp_1234567890abcdef1234567890"),
        "Authorization: Bearer {{REDACTED}}"
    );

    let tmp_dir = std::env::temp_dir().join(format!("wepost_it_git_{}", new_id()));
    let exported = export_workspace_git_dir(&ws, &tmp_dir).expect("git export succeeds");
    assert_eq!(exported, 1);

    let (nodes, envs) =
        import_workspace_git_dir_with_envs(&tmp_dir).expect("git import roundtrip succeeds");
    assert!(nodes.iter().any(|n| n.name == "Create User"));
    assert!(nodes.iter().any(|n| n.name == "Auth APIs"));
    let shared_file = std::fs::read_to_string(tmp_dir.join("shared_field_notes.json"))
        .expect("shared_field_notes.json exported");
    assert!(shared_file.contains("全局链路追踪 ID"));
    assert_eq!(envs.len(), 1);
    assert_eq!(
        envs[0].vars.get("api_secret_key").map(String::as_str),
        Some("{{REDACTED}}")
    );
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn codegen_sanitizes_method_injection_and_covers_all_10_languages() {
    let mut node = sample_workspace_with_secrets().nodes[1].clone();
    node.method = Some("POST\r\nX-Injected: evil; rm -rf /".to_string());

    let curl = build_curl_command(&node, None);
    assert!(!curl.contains("rm -rf"));
    assert!(!curl.contains("X-Injected"));
    assert!(!curl.contains('\r'));
    assert!(curl.starts_with("curl -X '"));

    for lang in CodeLang::ALL {
        let code = generate_code(&node, None, *lang);
        assert!(
            !code.trim().is_empty(),
            "generated code for {:?} must not be empty",
            lang
        );
        assert!(
            !code.contains("X-Injected"),
            "generated code for {:?} leaked injected method header",
            lang
        );
    }
    assert_eq!(CodeLang::ALL.len(), 10);
}

#[test]
fn http_pkce_and_aws_sigv4_headers_are_well_formed() {
    let (verifier, challenge) = generate_pkce_pair();
    assert!(verifier.len() >= 43 && verifier.len() <= 128);
    assert!(!challenge.contains('=') && !challenge.contains('+') && !challenge.contains('/'));

    let headers = compute_aws_sigv4_headers(
        "GET",
        "https://s3.us-east-1.amazonaws.com/my-bucket/test.json?list-type=2",
        "AKIAIOSFODNN7EXAMPLE",
        "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        "us-east-1",
        "s3",
        b"",
        "20261227T120000Z",
    )
    .expect("AWS SigV4 calculation should succeed");
    let auth = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("Authorization"))
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    assert!(auth.starts_with(
        "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20261227/us-east-1/s3/aws4_request"
    ));
    assert!(auth.contains("Signature="));
}

#[test]
fn jsonpath_rfc9535_filters_and_dos_bounds() {
    let data = json!({
        "store": {
            "books": [
                {"title": "Rust", "price": 45, "inStock": true},
                {"title": "GPUI", "price": 15, "inStock": false},
                {"title": "HTTP", "price": 30, "inStock": true}
            ]
        }
    });
    let matched = eval_jsonpath(
        &data,
        "$.store.books[?(@.price >= 30 && @.inStock == true)].title",
    );
    assert_eq!(matched, vec![json!("Rust"), json!("HTTP")]);

    let pretty = eval_jsonpath_pretty_opt(&data, "$.store.books[?(@.title == 'GPUI')].price")
        .expect("valid filter");
    assert_eq!(pretty.as_deref(), Some("15"));
}

#[test]
fn curl_windows_powershell_and_utf8_ansi_c_import() {
    assert!(looks_like_curl("curl.exe https://example.com"));
    assert!(looks_like_curl("CURL -X POST https://example.com"));
    assert!(!looks_like_curl("https://example.com"));

    // Windows cmd ^ line continuation and Chrome DevTools ^" / ^\^" escaping
    let cmd_curl = "curl ^\"https://api.example.com/v1/items^\" ^\n  -H ^\"Content-Type: application/json^\" ^\n  --data-raw ^\"^{^\\^\"name^\\^\":^\\^\"ok^\\^\"^}^\"";
    let node_cmd = parse_curl_to_node(cmd_curl, None).expect("Windows cmd curl parses");
    assert_eq!(node_cmd.url_str(), "https://api.example.com/v1/items");
    assert_eq!(node_cmd.method_str(), "POST");
    let body_json: serde_json::Value =
        serde_json::from_str(node_cmd.body_str()).expect("valid JSON body");
    assert_eq!(body_json, json!({"name": "ok"}));

    // UTF-8 byte sequence in $'...' (Chinese "中" = 0xE4 0xB8 0xAD)
    let ansi_curl = "curl -X POST https://api.example.com/echo -d $'{\"c\":\"\\xe4\\xb8\\xad\"}'";
    let node_ansi = parse_curl_to_node(ansi_curl, None).expect("ANSI-C UTF-8 curl parses");
    let ansi_json: serde_json::Value =
        serde_json::from_str(node_ansi.body_str()).expect("valid JSON body");
    assert_eq!(ansi_json, json!({"c": "中"}));
}

#[test]
fn importers_support_har_12_and_openapi_yaml() {
    let har = json!({
        "log": {
            "version": "1.2",
            "entries": [{
                "request": {
                    "method": "POST",
                    "url": "https://api.example.com/v2/orders?env=prod",
                    "headers": [
                        {"name": "Content-Type", "value": "application/json"},
                        {"name": ":authority", "value": "api.example.com"}
                    ],
                    "postData": {
                        "mimeType": "application/json",
                        "text": "{\"sku\":\"A-1\"}"
                    }
                }
            }]
        }
    })
    .to_string();
    let (har_nodes, kind) = import_postman_or_openapi(&har).expect("HAR 1.2 imports");
    assert!(kind.contains("HAR"));
    let req = har_nodes
        .iter()
        .find(|n| n.is_request())
        .expect("HAR request node");
    assert_eq!(req.method_str(), "POST");
    assert!(!req.headers.iter().any(|h| h.key.starts_with(':')));

    let yaml_openapi = r#"
openapi: 3.0.3
info:
  title: Pet API
  version: 1.0.0
servers:
  - url: https://pets.example.com
paths:
  /pets:
    get:
      summary: List pets
"#;
    let parsed_yaml = parse_yaml_to_json(yaml_openapi).expect("YAML parses to JSON");
    assert_eq!(parsed_yaml["openapi"], "3.0.3");
    let (oa_nodes, oa_kind) =
        import_postman_or_openapi(yaml_openapi).expect("OpenAPI YAML imports cleanly");
    assert!(oa_kind.contains("OpenAPI"));
    assert!(oa_nodes.iter().any(|n| n.name == "List pets"));
}

#[test]
fn semantic_json_diff_and_unified_formatter() {
    let left = r#"{"user":{"id":1,"name":"Alice"},"roles":["user"]}"#;
    let right = r#"{"user":{"id":1,"name":"Bob","active":true},"roles":["user","admin"]}"#;
    let report = diff_responses(left, right);
    assert!(report.is_json_semantic);
    assert!(!report.json_changes.is_empty());
    assert!(
        report
            .json_changes
            .iter()
            .any(|d| d.path == "$.user.name" && d.kind == JsonChangeKind::Changed)
    );
    assert!(
        report
            .json_changes
            .iter()
            .any(|d| d.path == "$.user.active" && d.kind == JsonChangeKind::Added)
    );

    let unified = format_unified_diff(&report);
    assert!(unified.contains("-\"name\": \"Alice\"") || unified.contains("Alice"));
    assert!(unified.contains("+\"name\": \"Bob\"") || unified.contains("Bob"));
    assert!(unified.contains("active"));
}

#[test]
fn model_gen_uses_path_notes_and_avoids_field_collisions() {
    let mut notes = HashMap::new();
    notes.insert("$.user.id".to_string(), "Nested User ID".to_string());
    notes.insert("id".to_string(), "Top-level ID".to_string());
    let sample = r#"{"id":1,"user":{"id":2,"first_name":"A","first-name":"B"}}"#;
    let rust_code = generate_model("Resp", sample, &notes, ModelLang::Rust)
        .expect("Rust model generation succeeds");
    assert!(rust_code.contains("Top-level ID"));
    assert!(rust_code.contains("Nested User ID"));
    // Both `first_name` and `first-name` normalize to `first_name`; dedup must emit `first_name2`
    assert!(rust_code.contains("first_name2"));
}

#[test]
fn toolbox_crypto_jwt_hs256_and_iso8601() {
    assert_eq!(hash_md5_hex("hello"), "5d41402abc4b2a76b9719d911017c592");
    assert_eq!(
        hash_sha256_hex("hello"),
        "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
    );
    assert_eq!(hmac_sha256_hex("key", "hello").len(), 64);
    assert_eq!(
        hex_decode_str(&hex_encode_str("WePost🚀")).unwrap(),
        "WePost🚀"
    );
    assert_eq!(generate_uuid_v4().len(), 36);
    assert_eq!(unix_timestamp_to_iso8601(0), "1970-01-01T00:00:00Z");

    // Build and verify a real HS256 JWT
    let header_b64 = base64_encode(br#"{"alg":"HS256","typ":"JWT"}"#)
        .replace('+', "-")
        .replace('/', "_")
        .replace('=', "");
    let payload_b64 = base64_encode(br#"{"sub":"42","role":"admin"}"#)
        .replace('+', "-")
        .replace('/', "_")
        .replace('=', "");
    let signing_input = format!("{header_b64}.{payload_b64}");
    use hmac::{Hmac, Mac};
    use sha2::Sha256;
    let mut mac = Hmac::<Sha256>::new_from_slice(b"super-secret").unwrap();
    mac.update(signing_input.as_bytes());
    let sig_b64 = base64_encode(&mac.finalize().into_bytes())
        .replace('+', "-")
        .replace('/', "_")
        .replace('=', "");
    let jwt = format!("bearer {signing_input}.{sig_b64}");

    assert!(decode_jwt(&jwt).is_ok());
    assert!(verify_jwt_hs256(&jwt, "super-secret").unwrap());
    assert!(!verify_jwt_hs256(&jwt, "wrong-secret").unwrap());

    // Single-quoted string with `//` inside should not be stripped as comment
    let json5 = "{'url': 'https://a.com//b'} // trailing comment";
    let stripped = strip_json_comments(json5);
    assert!(stripped.contains("https://a.com//b"));
    assert!(!stripped.contains("trailing comment"));
}

#[test]
fn flow_data_driven_csv_and_junit_export_and_ai_cost() {
    let rows = parse_data_driven_rows("user,role\n\"Alice, Jr\",admin\nBob,viewer\n")
        .expect("CSV rows parse");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["user"], "Alice, Jr");
    assert_eq!(rows[1]["role"], "viewer");

    let xml = export_flow_junit_xml(
        "Smoke & Auth",
        &[
            FlowStepResult {
                step_index: 0,
                iteration: 1,
                req_name: "Login".to_string(),
                method: "POST".to_string(),
                status: 200,
                duration_ms: 50,
                passed: true,
                skipped: false,
                assertions_passed: 2,
                assertions_total: 2,
                assertions: Vec::new(),
                logs: Vec::new(),
                extracted_vars: Vec::new(),
                error: None,
            },
            FlowStepResult {
                step_index: 1,
                iteration: 1,
                req_name: "Delete <admin>".to_string(),
                method: "DELETE".to_string(),
                status: 403,
                duration_ms: 15,
                passed: false,
                skipped: false,
                assertions_passed: 0,
                assertions_total: 1,
                assertions: Vec::new(),
                logs: Vec::new(),
                extracted_vars: Vec::new(),
                error: Some("Forbidden".to_string()),
            },
        ],
    );
    assert!(xml.contains("Smoke &amp; Auth"));
    assert!(xml.contains("Delete &lt;admin&gt;"));
    assert!(xml.contains("<failure"));

    let cost = estimate_llm_cost_usd(Some("gpt-4o-mini"), Some(1_000_000), Some(1_000_000), None)
        .expect("known model returns USD estimate");
    assert!((cost - 0.75).abs() < 1e-6);
}

#[test]
fn mcp_server_bearer_auth_host_check_and_mcp_client_live_roundtrip() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio rt");

    rt.block_on(async {
        // Reserve a free loopback port cleanly
        let probe_sock = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let port = probe_sock.local_addr().unwrap().port();
        drop(probe_sock);

        let running = Arc::new(AtomicBool::new(true));
        let bridge = Arc::new(McpBridge::new());
        let running_srv = Arc::clone(&running);
        let bridge_srv = Arc::clone(&bridge);
        let srv_handle = tokio::spawn(async move {
            let _ = run_mcp_http_server(port, running_srv, bridge_srv).await;
        });

        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        let endpoint = format!("http://127.0.0.1:{port}");
        let token = mcp_auth_token();

        // 1. Unauthenticated request MUST be rejected with 401
        let unauth_res = probe_http_mcp_server(&endpoint, None).await;
        assert!(unauth_res.is_err(), "unauthenticated MCP probe must fail");

        // 2. Evil Host header MUST be rejected (DNS rebinding protection)
        let raw_client = reqwest::Client::new();
        let evil_host_resp = raw_client
            .post(&endpoint)
            .header("Host", "evil.attacker.com")
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)
            .send()
            .await
            .expect("HTTP request completes");
        assert_eq!(evil_host_resp.status().as_u16(), 403);

        // 3. Cross-origin request MUST NOT receive permissive Access-Control-Allow-Origin
        let cors_resp = raw_client
            .post(&endpoint)
            .header("Origin", "https://evil.example.com")
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .body(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)
            .send()
            .await
            .expect("CORS check completes");
        assert!(
            cors_resp
                .headers()
                .get("access-control-allow-origin")
                .is_none()
        );

        // 4. Authenticated MCP Client probe discovers tools + resources + prompts
        let probe = probe_http_mcp_server(&endpoint, Some(&token))
            .await
            .expect("authenticated MCP Client probe must succeed");
        assert!(probe.tools.len() >= 12);
        assert!(!probe.resources.is_empty());
        assert!(!probe.prompts.is_empty());

        // 5. Authenticated MCP Client tool call succeeds
        let call_res =
            call_http_mcp_tool(&endpoint, Some(&token), "get_workspace_overview", json!({}))
                .await
                .expect("get_workspace_overview MCP tool call must succeed");
        assert!(call_res.ok);

        running.store(false, Ordering::Relaxed);
        srv_handle.abort();
    });
}

#[test]
fn aws_sigv4_auth_vault_redaction_and_live_http_signing() {
    use wepost::http_engine::execute_request_with_options;
    use wepost::model::ProxyConfig;
    use wepost::vault::{decrypt_app_data_in_place, encrypt_app_data_for_disk};

    // 1. Verify secret key, session token, and PKCE verifier are encrypted on disk & redacted on export
    let mut node = TreeNode::new_request(new_id(), "Signed AWS Call", None);
    node.method = Some("POST".to_string());
    node.body_type = Some("json".to_string());
    node.body = Some(r#"{"bucket":"demo"}"#.to_string());
    node.auth = Some(AuthConfig {
        auth_type: "awsv4".to_string(),
        aws_access_key: Some("AKIA_TEST_KEY_ID".to_string()),
        aws_secret_key: Some("aws_super_secret_key_value".to_string()),
        aws_session_token: Some("sts_temp_session_token_value".to_string()),
        aws_region: Some("ap-northeast-1".to_string()),
        aws_service: Some("execute-api".to_string()),
        oauth2_pkce_verifier: Some("pkce_secret_verifier_value".to_string()),
        ..Default::default()
    });

    let redacted = redact_node_for_export(&node);
    let r_auth = redacted.auth.as_ref().unwrap();
    assert_eq!(r_auth.aws_secret_key.as_deref(), Some("{{REDACTED}}"));
    assert_eq!(r_auth.aws_session_token.as_deref(), Some("{{REDACTED}}"));
    assert_eq!(r_auth.oauth2_pkce_verifier.as_deref(), Some("{{REDACTED}}"));

    let mut app_data = wepost::model::AppData::default();
    app_data.workspaces[0].nodes.push(node.clone());
    let mut enc = encrypt_app_data_for_disk(&app_data);
    let enc_node = enc.workspaces[0].nodes.last().unwrap();
    assert!(is_encrypted_value(
        enc_node
            .auth
            .as_ref()
            .unwrap()
            .aws_secret_key
            .as_deref()
            .unwrap()
    ));
    assert!(is_encrypted_value(
        enc_node
            .auth
            .as_ref()
            .unwrap()
            .aws_session_token
            .as_deref()
            .unwrap()
    ));
    decrypt_app_data_in_place(&mut enc);
    assert_eq!(
        enc.workspaces[0]
            .nodes
            .last()
            .unwrap()
            .auth
            .as_ref()
            .unwrap()
            .aws_secret_key
            .as_deref(),
        Some("aws_super_secret_key_value")
    );

    // 2. Verify live HTTP request sends AWS4-HMAC-SHA256 Authorization + x-amz-* headers
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            let req_raw = String::from_utf8_lossy(&buf[..n]).to_string();
            let body = serde_json::json!({ "ok": true }).to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            req_raw
        });

        node.url = Some(format!("http://{addr}/v1/resource"));
        let resp = execute_request_with_options(
            node,
            None,
            "direct".to_string(),
            ProxyConfig::default(),
            &[],
            10,
            true,
            None,
        )
        .await
        .expect("AWS SigV4 signed request succeeds");
        assert_eq!(resp.status, 200);

        let captured = server.await.unwrap().to_ascii_lowercase();
        assert!(captured.contains("authorization: aws4-hmac-sha256 credential=akia_test_key_id/"));
        assert!(captured.contains("/ap-northeast-1/execute-api/aws4_request"));
        assert!(captured.contains("x-amz-date: "));
        assert!(captured.contains("x-amz-content-sha256: "));
        assert!(captured.contains("x-amz-security-token: sts_temp_session_token_value"));
    });
}

#[test]
fn pure_rust_grpc_proto_codec_roundtrip() {
    use wepost::grpc_proto::{
        decode_grpc_frames, decode_wire_to_json, encode_grpc_frame, encode_json_to_wire,
        parse_proto_to_schema,
    };

    let proto = r#"
        syntax = "proto3";
        package wepost.test;
        message HelloReq {
            string name = 1;
            int32 repeat = 2;
        }
        service Greeter {
            rpc SayHello (HelloReq) returns (HelloReq);
        }
    "#;
    let schema = parse_proto_to_schema(proto, None);
    let method = schema.find_method("wepost.test.Greeter/SayHello").unwrap();
    let payload = json!({ "name": "GPUI", "repeat": 3 });
    let wire = encode_json_to_wire(&payload, &method.input_type, &schema).unwrap();
    let framed = encode_grpc_frame(&wire);
    let frames = decode_grpc_frames(&framed, 1024 * 1024).unwrap();
    assert_eq!(frames.len(), 1);
    let decoded = decode_wire_to_json(&frames[0], Some(&method.output_type), &schema).unwrap();
    assert_eq!(decoded, payload);
}

#[test]
fn wave1_to_wave5_p0_security_and_protocol_regressions() {
    // 1. AWS SigV4 signs x-amz-security-token and x-amz-content-sha256 in SignedHeaders
    let hdrs = wepost::http_engine::compute_aws_sigv4_headers_with_session(
        "POST",
        "https://api.example.com/v1/items",
        "AKIA_TEST",
        "SECRET_TEST",
        "us-east-1",
        "execute-api",
        b"{}",
        "20261229T000000Z",
        Some("STS_TOKEN_123"),
    )
    .expect("sigv4 with session");
    let auth = hdrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("Authorization"))
        .map(|(_, v)| v.as_str())
        .unwrap();
    assert!(
        auth.contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token")
    );

    // 2. HAR 1.2 import with long Chinese URL path never panics on UTF-8 boundary
    let har = json!({
        "log": {
            "version": "1.2",
            "creator": { "name": "Test" },
            "entries": [{
                "request": {
                    "method": "GET",
                    "url": "https://example.com/接口测试路径/这是一个非常非常长的中文接口路径用于测试字节截断不会触发边界崩溃/详情",
                    "headers": [],
                    "queryString": []
                }
            }]
        }
    })
    .to_string();
    let (nodes, _fmt) = wepost::importers::import_postman_or_openapi(&har)
        .expect("HAR Chinese URL should not panic");
    assert_eq!(nodes.len(), 2);

    // 3. curl.exe + compact -XPOST + -e + --oauth2-bearer
    let curl_node = wepost::curl_import::parse_curl_to_node(
        "curl.exe -XPOST -e https://ref.example.com --oauth2-bearer tok_abc https://api.example.com/v1/orders",
        None,
    )
    .expect("curl.exe parses");
    assert_eq!(curl_node.method_str(), "POST");
    assert_eq!(
        curl_node.auth.as_ref().and_then(|a| a.token.as_deref()),
        Some("tok_abc")
    );
    assert!(curl_node.headers.iter().any(|h| h.key == "Referer"));

    // 4. JSONPath compound parenthesized filter + contains + length()
    let data = json!({
        "items": [
            { "a": 1, "b": 2, "c": 9, "name": "alpha-prod", "tags": ["x", "y"] },
            { "a": 1, "b": 0, "c": 3, "name": "beta-dev", "tags": ["z"] },
            { "a": 2, "b": 2, "c": 3, "name": "gamma-prod", "tags": ["x", "y", "z"] }
        ]
    });
    let res1 = wepost::jsonpath::eval_jsonpath(
        &data,
        "$.items[?((@.a == 1) && (@.b == 2 || @.c == 3))].name",
    );
    assert_eq!(res1.len(), 2);
    let res2 = wepost::jsonpath::eval_jsonpath(
        &data,
        "$.items[?(@.name contains 'prod' && length(@.tags) >= 2)].name",
    );
    assert_eq!(res2.len(), 2);

    // 5. Vault encrypts saved_proxy_presets and request_proxy_overrides passwords with AAD roundtrip
    let mut app_data = wepost::model::AppData::default();
    app_data
        .saved_proxy_presets
        .push(wepost::model::SavedProxyPreset {
            id: "p1".into(),
            name: "Jumpbox".into(),
            kind: "ssh".into(),
            scheme: "ssh".into(),
            host: "10.0.0.1".into(),
            port: "22".into(),
            username: "ops".into(),
            password: "super-secret-ssh-pass".into(),
        });
    app_data.request_proxy_overrides.insert(
        "req1".into(),
        wepost::model::RequestProxyOverride {
            mode: "ssh".into(),
            ssh_password: "override-ssh-pass".into(),
            proxy_password: "override-proxy-pass".into(),
            ..Default::default()
        },
    );
    let mut encrypted = wepost::vault::encrypt_app_data_for_disk(&app_data);
    assert!(wepost::vault::is_encrypted_value(
        &encrypted.saved_proxy_presets[0].password
    ));
    assert!(wepost::vault::is_encrypted_value(
        &encrypted.request_proxy_overrides["req1"].ssh_password
    ));
    assert!(wepost::vault::is_encrypted_value(
        &encrypted.request_proxy_overrides["req1"].proxy_password
    ));
    wepost::vault::decrypt_app_data_in_place(&mut encrypted);
    assert_eq!(
        encrypted.saved_proxy_presets[0].password,
        "super-secret-ssh-pass"
    );
    assert_eq!(
        encrypted.request_proxy_overrides["req1"].ssh_password,
        "override-ssh-pass"
    );
    assert_eq!(
        encrypted.request_proxy_overrides["req1"].proxy_password,
        "override-proxy-pass"
    );

    // 6. SVG watermark sanitizer rejects on*=, <use>, xlink:href, url(
    assert!(
        wepost::mcp_server::sanitize_custom_watermark_svg("<svg onbegin=alert(1)></svg>").is_err()
    );
    assert!(
        wepost::mcp_server::sanitize_custom_watermark_svg("<svg><use href='#x'/></svg>").is_err()
    );
    assert!(
        wepost::mcp_server::sanitize_custom_watermark_svg(
            "<svg style='fill:url(http://evil)'></svg>"
        )
        .is_err()
    );
    assert!(
        wepost::mcp_server::sanitize_custom_watermark_svg(
            "<svg viewBox='0 0 10 10'><text>OK</text></svg>"
        )
        .is_ok()
    );

    // 7. Export text redaction covers URL creds, query secrets, glpat- & LTAI
    let redacted = wepost::storage::redact_text_secrets_for_export(
        "https://admin:hunter2@corp.local/api?token=abc123456&key=LTAI5t1234567890abcd",
    );
    assert!(!redacted.contains("hunter2"));
    assert!(!redacted.contains("abc123456"));
    assert!(!redacted.contains("LTAI5t1234567890abcd"));

    // 8. Diff ignore_fields + JSON5 trailing comma stripping + SHA-512
    let rep = wepost::diff::diff_responses_with_ignore(
        r#"{"id":1,"timestamp":100}"#,
        r#"{"id":1,"timestamp":200}"#,
        &["timestamp".to_string()],
    );
    assert!(rep.json_changes.is_empty());
    let cleaned = wepost::toolbox::strip_json_comments("{\"a\": 1, /* trailing */ }");
    assert!(serde_json::from_str::<serde_json::Value>(&cleaned).is_ok());
    assert_eq!(wepost::toolbox::sha512_hex("abc").len(), 128);

    // 9. Hash-chained compliance audit log
    let tmp_dir = std::env::temp_dir().join(format!("wepost-audit-test-{}", uuid::Uuid::new_v4()));
    wepost::security::append_compliance_audit_event(
        &tmp_dir,
        "send_request",
        "GET /health",
        "200 OK",
    )
    .expect("audit 1");
    wepost::security::append_compliance_audit_event(
        &tmp_dir,
        "export",
        "workspace.json",
        "redacted",
    )
    .expect("audit 2");
    let raw = std::fs::read_to_string(tmp_dir.join("audit.jsonl")).unwrap();
    let lines: Vec<serde_json::Value> = raw
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1]["prev_hash"], lines[0]["hash"]);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn wave7_auth_inherit_ssh_config_and_pre_script_mutations() {
    use wepost::model::{AuthConfig, TreeNode};

    // 1. Folder/Collection auth inheritance
    let mut col = TreeNode::new_collection("c1".into(), "Corp API");
    col.auth = Some(AuthConfig {
        auth_type: "bearer".into(),
        token: Some("inherited_tok_123".into()),
        ..Default::default()
    });
    let folder = TreeNode::new_folder("f1".into(), "Orders", Some("c1".into()));
    let mut req = TreeNode::new_request("r1".into(), "Get Order", Some("f1".into()));
    req.auth = Some(AuthConfig {
        auth_type: "inherit".into(),
        ..Default::default()
    });
    let nodes = vec![col, folder, req.clone()];
    let (eff, src) = wepost::http_engine::resolve_effective_auth(&req, &nodes).unwrap();
    assert_eq!(eff.auth_type, "bearer");
    assert_eq!(eff.token.as_deref(), Some("inherited_tok_123"));
    assert_eq!(src.as_deref(), Some("Corp API"));

    // 2. ~/.ssh/config parser
    let ssh_cfg = r#"
        Host *
            ServerAliveInterval 60
        Host prod-bastion
            HostName 10.20.30.40
            Port 2222
            User opsadmin
    "#;
    let presets = wepost::ssh_tunnel::parse_ssh_config_hosts(ssh_cfg);
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0].name, "prod-bastion");
    assert_eq!(presets[0].host, "10.20.30.40");
    assert_eq!(presets[0].port, "2222");
    assert_eq!(presets[0].username, "opsadmin");

    // 3. Pre-request script full request read/write + pm.test()
    let mut r = TreeNode::new_request("r2".into(), "Sign", None);
    r.method = Some("POST".into());
    r.url = Some("https://api.example.com/pay".into());
    r.body = Some("{\"amount\":100}".into());
    let pre = r#"
        let sig = hmacSha256("sec", req_method + ":" + req_body);
        setHeader("X-Sig", sig);
        setParam("ts", "1700000000");
        pm.test("body present", req_body.len() > 0);
    "#;
    let res = wepost::script_engine::run_pre_script_with_request(pre, &Default::default(), &r);
    assert_eq!(res.added_headers.len(), 1);
    assert_eq!(res.added_params.len(), 1);
    assert_eq!(res.assertions.len(), 1);
    assert!(res.assertions[0].passed);
    wepost::script_engine::apply_pre_script_mutations(&mut r, &res);
    assert!(r.headers.iter().any(|h| h.key == "X-Sig"));
    assert!(
        r.params
            .iter()
            .any(|p| p.key == "ts" && p.value == "1700000000")
    );
}

#[test]
fn wave9_git_cleanup_codegen_redaction_and_enterprise_policy() {
    use wepost::codegen::{CodeLang, CodegenOptions, generate_code_with_options};
    use wepost::model::{AppData, AuthConfig, TreeNode};

    // 1. Codegen secret redaction & env-var placeholder
    let mut node = TreeNode::new_request("r1".into(), "Secret Call", None);
    node.url = Some("https://api.example.com/v1/secret".into());
    node.auth = Some(AuthConfig {
        auth_type: "bearer".into(),
        token: Some("sk-live-secret-999999999".into()),
        ..Default::default()
    });
    let py_code = generate_code_with_options(
        CodeLang::PythonRequests,
        &node,
        None,
        CodegenOptions {
            redact_secrets: true,
            use_env_vars: true,
        },
    );
    assert!(!py_code.contains("sk-live-secret-999999999"));
    assert!(py_code.contains("WEPOST_TOKEN"));

    // 2. EnterprisePolicy domain whitelist matching
    let policy = wepost::security::EnterprisePolicy {
        forbid_disable_ssl: true,
        forbid_unredacted_export: true,
        allowed_domains: vec!["*.corp.internal".into(), "api.partner.local".into()],
        ..Default::default()
    };
    assert!(policy.is_host_allowed("gw.corp.internal"));
    assert!(policy.is_host_allowed("corp.internal"));
    assert!(policy.is_host_allowed("api.partner.local"));
    assert!(!policy.is_host_allowed("evil.example.com"));

    // 3. Git export removes stale `.wepost.json` ghost files
    let tmp_dir = std::env::temp_dir().join(format!("wepost-git-clean-{}", uuid::Uuid::new_v4()));
    let mut ws = AppData::default().workspaces.remove(0);
    let col = TreeNode::new_collection("c1".into(), "Svc");
    let req1 = TreeNode::new_request("req_keep".into(), "Keep", Some("c1".into()));
    let req2 = TreeNode::new_request("req_drop".into(), "DropMe", Some("c1".into()));
    ws.nodes = vec![col.clone(), req1.clone(), req2];
    let n1 = wepost::storage::export_workspace_git_dir(&ws, &tmp_dir).expect("export 1");
    assert_eq!(n1, 2);
    ws.nodes = vec![col, req1];
    let n2 = wepost::storage::export_workspace_git_dir(&ws, &tmp_dir).expect("export 2");
    assert_eq!(n2, 1);
    let remaining: Vec<_> = std::fs::read_dir(tmp_dir.join("Svc"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".wepost.json"))
        .collect();
    assert_eq!(remaining.len(), 1);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn wave12_toolbox_crc32_uuidv7_and_graphql_strict() {
    assert_eq!(wepost::toolbox::crc32_hex(b"123456789"), "cbf43926");
    let u7 = wepost::toolbox::generate_uuid_v7();
    assert_eq!(u7.len(), 36);
    assert_eq!(u7.as_bytes()[14], b'7');

    // Strict GraphQL payload builder rejects malformed variables JSON and preserves operationName
    assert!(
        wepost::realtime::build_graphql_payload_checked("query { me { id } }", "{bad json}", None)
            .is_err()
    );
    let ok = wepost::realtime::build_graphql_payload_checked(
        "query GetMe { me { id } }",
        "{\"id\":1}",
        Some("GetMe"),
    )
    .expect("valid gql");
    let v: serde_json::Value = serde_json::from_str(&ok).unwrap();
    assert_eq!(v["operationName"], "GetMe");
    assert_eq!(v["variables"]["id"], 1);
}

#[test]
fn wave13_binary_yaml_sidecar_and_plugin_daemon() {
    // 1. #002 Lossless binary response + hex dump + save_raw_to_file
    let png_magic: Vec<u8> = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0xFF];
    assert!(wepost::model::HttpResponseData::is_binary_content_type(
        "image/png"
    ));
    assert!(wepost::model::HttpResponseData::is_binary_content_type(
        "application/pdf"
    ));
    assert!(!wepost::model::HttpResponseData::is_binary_content_type(
        "application/json"
    ));
    let hex = wepost::model::HttpResponseData::format_hex_dump(&png_magic, 64);
    assert!(hex.contains("89 50 4e 47"));
    let resp = wepost::model::HttpResponseData {
        status: 200,
        status_text: "OK".into(),
        duration_ms: 10,
        size_bytes: png_magic.len(),
        headers: vec![("content-type".into(), "image/png".into())],
        body: hex,
        formatted_body: String::new(),
        content_type: "image/png".into(),
        final_url: "https://example.com/logo.png".into(),
        timeline: None,
        ai_metrics: None,
        raw_bytes: Some(std::sync::Arc::new(png_magic.clone())),
        cached_pretty_lines: std::sync::Arc::new(Vec::new()),
        cached_raw_lines: std::sync::Arc::new(Vec::new()),
        cached_json: None,
        leak_warnings: Vec::new(),
    }
    .with_caches();
    assert!(resp.is_binary());
    assert_eq!(resp.suggested_extension(), "png");
    let tmp_bin = std::env::temp_dir().join(format!("wepost_bin_{}.png", std::process::id()));
    let written = resp.save_raw_to_file(&tmp_bin).expect("save raw");
    assert_eq!(written, png_magic.len());
    assert_eq!(std::fs::read(&tmp_bin).unwrap(), png_magic);
    let _ = std::fs::remove_file(&tmp_bin);

    // 2. #253 YAML block scalars, anchors/aliases, merge keys & OpenAPI 3.1 type array
    let yaml = r#"
openapi: "3.1.0"
info:
  title: Demo
  description: |-
    Line 1
    Line 2
  summary: >-
    Folded
    paragraph
x-base: &base_props
  id:
    type: ["string", "null"]
paths:
  /items:
    post:
      summary: Create
      requestBody:
        content:
          application/json:
            schema:
              type: object
              properties:
                <<: *base_props
                name:
                  type: string
"#;
    let parsed = wepost::importers::parse_yaml_to_json(yaml).expect("parse yaml");
    assert_eq!(parsed["info"]["description"], "Line 1\nLine 2");
    assert_eq!(parsed["info"]["summary"], "Folded paragraph");
    assert_eq!(
        parsed["paths"]["/items"]["post"]["requestBody"]["content"]["application/json"]["schema"]["properties"]
            ["id"]["type"],
        serde_json::json!(["string", "null"])
    );
    let (nodes, kind) = wepost::importers::import_postman_or_openapi(yaml).expect("import openapi");
    assert!(kind.starts_with("OpenAPI / Swagger"));
    let post_node = nodes.iter().find(|n| n.is_request()).expect("post node");
    let body_str = post_node.body.as_deref().unwrap_or("");
    assert!(
        body_str.contains("\"id\""),
        "OpenAPI 3.1 merged prop should synthesize: {body_str}"
    );

    // 3. #355 Sidecar storage for history.jsonl / trash.json / cookies.json
    let tmp_dir = std::env::temp_dir().join(format!("wepost_sidecar_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let mut app = wepost::model::AppData::default();
    app.history.push(wepost::model::HistoryEntry {
        id: "h1".into(),
        timestamp_ms: 1_700_000_000_000,
        name: "Health".into(),
        method: "GET".into(),
        url: "https://example.com/health".into(),
        status: 200,
        status_text: "OK".into(),
        duration_ms: 15,
        size_bytes: 11,
        req_id: Some("r1".into()),
        request_headers: vec![],
        request_body: None,
        response_body: Some("{\"ok\":true}".into()),
    });
    wepost::storage::save_sidecars_to_dir(&tmp_dir, &app).expect("save sidecars");
    assert!(wepost::storage::history_sidecar_path(&tmp_dir).exists());
    assert!(wepost::storage::trash_sidecar_path(&tmp_dir).exists());
    assert!(wepost::storage::cookies_sidecar_path(&tmp_dir).exists());
    let h_raw = std::fs::read_to_string(wepost::storage::history_sidecar_path(&tmp_dir)).unwrap();
    assert!(h_raw.contains("https://example.com/health"));
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // 4. #451 Daemon stdio worker pool round-trip using lightweight shell/python echo
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let script = r#"import sys, json
for line in sys.stdin:
    t = line.strip()
    if t == "__PING__":
        print('{"pong":true}', flush=True)
    elif t:
        d = json.loads(t)
        print(json.dumps({"ok": True, "status": 200, "body": {"echo": d.get("n")}}), flush=True)
"#;
        let args = vec!["-u".to_string(), "-c".to_string(), script.to_string()];
        let r1 = wepost::plugins::execute_daemon_stdio_request(
            "test-py-daemon",
            "python3",
            &args,
            &[],
            r#"{"n":1}"#,
            5000,
            60,
        )
        .await
        .expect("daemon req 1");
        assert!(r1.contains("\"echo\": 1") || r1.contains("\"echo\":1"));
        let r2 = wepost::plugins::execute_daemon_stdio_request(
            "test-py-daemon",
            "python3",
            &args,
            &[],
            r#"{"n":2}"#,
            5000,
            60,
        )
        .await
        .expect("daemon req 2");
        assert!(r2.contains("\"echo\": 2") || r2.contains("\"echo\":2"));
        wepost::plugins::shutdown_all_plugin_daemons().await;
    });
}

#[test]
fn wave14_grpc_wkt_deps_tls_and_proxy_tunnel() {
    use wepost::grpc_proto::{
        ProtoSchema, decode_wire_to_json, encode_json_to_wire, encode_string_field,
        parse_file_descriptor_proto_with_deps,
    };

    let schema = ProtoSchema::default();

    // 1. #029 WKT Timestamp, Duration, FieldMask, Struct/Value/ListValue, Wrappers, Empty, Any
    let ts_wire = encode_json_to_wire(
        &serde_json::json!("2026-12-29T01:23:45.125Z"),
        "google.protobuf.Timestamp",
        &schema,
    )
    .expect("encode Timestamp");
    let ts_dec = decode_wire_to_json(&ts_wire, Some("google.protobuf.Timestamp"), &schema).unwrap();
    assert_eq!(ts_dec, serde_json::json!("2026-12-29T01:23:45.125Z"));

    let dur_wire = encode_json_to_wire(
        &serde_json::json!("3.5s"),
        "google.protobuf.Duration",
        &schema,
    )
    .expect("encode Duration");
    let dur_dec =
        decode_wire_to_json(&dur_wire, Some("google.protobuf.Duration"), &schema).unwrap();
    assert_eq!(dur_dec, serde_json::json!("3.5s"));

    let fm_wire = encode_json_to_wire(
        &serde_json::json!("user.name,user.email"),
        "google.protobuf.FieldMask",
        &schema,
    )
    .expect("encode FieldMask");
    let fm_dec = decode_wire_to_json(&fm_wire, Some("google.protobuf.FieldMask"), &schema).unwrap();
    assert_eq!(fm_dec, serde_json::json!("user.name,user.email"));

    let st_in = serde_json::json!({"k": "v", "n": 42.0, "ok": true, "arr": [1.0, null, "x"]});
    let st_wire = encode_json_to_wire(&st_in, "google.protobuf.Struct", &schema).unwrap();
    let st_dec = decode_wire_to_json(&st_wire, Some("google.protobuf.Struct"), &schema).unwrap();
    assert_eq!(st_dec, st_in);

    let wrap_wire = encode_json_to_wire(
        &serde_json::json!("hello"),
        "google.protobuf.StringValue",
        &schema,
    )
    .unwrap();
    assert_eq!(
        decode_wire_to_json(&wrap_wire, Some("google.protobuf.StringValue"), &schema).unwrap(),
        serde_json::json!("hello")
    );

    let any_in = serde_json::json!({
        "@type": "type.googleapis.com/google.protobuf.Duration",
        "value": "2.25s"
    });
    let any_wire = encode_json_to_wire(&any_in, "google.protobuf.Any", &schema).unwrap();
    let any_dec = decode_wire_to_json(&any_wire, Some("google.protobuf.Any"), &schema).unwrap();
    assert_eq!(any_dec, any_in);

    // 2. #027 FileDescriptorProto dependency extraction (field 3)
    let mut fd_bytes = Vec::new();
    encode_string_field(2, "demo.v1", &mut fd_bytes);
    encode_string_field(3, "google/protobuf/timestamp.proto", &mut fd_bytes);
    encode_string_field(3, "common/types.proto", &mut fd_bytes);
    let mut dep_schema = ProtoSchema::default();
    let deps = parse_file_descriptor_proto_with_deps(&fd_bytes, &mut dep_schema).unwrap();
    assert_eq!(
        deps,
        vec![
            "google/protobuf/timestamp.proto".to_string(),
            "common/types.proto".to_string()
        ]
    );

    // 3. #030 Shared rustls ClientConfig with custom ALPN
    let cfg_strict =
        wepost::grpc_engine::build_tls_client_config_with_alpn(true, vec![b"http/1.1".to_vec()]);
    assert_eq!(cfg_strict.alpn_protocols, vec![b"http/1.1".to_vec()]);
    let cfg_insecure =
        wepost::grpc_engine::build_tls_client_config_with_alpn(false, vec![b"h2".to_vec()]);
    assert_eq!(cfg_insecure.alpn_protocols, vec![b"h2".to_vec()]);

    // 4. #028 HTTP CONNECT proxy tunnel end-to-end against local mock proxy
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let n = sock.read(&mut buf).await.unwrap();
            let req_str = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(req_str.starts_with("CONNECT api.example.com:443 HTTP/1.1"));
            assert!(req_str.contains("Proxy-Authorization: Basic "));
            sock.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                .await
                .unwrap();
            sock.write_all(b"TUNNEL_OK").await.unwrap();
        });
        let proxy_url = format!("http://user:pass@{proxy_addr}");
        let mut tunneled =
            wepost::grpc_engine::connect_tcp_via_proxy("api.example.com", 443, Some(&proxy_url))
                .await
                .expect("HTTP CONNECT proxy tunnel");
        let mut reply = [0u8; 9];
        tunneled.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"TUNNEL_OK");
        server_task.await.unwrap();
    });
}

#[test]
fn wave15_mcp_snapshot_incremental_sse_and_compact_response() {
    // 1. #226 McpBridge in-memory AppData snapshot eliminates disk read races
    let bridge = wepost::mcp_server::McpBridge::new();
    assert!(bridge.snapshot_app_data().is_none());
    let mut app = wepost::model::AppData::default();
    app.workspaces[0].name = "LiveInMemoryWS".into();
    bridge.sync_app_snapshot(&app);
    let snap = bridge.snapshot_app_data().expect("live snapshot");
    assert_eq!(snap.workspaces[0].name, "LiveInMemoryWS");

    // 2. #427 IncrementalSseFormatter formats SSE chunks in O(N)
    let mut sse = wepost::http_engine::IncrementalSseFormatter::default();
    sse.push_bytes(b"data: {\"a\":1}\n");
    sse.push_bytes(b"data: [DONE]\n");
    sse.flush_tail();
    let out = sse.formatted_str();
    assert!(out.contains("\"a\": 1"));
    assert!(out.contains("data: [DONE]"));

    // 3. #429 Compact line ranges + lazy JSON parsing for large payloads
    let big_body = format!("{{\"items\": [{}]}}", vec!["1"; 200_000].join(","));
    assert!(big_body.len() > 256 * 1024);
    let ranges = wepost::model::HttpResponseData::compute_line_ranges("a\r\nb\nc");
    assert_eq!(ranges.len(), 3);
    let resp = wepost::model::HttpResponseData {
        status: 200,
        status_text: "OK".into(),
        duration_ms: 5,
        size_bytes: big_body.len(),
        headers: vec![],
        body: big_body,
        formatted_body: String::new(),
        content_type: "application/json".into(),
        final_url: "https://example.com".into(),
        timeline: None,
        ai_metrics: None,
        raw_bytes: None,
        cached_pretty_lines: std::sync::Arc::new(Vec::new()),
        cached_raw_lines: std::sync::Arc::new(Vec::new()),
        cached_json: None,
        leak_warnings: Vec::new(),
    }
    .with_caches();
    assert!(
        resp.cached_json.is_none(),
        "large JSON should defer eager parsing"
    );
    assert!(
        resp.parse_json_lazy().is_some(),
        "lazy JSON should parse on demand"
    );
}

#[test]
fn wave17_i18n_external_resources_and_core_workspace() {
    // 1. #476 Externalized key-based i18n with parameter interpolation & ICU plural rules
    assert_eq!(wepost::i18n::tr_key("zh-CN", "req.send"), "发送");
    assert_eq!(wepost::i18n::tr_key("en", "req.send"), "Send");
    assert_eq!(wepost::i18n::tr_key("ja", "req.send"), "送信");
    assert_eq!(
        wepost::i18n::tr_fmt("en", "error.timeout", &[("secs", "30")]),
        "Request timed out (30s)"
    );
    assert_eq!(
        wepost::i18n::tr_fmt("en", "count.requests", &[("count", "1")]),
        "1 request"
    );
    assert_eq!(
        wepost::i18n::tr_fmt("en", "count.requests", &[("count", "5")]),
        "5 requests"
    );
    let parity = wepost::i18n::audit_i18n_key_parity();
    for (loc, missing) in parity {
        assert!(missing.is_empty(), "Locale {loc} missing keys: {missing:?}");
    }

    // 2. #404 Multi-crate Cargo Workspace `wepost-core`
    assert_eq!(wepost::wepost_core::WEPOST_DATA_SCHEMA_VERSION, 2);
}

#[test]
fn wave18_http_cookies_auth_wsdl_path_params() {
    // 1. #010 RFC 6265 PSL + host_only + Max-Age=0 deletion
    assert!(wepost::http_engine::is_public_suffix("com"));
    assert!(wepost::http_engine::is_public_suffix("co.uk"));
    assert!(!wepost::http_engine::is_public_suffix("api.example.com"));

    let headers = vec![
        ("Set-Cookie".into(), "bad=1; Domain=com".into()),
        ("Set-Cookie".into(), "sid=abc; Path=/".into()),
    ];
    let extracted =
        wepost::http_engine::extract_set_cookies("https://api.example.com/v1", &headers);
    assert_eq!(extracted.len(), 1);
    assert_eq!(extracted[0].name, "sid");
    assert!(extracted[0].host_only);

    let mut jar = extracted;
    let del = wepost::http_engine::extract_set_cookies(
        "https://api.example.com/v1",
        &[("Set-Cookie".into(), "sid=; Path=/; Max-Age=0".into())],
    );
    wepost::http_engine::merge_cookies_rfc6265(&mut jar, del);
    assert!(jar.is_empty(), "Max-Age=0 must delete persisted cookie");

    // 2. #013 Path Params extraction and substitution
    let keys = wepost::http_engine::extract_path_params_from_url(
        "https://api.example.com/users/:user_id/orders/{orderId}?page=1",
    );
    assert_eq!(keys, vec!["user_id".to_string(), "orderId".to_string()]);
    let resolved = wepost::http_engine::resolve_path_params_in_url(
        "https://api.example.com/users/:user_id/orders/{orderId}",
        &[
            wepost::model::KVItem {
                id: "1".into(),
                key: "user_id".into(),
                value: "42".into(),
                enabled: true,
                description: None,
            },
            wepost::model::KVItem {
                id: "2".into(),
                key: "orderId".into(),
                value: "A B".into(),
                enabled: true,
                description: None,
            },
        ],
        &std::collections::HashMap::new(),
    );
    assert_eq!(resolved, "https://api.example.com/users/42/orders/A%20B");

    // 3. #008 MIME inference
    assert_eq!(
        wepost::http_engine::infer_mime_from_path("report.pdf"),
        "application/pdf"
    );
    assert_eq!(
        wepost::http_engine::infer_mime_from_path("photo.png"),
        "image/png"
    );

    // 4. #011 Digest & Hawk Auth headers
    let digest = wepost::http_engine::compute_digest_auth_header(
        "alice",
        "secret",
        "api",
        "nonce123",
        "GET",
        "/v1/items",
        Some("auth"),
        "00000001",
        "cnonce1",
        "SHA-256",
    );
    assert!(digest.starts_with("Digest username=\"alice\""));
    assert!(digest.contains("algorithm=SHA-256"));
    let hawk = wepost::http_engine::compute_hawk_auth_header(
        "dh37fgj492je",
        "werxhqb98rpaxn39848xrunpaw3489ruxnpa98w4rxn",
        "GET",
        "/resource/1",
        "example.com",
        8000,
        1353832234,
        "j4h3g2",
    );
    assert!(hawk.starts_with("Hawk id=\"dh37fgj492je\""));
    assert!(hawk.contains("mac=\""));

    // 5. #012 WSDL schema element & import extraction + typed SOAP skeleton
    let wsdl_xml = r#"
    <wsdl:definitions targetNamespace="http://example.com/svc">
      <wsdl:import location="common.wsdl"/>
      <wsdl:types>
        <xsd:schema>
          <xsd:complexType name="GetOrder">
            <xsd:sequence>
              <xsd:element name="orderId" type="xsd:string"/>
              <xsd:element name="limit" type="xsd:int"/>
            </xsd:sequence>
          </xsd:complexType>
        </xsd:schema>
      </wsdl:types>
    </wsdl:definitions>"#;
    let elems = wepost::wsdl::parse_wsdl_schema_elements(wsdl_xml);
    assert_eq!(elems.get("GetOrder").map(|v| v.len()), Some(2));
    assert_eq!(
        wepost::wsdl::parse_wsdl_imports(wsdl_xml),
        vec!["common.wsdl".to_string()]
    );
    let env_xml = wepost::wsdl::build_typed_soap_envelope(
        "http://example.com/svc",
        "GetOrder",
        false,
        elems.get("GetOrder").unwrap(),
    );
    assert!(env_xml.contains("<!-- type: xsd:string -->"));
}

#[test]
fn wave19_grpc_realtime_proxy_routing_and_pac() {
    // 1. #032, #033, #035 gRPC timeout, gzip frame, and status-details-bin
    assert_eq!(
        wepost::grpc_proto::format_grpc_timeout_header(30_000),
        "30S"
    );
    assert_eq!(
        wepost::grpc_proto::format_grpc_timeout_header(2500),
        "2500m"
    );
    let gz_frame = wepost::grpc_proto::encode_grpc_frame_compressed(b"hello grpc", true).unwrap();
    assert_eq!(gz_frame[0], 1);
    let dec = wepost::grpc_proto::decode_grpc_frames(&gz_frame, 1024).unwrap();
    assert_eq!(dec[0], b"hello grpc");

    let mut status_wire = Vec::new();
    wepost::grpc_proto::encode_string_field(2, "quota exceeded", &mut status_wire);
    let b64 = wepost::toolbox::base64_encode(&status_wire);
    let status_json = wepost::grpc_proto::decode_grpc_status_details_bin(&b64).unwrap();
    assert_eq!(status_json["message"], "quota exceeded");

    // 2. #038, #039 Realtime backoff + Auth/Cookie header injection
    let rc = wepost::realtime::ReconnectConfig::default();
    assert_eq!(rc.backoff_delay_ms(0, None), 1000);
    assert_eq!(rc.backoff_delay_ms(2, None), 4000);
    assert_eq!(rc.backoff_delay_ms(0, Some(2500)), 2500);
    let auth = wepost::model::AuthConfig {
        auth_type: "bearer".into(),
        token: Some("tok_ws".into()),
        ..Default::default()
    };
    let hdrs = wepost::realtime::build_realtime_auth_and_cookie_headers(
        Some(&auth),
        &std::collections::HashMap::new(),
        &[wepost::model::CookieRecord {
            id: "1".into(),
            domain: "ws.example.com".into(),
            name: "sid".into(),
            value: "v1".into(),
            path: "/".into(),
            secure: true,
            http_only: true,
            same_site: None,
            expires_at: None,
            host_only: true,
        }],
        "wss://ws.example.com/stream",
        Some("graphql-transport-ws"),
        &[],
    );
    assert!(
        hdrs.iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("authorization") && v == "Bearer tok_ws")
    );
    assert!(
        hdrs.iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("cookie") && v == "sid=v1")
    );
    assert!(
        hdrs.iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("sec-websocket-protocol")
                && v == "graphql-transport-ws")
    );

    // 3. #056, #057, #059, #060, #063, #065 SSH advanced args, askpass, CIDR/domain routing, live preset, PAC
    let ssh_args = wepost::ssh_tunnel::build_ssh_advanced_args(
        Some("bastion1"),
        None,
        Some((18080, "10.0.0.5", 8080)),
    );
    assert!(ssh_args.contains(&"-J".to_string()));
    assert!(ssh_args.contains(&"127.0.0.1:18080:10.0.0.5:8080".to_string()));
    assert!(wepost::ssh_tunnel::generate_safe_askpass_script(true).contains("powershell"));

    let rules = vec![
        wepost::ssh_tunnel::ProxyRouteRule {
            pattern: "*.corp.example".into(),
            target: "preset:ssh-a".into(),
            enabled: true,
        },
        wepost::ssh_tunnel::ProxyRouteRule {
            pattern: "10.20.0.0/16".into(),
            target: "http://proxy.local:8080".into(),
            enabled: true,
        },
    ];
    assert_eq!(
        wepost::ssh_tunnel::match_proxy_route("https://api.corp.example/v1", &rules),
        Some("preset:ssh-a")
    );
    assert_eq!(
        wepost::ssh_tunnel::match_proxy_route("http://10.20.5.9:9000/ping", &rules),
        Some("http://proxy.local:8080")
    );

    let pac = r#"
function FindProxyForURL(url, host) {
  if (dnsDomainIs(host, ".corp.example")) return "PROXY 10.0.0.1:8080";
  return "DIRECT";
}
"#;
    assert_eq!(
        wepost::ssh_tunnel::evaluate_pac_script(pac, "https://a.corp.example/", "a.corp.example"),
        "PROXY 10.0.0.1:8080"
    );
    assert_eq!(
        wepost::ssh_tunnel::evaluate_pac_script(
            pac,
            "https://public.example.org/",
            "public.example.org"
        ),
        "DIRECT"
    );
}

#[test]
fn wave20_scripts_flow_mock_security_and_core_errors() {
    // 1. #081 Onion-model inherited pre/post scripts
    let mut col = wepost::model::TreeNode::new_collection("c1".into(), "Col");
    col.pre_script = Some("setVar(\"a\", \"1\");".into());
    col.post_script = Some("log(\"col_post\");".into());
    let mut req = wepost::model::TreeNode::new_request("r1".into(), "Req", Some("c1".into()));
    req.pre_script = Some("setVar(\"b\", \"2\");".into());
    req.post_script = Some("log(\"req_post\");".into());
    let (pre, post) = wepost::script_engine::collect_inherited_scripts(&req, &[col, req.clone()]);
    assert_eq!(pre, vec!["setVar(\"a\", \"1\");", "setVar(\"b\", \"2\");"]);
    assert_eq!(post, vec!["log(\"req_post\");", "log(\"col_post\");"]);

    // 2. #084, #085 Flow retry policy & DAG branching
    let retry = wepost::flow_runner::FlowRetryPolicy {
        retry_count: 3,
        retry_delay_ms: 10,
        retry_on_status: vec![502, 503],
        poll_until_condition: String::new(),
    };
    let empty_vars = std::collections::HashMap::new();
    assert!(retry.should_retry(0, 503, false, &empty_vars));
    assert!(!retry.should_retry(3, 503, false, &empty_vars));
    let branch = wepost::flow_runner::FlowBranchRule {
        on_pass_goto: Some(3),
        on_fail_goto: Some(1),
        parallel_group: Some("g1".into()),
    };
    assert_eq!(
        wepost::flow_runner::resolve_next_flow_step_index(0, 5, true, Some(&branch)),
        Some(3)
    );
    assert_eq!(
        wepost::flow_runner::resolve_next_flow_step_index(0, 5, false, Some(&branch)),
        Some(1)
    );

    // 3. #087, #088 Mock route fault injection & dynamic template
    let beh = wepost::mock_server::MockRouteBehavior {
        status_code: 201,
        fault_rate_pct: 20,
        fault_status: 503,
        ..Default::default()
    };
    assert_eq!(beh.effective_status(5), 503);
    assert_eq!(beh.effective_status(50), 201);
    let mut pparams = std::collections::HashMap::new();
    pparams.insert("id".into(), "99".into());
    let mut qparams = std::collections::HashMap::new();
    qparams.insert("page".into(), "2".into());
    let body = serde_json::json!({"user": "alice"});
    let rendered = wepost::mock_server::render_mock_response_template(
        r#"{"id":"{{req.params.id}}","page":"{{req.query.page}}","user":"{{req.body.user}}"}"#,
        &pparams,
        &qparams,
        Some(&body),
    );
    assert_eq!(rendered, r#"{"id":"99","page":"2","user":"alice"}"#);

    // 4. #382, #389 Zero-width forensic watermark + SARIF 2.1 / HTML audit reports
    let zw = wepost::security::encode_zero_width_watermark("emp-1024");
    assert_eq!(
        wepost::security::decode_zero_width_watermark(&zw),
        "emp-1024"
    );
    let sarif = wepost::security::export_audit_sarif_21(&[]);
    assert!(sarif.contains("\"version\": \"2.1.0\""));
    let html = wepost::security::export_audit_html(&[]);
    assert!(html.contains("WePost Security Audit Report"));

    // 5. #407 Typed WePostError
    let err = wepost::wepost_core::WePostError::Timeout(5000);
    assert_eq!(err.to_string(), "TimeoutError: exceeded 5000ms");
}

#[test]
fn wave21_vault_rotation_auth_matrix_and_storage_resilience() {
    // 1. #308, #316 PBKDF2 master key derivation + kid-tagged key rotation
    let k1 = wepost::vault::derive_master_key_pbkdf2(b"pass-1", b"salt-1", 1000);
    let k2 = wepost::vault::derive_master_key_pbkdf2(b"pass-2", b"salt-2", 1000);
    assert_ne!(&*k1, &*k2);
    let ct = wepost::vault::encrypt_with_kid("k2", &k2, "top-secret", b"ctx:1").unwrap();
    let mut ring = std::collections::HashMap::new();
    ring.insert("k1".into(), *k1);
    ring.insert("k2".into(), *k2);
    assert_eq!(
        wepost::vault::decrypt_with_keyring(&ring, &ct, b"ctx:1").unwrap(),
        "top-secret"
    );

    // 2. #312 SSH key + agent args
    let ssh_k = wepost::ssh_tunnel::build_ssh_key_and_agent_args(Some("~/.ssh/id_ed25519"), true);
    assert!(ssh_k.contains(&"-i".to_string()));
    assert!(ssh_k.contains(&"-A".to_string()));

    // 3. #331, #333, #334, #335, #340 Digest parser, OIDC, JWKS, custom HMAC, SigV4 cURL
    let dmap = wepost::http_engine::parse_www_authenticate_digest(
        r#"Digest realm="corp", qop="auth", nonce="abc123", algorithm=SHA-256"#,
    );
    assert_eq!(dmap.get("realm").map(String::as_str), Some("corp"));
    assert_eq!(dmap.get("nonce").map(String::as_str), Some("abc123"));
    let oidc = wepost::http_engine::parse_oidc_discovery_json(
        r#"{"issuer":"https://idp.example.com","token_endpoint":"https://idp.example.com/token","jwks_uri":"https://idp.example.com/jwks"}"#,
    )
    .unwrap();
    assert_eq!(oidc.token_endpoint, "https://idp.example.com/token");
    let jwk = wepost::http_engine::find_jwk_by_kid(r#"{"keys":[{"kid":"k1","kty":"RSA"}]}"#, "k1");
    assert!(jwk.is_some());
    let sig =
        wepost::http_engine::compute_custom_hmac_signature("HMAC-SHA256", "sk", "payload", "hex");
    assert_eq!(sig.len(), 64);

    // 4. #356, #359, #362, #364 Workspace sharding, .wepost.local.env, GFS backups, corrupt JSON salvage
    let tmp = std::env::temp_dir().join(format!("wepost_w21_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let app = wepost::model::AppData::default();
    let shard = wepost::storage::save_workspace_shard(&tmp, &app.workspaces[0]).unwrap();
    assert!(shard.exists());
    let loaded_ws = wepost::storage::load_workspace_shard(&tmp, &app.workspaces[0].id).unwrap();
    assert_eq!(loaded_ws.name, app.workspaces[0].name);

    let mut ov = std::collections::HashMap::new();
    ov.insert("API_SECRET".into(), "local-only-val".into());
    wepost::storage::save_local_env_overrides(&tmp, &ov).unwrap();
    assert_eq!(
        wepost::storage::load_local_env_overrides(&tmp)
            .get("API_SECRET")
            .map(String::as_str),
        Some("local-only-val")
    );

    let now = 20 * 86400;
    let del = wepost::storage::select_gfs_backups_to_delete(
        &[
            (std::path::PathBuf::from("new.json"), now - 60),
            (std::path::PathBuf::from("old.json"), now - 20 * 86400),
        ],
        now,
    );
    assert_eq!(del, vec![std::path::PathBuf::from("old.json")]);

    let partial_corrupt = r#"{"workspaces":[{"id":"ws_ok","name":"GoodWS","nodes":[{"id":"n1","name":"Ping","type":"request","method":"GET","url":"https://example.com"}],"envs":"CORRUPT_NOT_ARRAY"}]}"#;
    let salvaged =
        wepost::storage::salvage_corrupt_app_data_json(partial_corrupt).expect("salvaged");
    assert_eq!(salvaged.workspaces[0].name, "GoodWS");
    assert_eq!(salvaged.workspaces[0].nodes.len(), 1);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn wave22_ai_mcp_importers_modelgen_diff_and_jsonpath() {
    // 1. #205, #210, #212, #213 AI Responses API + Cost CNY + Dataset assertion
    let resp_api = serde_json::json!({"output_text": "hello world"});
    assert_eq!(
        wepost::ai_stream::extract_openai_responses_text(&resp_api).as_deref(),
        Some("hello world")
    );
    let cost_cny = wepost::ai_stream::estimate_llm_cost_with_overrides(
        "gpt-5",
        1_000_000,
        1_000_000,
        0,
        &[],
        Some(7.2),
    )
    .unwrap();
    assert!((cost_cny - 90.0).abs() < 0.01);
    let eval_row = wepost::ai_stream::EvalDatasetRow {
        id: "1".into(),
        prompt: "hi".into(),
        expected_contains: Some("ok".into()),
        require_json: true,
        max_latency_ms: Some(500),
    };
    assert!(wepost::ai_stream::evaluate_dataset_assertion(&eval_row, r#"{"status":"ok"}"#, 120).0);
    assert!(!wepost::ai_stream::evaluate_dataset_assertion(&eval_row, "not json", 120).0);

    // 2. #232, #233, #237 MCP permission tier, resource templates, inputSchema form parser
    assert!(
        wepost::mcp_server::check_mcp_tool_permission(
            wepost::mcp_server::McpPermissionTier::ReadOnly,
            "execute_request"
        )
        .is_err()
    );
    assert!(
        wepost::mcp_server::check_mcp_tool_permission(
            wepost::mcp_server::McpPermissionTier::ReadOnly,
            "list_requests"
        )
        .is_ok()
    );
    let templates = wepost::mcp_server::mcp_resource_templates();
    assert_eq!(templates["resourceTemplates"].as_array().unwrap().len(), 3);
    let fields = wepost::mcp_server::parse_mcp_input_schema_fields(&serde_json::json!({
        "required": ["url"],
        "properties": {
            "url": {"type": "string", "description": "Target URL"},
            "method": {"type": "string", "enum": ["GET", "POST"]}
        }
    }));
    assert_eq!(fields[0].name, "url");
    assert!(fields[0].required);

    // 3. #256, #257, #258, #260 Postman->Rhai transpile, incremental merge, OpenAPI YAML, contract validation
    let rhai = wepost::importers::transpile_postman_js_to_rhai(
        "pm.environment.set(\"tok\", \"abc\");\npm.response.to.have.status(200);",
    );
    assert!(rhai.contains("setVar(\"tok\", \"abc\")"));
    assert!(rhai.contains("assertStatus(200)"));

    let mut existing = vec![wepost::model::TreeNode::new_request(
        "r1".into(),
        "Old",
        None,
    )];
    existing[0].url = Some("https://api.example.com/v1/users".into());
    existing[0].pre_script = Some("log(\"keep\");".into());
    let mut incoming = wepost::model::TreeNode::new_request("r2".into(), "New", None);
    incoming.url = Some("https://api.example.com/v1/users".into());
    let (upd, add) =
        wepost::importers::merge_imported_requests_incremental(&mut existing, vec![incoming]);
    assert_eq!((upd, add), (1, 0));
    assert_eq!(existing[0].pre_script.as_deref(), Some("log(\"keep\");"));

    let violations = wepost::importers::validate_response_against_schema(
        &serde_json::json!({"id": "wrong_type"}),
        &serde_json::json!({"type": "object", "required": ["id", "name"], "properties": {"id": {"type": "integer"}}}),
    );
    assert_eq!(violations.len(), 2);

    let ws = wepost::model::AppData::default().workspaces.remove(0);
    let yaml_out = wepost::exporters::export_openapi_3_yaml(&ws);
    assert!(yaml_out.contains("openapi:"));

    // 4. #262, #263, #280, #281 Pydantic/Kotlin/Swift/C#, SSE codegen, JSONPath paths, inline char diff
    let py =
        wepost::model_gen::generate_extended_model(r#"{"id":1,"name":"a"}"#, "User", "pydantic")
            .unwrap();
    assert!(py.contains("class User(BaseModel):"));
    let kt = wepost::model_gen::generate_extended_model(r#"{"id":1}"#, "User", "kotlin").unwrap();
    assert!(kt.contains("data class User("));
    assert!(
        wepost::codegen::generate_sse_stream_code("https://a.test/sse", "python")
            .contains("iter_lines")
    );

    let jv = serde_json::json!({"items": [{"id": 1}, {"id": 2}]});
    let jp_res = wepost::jsonpath::eval_jsonpath_with_paths(&jv, "$.items[*].id").unwrap();
    assert_eq!(jp_res.len(), 2);
    let (pre, lmid, rmid, suf) =
        wepost::diff::compute_inline_char_diff("hello world!", "hello rust!");
    assert_eq!(
        (pre.as_str(), lmid.as_str(), rmid.as_str(), suf.as_str()),
        ("hello ", "world", "rust", "!")
    );
}

#[test]
fn wave23_plugins_v2_update_sha256_and_platform_helpers() {
    // 1. #456, #458, #460, #464 Plugin v2 scaffold, validation, NDJSON stream, registry
    let json = wepost::plugins::scaffold_plugin_manifest_json("custom-rpc", "python");
    let manifest: wepost::plugins::PluginManifest = serde_json::from_str(&json).unwrap();
    assert!(wepost::plugins::validate_plugin_manifest(&manifest).is_empty());
    assert_eq!(
        wepost::plugins::parse_plugin_stream_line(
            r#"{"event":"progress","percent":45,"message":"loading"}"#
        ),
        Some(wepost::plugins::PluginStreamEvent::Progress(
            45,
            "loading".into()
        ))
    );
    let reg = wepost::plugins::parse_plugin_registry_json(
        r#"{"schemaVersion":2,"plugins":[{"id":"demo","name":"Demo","version":"1.0.0"}]}"#,
    )
    .unwrap();
    assert_eq!(reg.plugins.len(), 1);

    // 2. #484 Release SHA-256 checksum verification + lookup
    let payload = b"WePost release binary";
    use sha2::Digest;
    let hex_sum = hex::encode(sha2::Sha256::digest(payload));
    assert!(wepost::http_engine::verify_sha256_checksum(
        payload, &hex_sum
    ));
    let sums = format!("{hex_sum}  WePost-3.2.0-macos-arm64.dmg\n");
    assert_eq!(
        wepost::http_engine::lookup_sha256sum(&sums, "WePost-3.2.0-macos-arm64.dmg").as_deref(),
        Some(hex_sum.as_str())
    );

    // 3. #435 Large response disk spool
    let spooled = wepost::http_engine::spool_large_response_to_temp(b"bigdata", "bin").unwrap();
    assert!(spooled.exists());
    let _ = std::fs::remove_file(&spooled);

    // 4. #485 System locale detection
    let sys_loc = wepost::i18n::detect_system_locale();
    assert!(["zh-CN", "zh-TW", "en", "ja", "ru", "ko"].contains(&sys_loc));
}

#[test]
fn wave24_json_tree_filter_and_collapse_depth() {
    let doc = serde_json::json!({
        "user": {
            "id": 100,
            "profile": {
                "nickname": "Miko",
                "city": "Beijing"
            }
        },
        "meta": { "version": 2 }
    });
    let filtered = wepost::json_tree::filter_json_tree(&doc, "beijing").expect("matched");
    assert_eq!(filtered["user"]["profile"]["city"], "Beijing");
    assert!(filtered.get("meta").is_none());

    let collapsed = wepost::json_tree::collect_paths_to_collapse_at_depth(&doc, 2);
    assert!(collapsed.contains("$.user.profile"));
}

#[test]
fn wave25_p2_har_sigv4_grpcweb_socketio_pii_and_quotas() {
    // #022 HAR 1.2 export
    let req = wepost::model::TreeNode::new_request("r1".into(), "Ping", None);
    let resp = wepost::model::HttpResponseData {
        status: 200,
        status_text: "OK".into(),
        duration_ms: 12,
        size_bytes: 2,
        headers: vec![("content-type".into(), "application/json".into())],
        body: "{}".into(),
        formatted_body: "{}".into(),
        content_type: "application/json".into(),
        final_url: "https://example.com/ping".into(),
        timeline: None,
        ai_metrics: None,
        raw_bytes: None,
        cached_pretty_lines: std::sync::Arc::new(Vec::new()),
        cached_raw_lines: std::sync::Arc::new(Vec::new()),
        cached_json: None,
        leak_warnings: Vec::new(),
    };
    let har = wepost::exporters::export_response_as_har_12(&req, &resp);
    assert!(har.contains("\"version\": \"1.2\""));

    // #021, #341, #343, #344
    assert!(wepost::http_engine::format_json_pretty_checked("{\"a\": }").is_err());
    assert_eq!(
        wepost::http_engine::format_bearer_auth_value(Some("Token"), "xyz"),
        "Token xyz"
    );
    let aws_creds = wepost::http_engine::parse_aws_credentials_ini(
        "[default]\naws_access_key_id = AKIA123\naws_secret_access_key = SEC456\n",
        "default",
    );
    assert_eq!(
        aws_creds.get("aws_access_key_id").map(String::as_str),
        Some("AKIA123")
    );
    let presigned = wepost::http_engine::build_aws_sigv4_presigned_url(
        "https://s3.amazonaws.com/bucket/key",
        "AKIA123",
        "SEC456",
        "us-east-1",
        "s3",
        300,
    )
    .unwrap();
    assert!(presigned.contains("X-Amz-Signature="));

    // #042, #043, #048, #049
    let gw = wepost::grpc_engine::encode_grpc_web_text_frame(b"abc");
    assert_eq!(
        wepost::grpc_engine::decode_grpc_web_text_frame(&gw).unwrap()[0],
        b"abc"
    );
    assert_eq!(wepost::realtime::now_hms_millis().len(), 12);
    let (ev, payload) =
        wepost::realtime::parse_socketio_v4_event(r#"42["chat",{"hi":1}]"#).unwrap();
    assert_eq!(ev, "chat");
    assert_eq!(payload["hi"], 1);
    let jar_p = wepost::grpc_engine::resolve_maven_local_jar(
        "com.example:demo-api:1.2.3",
        std::path::Path::new("/m2"),
    )
    .unwrap();
    assert!(jar_p.to_string_lossy().ends_with("demo-api-1.2.3.jar"));

    // #092, #392, #398, #369
    assert!(wepost::script_engine::check_rhai_syntax_with_position("let x = ;").is_err());
    assert!(wepost::security::check_env_write_guard("Prod", "DELETE", &["Prod".into()]).is_err());
    assert!(wepost::security::check_env_write_guard("Prod", "GET", &["Prod".into()]).is_ok());
    let masked = wepost::security::mask_cn_pii("phone=13812345678 id=11010119900101123X");
    assert!(masked.contains("138****5678"));
    assert!(masked.contains("110101********123X"));
    assert_eq!(
        wepost::storage::clamp_cross_platform_filename("a/b:c*d?", 32),
        "a_b_c_d_"
    );
}

#[test]
fn wave26_p2_cron_stats_i18n_geometry_and_command_bus() {
    // #296, #297 Cron explainer & numeric quick stats
    let cron = wepost::toolbox::explain_cron_expression("0 9 * * 1-5").unwrap();
    assert!(cron.contains("时=9"));
    assert!(wepost::toolbox::explain_cron_expression("bad").is_err());
    let st = wepost::toolbox::compute_numeric_stats(&[10.0, 20.0, 30.0, 40.0, 100.0]).unwrap();
    assert_eq!(st.count, 5);
    assert_eq!(st.sum, 200.0);
    assert_eq!(st.min, 10.0);
    assert_eq!(st.max, 100.0);

    // #491, #492, #495 Localized bytes, grouped numbers, engine error localization, window geometry
    assert_eq!(wepost::i18n::format_bytes_localized("en", 512), "512 B");
    assert_eq!(
        wepost::i18n::format_bytes_localized("zh-CN", 512),
        "512 字节"
    );
    assert_eq!(wepost::i18n::format_number_grouped(1_234_567), "1,234,567");
    assert_eq!(
        wepost::i18n::localize_engine_error("en", "TIMEOUT", "15"),
        "Request timed out (15s)"
    );
    let (x, y, w, h) =
        wepost::i18n::clamp_window_geometry(-50.0, -10.0, 400.0, 300.0, 1440.0, 900.0);
    assert_eq!((x, y, w, h), (0.0, 0.0, 760.0, 520.0));

    // #414, #416 CommandAction & SchemaMigrationStep
    assert_eq!(wepost::wepost_core::SCHEMA_MIGRATIONS.len(), 1);
    assert_eq!(
        wepost::wepost_core::CommandAction::SendRequest,
        wepost::wepost_core::CommandAction::SendRequest
    );
}

#[test]
fn wave27_p3_conditional_cache_jwt_fuzzy_baseline_and_roundtrip() {
    // #024 Conditional HTTP cache headers
    let cond = wepost::http_engine::build_conditional_cache_headers(&[
        ("ETag".into(), "\"v1-abc\"".into()),
        (
            "Last-Modified".into(),
            "Mon, 29 Dec 2026 00:00:00 GMT".into(),
        ),
    ]);
    assert_eq!(cond.len(), 2);
    assert_eq!(cond[0], ("If-None-Match".into(), "\"v1-abc\"".into()));

    // #349 HS256 JWT signer
    let jwt = wepost::http_engine::sign_jwt_hs256(
        r#"{"alg":"HS256","typ":"JWT"}"#,
        r#"{"sub":"123","exp":4102444800}"#,
        "super-secret",
    );
    assert_eq!(jwt.split('.').count(), 3);

    // #300 Unified fuzzy scorer
    let (score, pos) = wepost::toolbox::fuzzy_score_and_positions("GetUserOrder", "guo").unwrap();
    assert!(score > 0);
    assert_eq!(pos, vec![0, 3, 7]);
    assert!(wepost::toolbox::fuzzy_score_and_positions("abc", "xyz").is_none());

    // #400 Security Baseline Compliance Report
    let ws = wepost::model::AppData::default().workspaces.remove(0);
    let report = wepost::security::export_security_baseline_report(&ws);
    assert!(report.contains("# WePost 安全基线合规自检报告"));

    // #275 Round-trip contract consistency (export OpenAPI 3 -> import OpenAPI 3)
    let oa = wepost::exporters::export_openapi_3(&ws);
    let (reimported, kind) = wepost::importers::import_postman_or_openapi(&oa).unwrap();
    assert!(kind.starts_with("OpenAPI"));
    assert!(reimported.iter().any(|n| n.is_request()));
}
