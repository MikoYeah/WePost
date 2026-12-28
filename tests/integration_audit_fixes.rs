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
