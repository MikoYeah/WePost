use crate::http_engine::{build_final_url, resolve_template};
use crate::model::{EnvConfig, TreeNode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeLang {
    Curl,
    JavaOkHttp,
    JavaHutool,
    PythonRequests,
    PythonHttpx,
    JsFetch,
    TsFetch,
    GoHttp,
    RustReqwest,
    CSharpHttpClient,
}

impl CodeLang {
    pub const ALL: &'static [CodeLang] = &[
        CodeLang::Curl,
        CodeLang::JavaOkHttp,
        CodeLang::JavaHutool,
        CodeLang::PythonRequests,
        CodeLang::PythonHttpx,
        CodeLang::JsFetch,
        CodeLang::TsFetch,
        CodeLang::GoHttp,
        CodeLang::RustReqwest,
        CodeLang::CSharpHttpClient,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CodeLang::Curl => "cURL",
            CodeLang::JavaOkHttp => "Java · OkHttp",
            CodeLang::JavaHutool => "Java · Hutool",
            CodeLang::PythonRequests => "Python · requests",
            CodeLang::PythonHttpx => "Python · httpx",
            CodeLang::JsFetch => "JS · fetch",
            CodeLang::TsFetch => "TS · fetch",
            CodeLang::GoHttp => "Go · net/http",
            CodeLang::RustReqwest => "Rust · reqwest",
            CodeLang::CSharpHttpClient => "C# · HttpClient",
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct CodegenOptions {
    /// Replace sensitive header/auth values with placeholder or env-var lookups instead of plaintext secrets.
    pub redact_secrets: bool,
    /// Emit language-idiomatic env-var lookups (e.g. `$API_TOKEN`) when redacting secrets.
    pub use_env_vars: bool,
}

/// Generate code with optional secret redaction / environment variable placeholders.
pub fn generate_code_with_options(
    lang: CodeLang,
    node: &TreeNode,
    env: Option<&EnvConfig>,
    opts: CodegenOptions,
) -> String {
    if !opts.redact_secrets {
        return generate_code(node, env, lang);
    }
    let mut safe_node = crate::storage::redact_node_for_export(node);
    if opts.use_env_vars {
        let placeholder = match lang {
            CodeLang::PythonRequests | CodeLang::PythonHttpx => "os.environ['WEPOST_TOKEN']",
            CodeLang::JsFetch | CodeLang::TsFetch => "process.env.WEPOST_TOKEN",
            _ => "$WEPOST_TOKEN",
        };
        for h in &mut safe_node.headers {
            if h.value == "{{REDACTED}}" {
                h.value = placeholder.to_string();
            }
        }
        if let Some(auth) = safe_node.auth.as_mut() {
            if auth.token.as_deref() == Some("{{REDACTED}}") {
                auth.token = Some(placeholder.to_string());
            }
            if auth.api_key_value.as_deref() == Some("{{REDACTED}}") {
                auth.api_key_value = Some(placeholder.to_string());
            }
        }
    }
    generate_code(&safe_node, env, lang)
}

struct ResolvedRequest {
    raw_method: String,
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
    form_data: Vec<(String, String)>,
    content_type: String,
    oauth2_note: Option<String>,
}

fn sanitize_http_method(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if cleaned.is_empty() {
        "GET".to_string()
    } else {
        cleaned.to_ascii_uppercase()
    }
}

fn percent_encode_form(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn resolve_request(node: &TreeNode, env: Option<&EnvConfig>) -> ResolvedRequest {
    let vars = env.map(|e| e.vars.clone()).unwrap_or_default();
    let raw_method = sanitize_http_method(node.method_str());
    let method = if raw_method == "GQL" {
        "POST".to_string()
    } else if raw_method == "SSE" {
        "GET".to_string()
    } else {
        raw_method.clone()
    };

    let url =
        build_final_url(node, &vars).unwrap_or_else(|_| resolve_template(node.url_str(), &vars));
    let bt = node.body_type_str();
    let is_form_data =
        raw_method != "GQL" && !matches!(method.as_str(), "GET" | "HEAD") && bt == "form-data";

    let mut headers: Vec<(String, String)> = Vec::new();
    let mut has_ct = false;
    let mut has_auth = false;
    let mut oauth2_note: Option<String> = None;

    for h in &node.headers {
        if !h.enabled || h.key.trim().is_empty() {
            continue;
        }
        let k = resolve_template(&h.key, &vars).trim().to_string();
        if k.is_empty() {
            continue;
        }
        if is_form_data && k.eq_ignore_ascii_case("content-type") {
            continue;
        }
        let v = resolve_template(&h.value, &vars);
        if k.eq_ignore_ascii_case("content-type") {
            has_ct = true;
        }
        if k.eq_ignore_ascii_case("authorization") {
            has_auth = true;
        }
        headers.push((k, v));
    }

    if let Some(auth) = &node.auth {
        match auth.auth_type.as_str() {
            "bearer" if !has_auth => {
                let tok = resolve_template(auth.token.as_deref().unwrap_or(""), &vars);
                if !tok.is_empty() {
                    headers.push(("Authorization".to_string(), format!("Bearer {tok}")));
                }
            }
            "basic" if !has_auth => {
                let u = resolve_template(auth.username.as_deref().unwrap_or(""), &vars);
                let p = resolve_template(auth.password.as_deref().unwrap_or(""), &vars);
                let encoded = crate::toolbox::base64_encode(format!("{u}:{p}").as_bytes());
                headers.push(("Authorization".to_string(), format!("Basic {encoded}")));
            }
            "apikey" if auth.api_key_in.as_deref().unwrap_or("header") == "header" => {
                let k =
                    resolve_template(auth.api_key_name.as_deref().unwrap_or("X-API-Key"), &vars);
                let v = resolve_template(auth.api_key_value.as_deref().unwrap_or(""), &vars);
                let already = headers
                    .iter()
                    .any(|(hk, _)| hk.eq_ignore_ascii_case(k.trim()));
                if !k.trim().is_empty() && !already {
                    headers.push((k.trim().to_string(), v));
                }
            }
            "oauth2" if !has_auth => {
                let token_url =
                    resolve_template(auth.oauth2_token_url.as_deref().unwrap_or(""), &vars);
                oauth2_note = Some(format!(
                    "OAuth2 token endpoint: {}",
                    if token_url.is_empty() {
                        "<token_url>"
                    } else {
                        &token_url
                    }
                ));
                headers.push((
                    "Authorization".to_string(),
                    "Bearer <OAUTH2_ACCESS_TOKEN>".to_string(),
                ));
            }
            _ => {}
        }
    }

    let mut form_data: Vec<(String, String)> = Vec::new();
    let (body, content_type) = if raw_method == "GQL" {
        let query = resolve_template(node.body_str(), &vars);
        let vars_raw = node
            .plugin_payload
            .as_ref()
            .and_then(|m| m.get("graphql_variables"))
            .and_then(|v| v.as_str())
            .unwrap_or("{}");
        let vars_resolved = resolve_template(vars_raw, &vars);
        let cleaned_vars = crate::toolbox::strip_json_comments(&vars_resolved);
        let payload = if let Ok(vars_val) = serde_json::from_str::<serde_json::Value>(&cleaned_vars)
        {
            serde_json::to_string_pretty(&serde_json::json!({
                "query": query,
                "variables": vars_val
            }))
            .unwrap_or_default()
        } else {
            // Preserve unresolved template variables instead of silently dropping them to `{}`
            format!(
                "{{\"query\":{},\"variables\":{}}}",
                serde_json::to_string(&query).unwrap_or_else(|_| "\"\"".into()),
                if cleaned_vars.trim().is_empty() {
                    "{}"
                } else {
                    cleaned_vars.trim()
                }
            )
        };
        let ct = "application/json".to_string();
        if !has_ct {
            headers.push(("Content-Type".to_string(), ct.clone()));
        }
        (Some(payload), ct)
    } else if bt == "none" || method == "GET" || method == "HEAD" {
        (None, "application/json".to_string())
    } else if bt == "form-data" {
        for p in &node.form_params {
            if p.enabled && !p.key.trim().is_empty() {
                let k = resolve_template(&p.key, &vars).trim().to_string();
                let v = resolve_template(&p.value, &vars);
                if !k.is_empty() {
                    form_data.push((k, v));
                }
            }
        }
        (None, "multipart/form-data".to_string())
    } else if bt == "urlencoded" {
        let pairs: Vec<String> = node
            .form_params
            .iter()
            .filter(|p| p.enabled && !p.key.trim().is_empty())
            .map(|p| {
                let k = resolve_template(&p.key, &vars);
                let v = resolve_template(&p.value, &vars);
                format!(
                    "{}={}",
                    percent_encode_form(k.trim()),
                    percent_encode_form(&v)
                )
            })
            .collect();
        let ct = "application/x-www-form-urlencoded".to_string();
        if pairs.is_empty() {
            (None, ct)
        } else {
            if !has_ct {
                headers.push(("Content-Type".to_string(), ct.clone()));
            }
            (Some(pairs.join("&")), ct)
        }
    } else {
        let raw_b = resolve_template(node.body_str(), &vars);
        let b = if bt == "json" {
            crate::toolbox::strip_json_comments(&raw_b)
        } else {
            raw_b
        };
        let ct = match bt {
            "xml" => "application/xml",
            "text" => "text/plain",
            _ => "application/json",
        }
        .to_string();
        if !b.trim().is_empty() && !has_ct {
            headers.push(("Content-Type".to_string(), ct.clone()));
        }
        (if b.is_empty() { None } else { Some(b) }, ct)
    };

    if raw_method == "SSE"
        && !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("accept"))
    {
        headers.push(("Accept".to_string(), "text/event-stream".to_string()));
    }

    ResolvedRequest {
        raw_method,
        method,
        url,
        headers,
        body,
        form_data,
        content_type,
        oauth2_note,
    }
}

/// Escapes double-quoted string literals safely including all ASCII control chars.
fn escape_double(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7F => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

/// JavaScript/TypeScript safe string escaping (also escapes U+2028/U+2029 line terminators).
fn escape_js_double(s: &str) -> String {
    escape_double(s)
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// Rust-compatible double-quoted escaping (`\u{XXXX}` syntax for control chars).
fn escape_rust_double(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7F => {
                out.push_str(&format!("\\u{{{:04x}}}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn escape_single_shell(s: &str) -> String {
    s.replace('\'', "'\\''").replace(['\0', '\r'], "")
}

pub fn generate_code(node: &TreeNode, env: Option<&EnvConfig>, lang: CodeLang) -> String {
    let req = resolve_request(node, env);

    // Dedicated protocol snippets for WebSocket and gRPC instead of invalid HTTP methods
    if req.raw_method == "WS" {
        let mut out = format!(
            "# WebSocket session via websocat\nwebsocat '{}'",
            escape_single_shell(&req.url)
        );
        for (k, v) in &req.headers {
            out.push_str(&format!(
                " \\\n  -H '{}: {}'",
                escape_single_shell(k),
                escape_single_shell(v)
            ));
        }
        return out;
    }
    if req.raw_method == "GRPC" {
        let svc = node
            .plugin_payload
            .as_ref()
            .and_then(|m| m.get("grpc_service"))
            .and_then(|v| v.as_str())
            .unwrap_or("package.Service");
        let mth = node
            .plugin_payload
            .as_ref()
            .and_then(|m| m.get("grpc_method"))
            .and_then(|v| v.as_str())
            .unwrap_or("Method");
        let body = req.body.as_deref().unwrap_or("{}");
        let mut out = format!(
            "# gRPC call via grpcurl\ngrpcurl -d '{}'",
            escape_single_shell(body)
        );
        for (k, v) in &req.headers {
            out.push_str(&format!(
                " \\\n  -H '{}: {}'",
                escape_single_shell(k),
                escape_single_shell(v)
            ));
        }
        out.push_str(&format!(
            " \\\n  '{}' '{}/{}'",
            escape_single_shell(&req.url),
            escape_single_shell(svc),
            escape_single_shell(mth)
        ));
        return out;
    }

    let is_multipart = req.content_type == "multipart/form-data";
    let method_esc = escape_double(&req.method);
    let mut prefix_note = String::new();
    if let Some(note) = &req.oauth2_note {
        let comment = match lang {
            CodeLang::Curl | CodeLang::PythonRequests | CodeLang::PythonHttpx => {
                format!("# {note}\n")
            }
            _ => format!("// {note}\n"),
        };
        prefix_note.push_str(&comment);
    }

    let body_code = match lang {
        CodeLang::Curl => {
            let mut parts = vec![format!(
                "curl -X '{}' '{}'",
                escape_single_shell(&req.method),
                escape_single_shell(&req.url)
            )];
            for (k, v) in &req.headers {
                parts.push(format!(
                    "  -H '{}: {}'",
                    escape_single_shell(k),
                    escape_single_shell(v)
                ));
            }
            if is_multipart {
                for (k, v) in &req.form_data {
                    parts.push(format!(
                        "  -F '{}={}'",
                        escape_single_shell(k),
                        escape_single_shell(v)
                    ));
                }
            } else if let Some(b) = &req.body {
                parts.push(format!("  -d '{}'", escape_single_shell(b)));
            }
            parts.join(" \\\n")
        }
        CodeLang::JavaOkHttp => {
            let mut out =
                String::from("// Requires OkHttp 4.x\nOkHttpClient client = new OkHttpClient();\n");
            let has_body_var = if is_multipart {
                out.push_str(
                    "MultipartBody.Builder formBuilder = new MultipartBody.Builder()\n    .setType(MultipartBody.FORM);\n",
                );
                for (k, v) in &req.form_data {
                    if let Some(fp) = v.strip_prefix('@') {
                        let p = fp.trim();
                        let fname = std::path::Path::new(p)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("file.bin");
                        out.push_str(&format!(
                            "formBuilder.addFormDataPart(\"{}\", \"{}\", RequestBody.create(new File(\"{}\"), MediaType.parse(\"application/octet-stream\")));\n",
                            escape_double(k),
                            escape_double(fname),
                            escape_double(p)
                        ));
                    } else {
                        out.push_str(&format!(
                            "formBuilder.addFormDataPart(\"{}\", \"{}\");\n",
                            escape_double(k),
                            escape_double(v)
                        ));
                    }
                }
                out.push_str("RequestBody body = formBuilder.build();\n");
                true
            } else if let Some(b) = &req.body {
                out.push_str(&format!(
                    "MediaType mediaType = MediaType.parse(\"{}\");\n",
                    escape_double(&req.content_type)
                ));
                out.push_str(&format!(
                    "RequestBody body = RequestBody.create(\"{}\", mediaType);\n",
                    escape_double(b)
                ));
                true
            } else {
                false
            };

            out.push_str(&format!(
                "Request request = new Request.Builder()\n    .url(\"{}\")\n",
                escape_double(&req.url)
            ));
            if has_body_var {
                out.push_str(&format!("    .method(\"{method_esc}\", body)\n"));
            } else if matches!(req.method.as_str(), "POST" | "PUT" | "PATCH") {
                out.push_str(&format!(
                    "    .method(\"{method_esc}\", RequestBody.create(\"\", null))\n"
                ));
            } else {
                out.push_str(&format!("    .method(\"{method_esc}\", null)\n"));
            }
            for (k, v) in &req.headers {
                out.push_str(&format!(
                    "    .addHeader(\"{}\", \"{}\")\n",
                    escape_double(k),
                    escape_double(v)
                ));
            }
            out.push_str(
                "    .build();\n\ntry (Response response = client.newCall(request).execute()) {\n    String text = response.body() != null ? response.body().string() : \"\";\n    System.out.println(response.code() + \" \" + text);\n}",
            );
            out
        }
        CodeLang::JavaHutool => {
            let mut out = match req.method.as_str() {
                "GET" => format!(
                    "String result = HttpRequest.get(\"{}\")\n",
                    escape_double(&req.url)
                ),
                "POST" => format!(
                    "String result = HttpRequest.post(\"{}\")\n",
                    escape_double(&req.url)
                ),
                "PUT" => format!(
                    "String result = HttpRequest.put(\"{}\")\n",
                    escape_double(&req.url)
                ),
                "DELETE" => format!(
                    "String result = HttpRequest.delete(\"{}\")\n",
                    escape_double(&req.url)
                ),
                "PATCH" => format!(
                    "String result = HttpRequest.patch(\"{}\")\n",
                    escape_double(&req.url)
                ),
                other => format!(
                    "String result = HttpRequest.of(\"{}\").method(Method.valueOf(\"{}\"))\n",
                    escape_double(&req.url),
                    escape_double(other)
                ),
            };
            for (k, v) in &req.headers {
                out.push_str(&format!(
                    "    .header(\"{}\", \"{}\")\n",
                    escape_double(k),
                    escape_double(v)
                ));
            }
            if is_multipart {
                for (k, v) in &req.form_data {
                    if let Some(fp) = v.strip_prefix('@') {
                        out.push_str(&format!(
                            "    .form(\"{}\", new File(\"{}\"))\n",
                            escape_double(k),
                            escape_double(fp.trim())
                        ));
                    } else {
                        out.push_str(&format!(
                            "    .form(\"{}\", \"{}\")\n",
                            escape_double(k),
                            escape_double(v)
                        ));
                    }
                }
            } else if let Some(b) = &req.body {
                out.push_str(&format!("    .body(\"{}\")\n", escape_double(b)));
            }
            out.push_str(
                "    .timeout(20000)\n    .execute()\n    .body();\nSystem.out.println(result);",
            );
            out
        }
        CodeLang::PythonRequests | CodeLang::PythonHttpx => {
            let lib = if lang == CodeLang::PythonHttpx {
                "httpx"
            } else {
                "requests"
            };
            let has_files = is_multipart && req.form_data.iter().any(|(_, v)| v.starts_with('@'));
            let mut out = String::new();
            if has_files {
                out.push_str("from contextlib import ExitStack\n");
            }
            out.push_str(&format!("import {lib}\n\n"));
            out.push_str(&format!("url = \"{}\"\n", escape_double(&req.url)));
            if !req.headers.is_empty() {
                out.push_str("headers = {\n");
                for (k, v) in &req.headers {
                    out.push_str(&format!(
                        "    \"{}\": \"{}\",\n",
                        escape_double(k),
                        escape_double(v)
                    ));
                }
                out.push_str("}\n");
            }
            if is_multipart {
                if has_files {
                    out.push_str("\nwith ExitStack() as stack:\n    files = [\n");
                    for (k, v) in &req.form_data {
                        if let Some(fp) = v.strip_prefix('@') {
                            out.push_str(&format!(
                                "        (\"{}\", stack.enter_context(open(\"{}\", \"rb\"))),\n",
                                escape_double(k),
                                escape_double(fp.trim())
                            ));
                        } else {
                            out.push_str(&format!(
                                "        (\"{}\", (None, \"{}\")),\n",
                                escape_double(k),
                                escape_double(v)
                            ));
                        }
                    }
                    out.push_str("    ]\n");
                    let mut args = vec![format!("\"{method_esc}\""), "url".to_string()];
                    if !req.headers.is_empty() {
                        args.push("headers=headers".to_string());
                    }
                    args.push("files=files".to_string());
                    out.push_str(&format!(
                        "    response = {lib}.request({})\n    print(response.status_code, response.text)",
                        args.join(", ")
                    ));
                } else {
                    out.push_str("files = [\n");
                    for (k, v) in &req.form_data {
                        out.push_str(&format!(
                            "    (\"{}\", (None, \"{}\")),\n",
                            escape_double(k),
                            escape_double(v)
                        ));
                    }
                    out.push_str("]\n");
                    let mut args = vec![format!("\"{method_esc}\""), "url".to_string()];
                    if !req.headers.is_empty() {
                        args.push("headers=headers".to_string());
                    }
                    args.push("files=files".to_string());
                    out.push_str(&format!(
                        "\nresponse = {lib}.request({})\nprint(response.status_code, response.text)",
                        args.join(", ")
                    ));
                }
            } else {
                if let Some(b) = &req.body {
                    out.push_str(&format!("payload = \"{}\"\n", escape_double(b)));
                }
                let mut args = vec![format!("\"{method_esc}\""), "url".to_string()];
                if !req.headers.is_empty() {
                    args.push("headers=headers".to_string());
                }
                if req.body.is_some() {
                    let body_arg = if lang == CodeLang::PythonHttpx {
                        "content=payload.encode('utf-8')"
                    } else {
                        "data=payload.encode('utf-8')"
                    };
                    args.push(body_arg.to_string());
                }
                out.push_str(&format!(
                    "\nresponse = {lib}.request({})\nprint(response.status_code, response.text)",
                    args.join(", ")
                ));
            }
            out
        }
        CodeLang::JsFetch | CodeLang::TsFetch => {
            let is_ts = lang == CodeLang::TsFetch;
            let mut out = String::new();
            if is_multipart {
                out.push_str("const formData = new FormData();\n");
                for (k, v) in &req.form_data {
                    if let Some(fp) = v.strip_prefix('@') {
                        out.push_str(&format!(
                            "// Node 20+: const file = await fs.openAsBlob(\"{}\");\nformData.append(\"{}\", new Blob([]), \"{}\");\n",
                            escape_js_double(fp.trim()),
                            escape_js_double(k),
                            escape_js_double(
                                std::path::Path::new(fp.trim())
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("file.bin")
                            )
                        ));
                    } else {
                        out.push_str(&format!(
                            "formData.append(\"{}\", \"{}\");\n",
                            escape_js_double(k),
                            escape_js_double(v)
                        ));
                    }
                }
                out.push('\n');
            }
            if !req.headers.is_empty() {
                out.push_str("const headers = new Headers();\n");
                for (k, v) in &req.headers {
                    out.push_str(&format!(
                        "headers.append(\"{}\", \"{}\");\n",
                        escape_js_double(k),
                        escape_js_double(v)
                    ));
                }
                out.push('\n');
            }
            let init_sig = if is_ts { ": RequestInit" } else { "" };
            out.push_str(&format!("const init{init_sig} = {{\n"));
            out.push_str(&format!(
                "  method: \"{}\",\n",
                escape_js_double(&req.method)
            ));
            if !req.headers.is_empty() {
                out.push_str("  headers,\n");
            }
            if is_multipart {
                out.push_str("  body: formData,\n");
            } else if let Some(b) = &req.body {
                out.push_str(&format!("  body: \"{}\",\n", escape_js_double(b)));
            }
            out.push_str(&format!(
                "}};\n\nconst response = await fetch(\"{}\", init);\nconst data = await response.text();\nconsole.log(response.status, data);",
                escape_js_double(&req.url)
            ));
            out
        }
        CodeLang::GoHttp => {
            let has_file = is_multipart && req.form_data.iter().any(|(_, v)| v.starts_with('@'));
            let mut out = String::from("package main\n\nimport (\n");
            if is_multipart {
                out.push_str("\t\"bytes\"\n");
            }
            out.push_str("\t\"fmt\"\n\t\"io\"\n");
            if is_multipart {
                out.push_str("\t\"mime/multipart\"\n");
            }
            out.push_str("\t\"net/http\"\n");
            if has_file {
                out.push_str("\t\"os\"\n\t\"path/filepath\"\n");
            }
            if !is_multipart && req.body.is_some() {
                out.push_str("\t\"strings\"\n");
            }
            out.push_str(")\n\nfunc main() {\n");
            if is_multipart {
                out.push_str("\tvar buf bytes.Buffer\n\twriter := multipart.NewWriter(&buf)\n");
                for (idx, (k, v)) in req.form_data.iter().enumerate() {
                    if let Some(fp) = v.strip_prefix('@') {
                        let p = escape_double(fp.trim());
                        out.push_str(&format!(
                            "\tf{idx}, err := os.Open(\"{p}\")\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n\tdefer f{idx}.Close()\n\tpart{idx}, err := writer.CreateFormFile(\"{}\", filepath.Base(\"{p}\"))\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n\t_, _ = io.Copy(part{idx}, f{idx})\n",
                            escape_double(k)
                        ));
                    } else {
                        out.push_str(&format!(
                            "\t_ = writer.WriteField(\"{}\", \"{}\")\n",
                            escape_double(k),
                            escape_double(v)
                        ));
                    }
                }
                out.push_str("\t_ = writer.Close()\n");
                out.push_str(&format!(
                    "\treq, err := http.NewRequest(\"{method_esc}\", \"{}\", &buf)\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n",
                    escape_double(&req.url)
                ));
                out.push_str("\treq.Header.Set(\"Content-Type\", writer.FormDataContentType())\n");
            } else if let Some(b) = &req.body {
                out.push_str(&format!(
                    "\tpayload := strings.NewReader(\"{}\")\n",
                    escape_double(b)
                ));
                out.push_str(&format!(
                    "\treq, err := http.NewRequest(\"{method_esc}\", \"{}\", payload)\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n",
                    escape_double(&req.url)
                ));
            } else {
                out.push_str(&format!(
                    "\treq, err := http.NewRequest(\"{method_esc}\", \"{}\", nil)\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n",
                    escape_double(&req.url)
                ));
            }
            for (k, v) in &req.headers {
                out.push_str(&format!(
                    "\treq.Header.Add(\"{}\", \"{}\")\n",
                    escape_double(k),
                    escape_double(v)
                ));
            }
            out.push_str(
                "\tres, err := http.DefaultClient.Do(req)\n\tif err != nil {\n\t\tpanic(err)\n\t}\n\tdefer res.Body.Close()\n\tbody, _ := io.ReadAll(res.Body)\n\tfmt.Println(res.Status, string(body))\n}",
            );
            out
        }
        CodeLang::RustReqwest => {
            let mut out = String::from("let client = reqwest::Client::new();\n");
            if is_multipart {
                out.push_str("let form = reqwest::multipart::Form::new()\n");
                for (k, v) in &req.form_data {
                    if let Some(fp) = v.strip_prefix('@') {
                        out.push_str(&format!(
                            "    .file(\"{}\", \"{}\").await?\n",
                            escape_rust_double(k),
                            escape_rust_double(fp.trim())
                        ));
                    } else {
                        out.push_str(&format!(
                            "    .text(\"{}\", \"{}\")\n",
                            escape_rust_double(k),
                            escape_rust_double(v)
                        ));
                    }
                }
                out.push_str(";\n");
            }
            out.push_str(&format!(
                "let res = client\n    .request(reqwest::Method::from_bytes(\"{}\".as_bytes())?, \"{}\")\n",
                escape_rust_double(&req.method),
                escape_rust_double(&req.url)
            ));
            for (k, v) in &req.headers {
                out.push_str(&format!(
                    "    .header(\"{}\", \"{}\")\n",
                    escape_rust_double(k),
                    escape_rust_double(v)
                ));
            }
            if is_multipart {
                out.push_str("    .multipart(form)\n");
            } else if let Some(b) = &req.body {
                out.push_str(&format!("    .body(\"{}\")\n", escape_rust_double(b)));
            }
            out.push_str(
                "    .send()\n    .await?;\nprintln!(\"{} {}\", res.status(), res.text().await?);",
            );
            out
        }
        CodeLang::CSharpHttpClient => {
            let mut out = String::from(
                "using System.Net.Http;\nusing System.Text;\n\nusing var client = new HttpClient();\n",
            );
            out.push_str(&format!(
                "using var request = new HttpRequestMessage(new HttpMethod(\"{method_esc}\"), \"{}\");\n",
                escape_double(&req.url)
            ));
            for (k, v) in &req.headers {
                if k.eq_ignore_ascii_case("content-type") {
                    continue;
                }
                out.push_str(&format!(
                    "request.Headers.TryAddWithoutValidation(\"{}\", \"{}\");\n",
                    escape_double(k),
                    escape_double(v)
                ));
            }
            if let Some(b) = &req.body {
                out.push_str(&format!(
                    "request.Content = new StringContent(\"{}\", Encoding.UTF8, \"{}\");\n",
                    escape_double(b),
                    escape_double(&req.content_type)
                ));
            }
            out.push_str(
                "using var response = await client.SendAsync(request);\nConsole.WriteLine($\"{(int)response.StatusCode} {await response.Content.ReadAsStringAsync()}\");",
            );
            out
        }
    };
    format!("{prefix_note}{body_code}")
}

/// Generate streaming SSE client code for JS (`ReadableStream`), Python (`iter_lines`), or Go (`bufio.Scanner`) (#263).
pub fn generate_sse_stream_code(url: &str, lang: &str) -> String {
    match lang.to_ascii_lowercase().as_str() {
        "python" => format!(
            "import requests\nwith requests.get(\"{url}\", headers={{\"Accept\": \"text/event-stream\"}}, stream=True) as r:\n    for line in r.iter_lines(decode_unicode=True):\n        if line:\n            print(line)\n"
        ),
        "go" => format!(
            "req, _ := http.NewRequest(\"GET\", \"{url}\", nil)\nreq.Header.Set(\"Accept\", \"text/event-stream\")\nresp, _ := http.DefaultClient.Do(req)\nscanner := bufio.NewScanner(resp.Body)\nfor scanner.Scan() {{ fmt.Println(scanner.Text()) }}\n"
        ),
        _ => format!(
            "const res = await fetch(\"{url}\", {{ headers: {{ Accept: \"text/event-stream\" }} }});\nconst reader = res.body.getReader();\nconst decoder = new TextDecoder();\nwhile (true) {{\n  const {{ done, value }} = await reader.read();\n  if (done) break;\n  console.log(decoder.decode(value, {{ stream: true }}));\n}}\n"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{KVItem, new_id};
    use std::collections::HashMap;

    fn sample_req() -> TreeNode {
        TreeNode {
            id: new_id(),
            name: "Create Order".to_string(),
            node_type: "request".to_string(),
            parent_id: None,
            method: Some("POST".to_string()),
            url: Some("https://api.example.com/v1/orders".to_string()),
            headers: vec![KVItem {
                id: new_id(),
                key: "X-Trace-Id".to_string(),
                value: "abc-123".to_string(),
                enabled: true,
                description: None,
            }],
            params: vec![],
            body: Some("{\"amount\":100}".to_string()),
            body_type: Some("json".to_string()),
            form_params: vec![],
            auth: None,
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            saved_example: None,
            response_notes: HashMap::new(),
            is_draft: None,
        }
    }

    #[test]
    fn generates_all_languages() {
        let req = sample_req();
        for &lang in CodeLang::ALL {
            let code = generate_code(&req, None, lang);
            assert!(
                code.contains("https://api.example.com/v1/orders"),
                "missing url in {:?}",
                lang
            );
            assert!(code.contains("X-Trace-Id"), "missing header in {:?}", lang);
        }
    }

    #[test]
    fn generates_form_data_across_languages() {
        let mut req = sample_req();
        req.body = None;
        req.body_type = Some("form-data".to_string());
        req.form_params = vec![
            KVItem {
                id: new_id(),
                key: "user".to_string(),
                value: "alice".to_string(),
                enabled: true,
                description: None,
            },
            KVItem {
                id: new_id(),
                key: "avatar".to_string(),
                value: "@/tmp/pic.png".to_string(),
                enabled: true,
                description: None,
            },
        ];
        assert!(generate_code(&req, None, CodeLang::Curl).contains("-F 'avatar=@/tmp/pic.png'"));
        assert!(generate_code(&req, None, CodeLang::JavaOkHttp).contains("MultipartBody.Builder"));
        assert!(
            generate_code(&req, None, CodeLang::JavaHutool).contains(".form(\"user\", \"alice\")")
        );
        assert!(generate_code(&req, None, CodeLang::PythonRequests).contains("ExitStack"));
        assert!(generate_code(&req, None, CodeLang::JsFetch).contains("new FormData()"));
        assert!(generate_code(&req, None, CodeLang::GoHttp).contains("if err != nil"));
        assert!(
            generate_code(&req, None, CodeLang::RustReqwest).contains("reqwest::multipart::Form")
        );
    }

    #[test]
    fn sanitizes_injected_http_method_and_control_chars() {
        let mut req = sample_req();
        req.method = Some("POST; rm -rf /".into());
        let curl = generate_code(&req, None, CodeLang::Curl);
        assert!(!curl.contains("rm -rf"));
        assert!(curl.contains("curl -X 'POSTRM-RF'"));

        req.method = Some("POST".into());
        req.body = Some("a\x00b\u{2028}c".into());
        let js = generate_code(&req, None, CodeLang::JsFetch);
        assert!(js.contains("\\u0000"));
        assert!(js.contains("\\u2028"));
    }

    #[test]
    fn resolves_header_key_templates_percent_encodes_urlencoded_and_fixes_edge_cases() {
        let mut vars = HashMap::new();
        vars.insert("hdrKey".to_string(), "X-Custom-Key".to_string());
        let env = EnvConfig {
            id: "e1".into(),
            name: "E".into(),
            vars,
        };

        let mut req = sample_req();
        req.headers = vec![KVItem {
            id: new_id(),
            key: "{{hdrKey}}".into(),
            value: "val".into(),
            enabled: true,
            description: None,
        }];
        req.body_type = Some("urlencoded".into());
        req.form_params = vec![KVItem {
            id: new_id(),
            key: "a&b".into(),
            value: "hello world=1".into(),
            enabled: true,
            description: None,
        }];
        let py = generate_code(&req, Some(&env), CodeLang::PythonRequests);
        assert!(py.contains("\"X-Custom-Key\": \"val\""));
        assert!(py.contains("a%26b=hello+world%3D1"));

        let mut py_req = sample_req();
        py_req.body = Some("c:\\path\\to\\\"".to_string());
        let py_body = generate_code(&py_req, None, CodeLang::PythonRequests);
        assert!(py_body.contains(r#"payload = "c:\\path\\to\\\"""#));

        let mut empty_post = sample_req();
        empty_post.body = None;
        empty_post.body_type = Some("none".into());
        let ok = generate_code(&empty_post, None, CodeLang::JavaOkHttp);
        assert!(ok.contains("RequestBody.create(\"\", null)"));
        assert!(ok.contains("try (Response response"));

        let mut head_req = sample_req();
        head_req.method = Some("OPTIONS".into());
        head_req.body_type = Some("none".into());
        let hutool = generate_code(&head_req, None, CodeLang::JavaHutool);
        assert!(hutool.contains("HttpRequest.of(\"https://api.example.com/v1/orders\").method(Method.valueOf(\"OPTIONS\"))"));

        let mut gql = sample_req();
        gql.method = Some("GQL".into());
        gql.url = Some("https://api.example.com/gql/it's".into());
        gql.headers = vec![KVItem {
            id: new_id(),
            key: "X-O'Neil".into(),
            value: "v'1".into(),
            enabled: true,
            description: None,
        }];
        let gql_curl = generate_code(&gql, None, CodeLang::Curl);
        assert!(gql_curl.contains("it'\\''s") || gql_curl.contains("it%27s"));
        assert!(gql_curl.contains("X-O'\\''Neil"));

        // SSE unified across cURL and JS
        let mut sse = sample_req();
        sse.method = Some("SSE".into());
        let sse_curl = generate_code(&sse, None, CodeLang::Curl);
        assert!(sse_curl.contains("curl -X 'GET'"));
        assert!(sse_curl.contains("Accept: text/event-stream"));
    }
}
