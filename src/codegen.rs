use crate::http_engine::{build_curl_command, build_final_url, resolve_template};
use crate::model::{EnvConfig, TreeNode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeLang {
    Curl,
    JavaOkHttp,
    JavaHutool,
    PythonRequests,
    JsFetch,
    GoHttp,
    RustReqwest,
}

impl CodeLang {
    pub const ALL: &'static [CodeLang] = &[
        CodeLang::Curl,
        CodeLang::JavaOkHttp,
        CodeLang::JavaHutool,
        CodeLang::PythonRequests,
        CodeLang::JsFetch,
        CodeLang::GoHttp,
        CodeLang::RustReqwest,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CodeLang::Curl => "cURL",
            CodeLang::JavaOkHttp => "Java · OkHttp",
            CodeLang::JavaHutool => "Java · Hutool",
            CodeLang::PythonRequests => "Python · requests",
            CodeLang::JsFetch => "JS · fetch",
            CodeLang::GoHttp => "Go · net/http",
            CodeLang::RustReqwest => "Rust · reqwest",
        }
    }
}

struct ResolvedRequest {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
    form_data: Vec<(String, String)>,
    content_type: String,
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
    let raw_method = node.method_str().to_uppercase();
    let method = if raw_method == "GQL" {
        "POST".to_string()
    } else if raw_method == "SSE" {
        "GET".to_string()
    } else {
        raw_method.clone()
    };

    let url = build_final_url(node, &vars).unwrap_or_else(|_| resolve_template(node.url_str(), &vars));
    let bt = node.body_type_str();
    let is_form_data = raw_method != "GQL"
        && !matches!(method.as_str(), "GET" | "HEAD")
        && bt == "form-data";

    let mut headers: Vec<(String, String)> = Vec::new();
    let mut has_ct = false;
    let mut has_auth = false;

    for h in &node.headers {
        if !h.enabled || h.key.trim().is_empty() {
            continue;
        }
        let k = resolve_template(&h.key, &vars).trim().to_string();
        if k.is_empty() {
            continue;
        }
        // Omit manual Content-Type for multipart form-data so HTTP clients emit boundary automatically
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
                let encoded = base64_encode(format!("{u}:{p}").as_bytes());
                headers.push(("Authorization".to_string(), format!("Basic {encoded}")));
            }
            "apikey" if auth.api_key_in.as_deref().unwrap_or("header") == "header" => {
                let k = resolve_template(auth.api_key_name.as_deref().unwrap_or(""), &vars);
                let v = resolve_template(auth.api_key_value.as_deref().unwrap_or(""), &vars);
                if !k.is_empty() {
                    headers.push((k, v));
                }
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
        let vars_val: serde_json::Value =
            serde_json::from_str(&vars_resolved).unwrap_or(serde_json::json!({}));
        let payload = serde_json::json!({ "query": query, "variables": vars_val });
        let ct = "application/json".to_string();
        if !has_ct {
            headers.push(("Content-Type".to_string(), ct.clone()));
        }
        (
            Some(serde_json::to_string_pretty(&payload).unwrap_or_default()),
            ct,
        )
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
        if !has_ct {
            headers.push(("Content-Type".to_string(), ct.clone()));
        }
        (Some(pairs.join("&")), ct)
    } else {
        let b = resolve_template(node.body_str(), &vars);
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

    if raw_method == "SSE" && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("accept")) {
        headers.push(("Accept".to_string(), "text/event-stream".to_string()));
    }

    ResolvedRequest {
        method,
        url,
        headers,
        body,
        form_data,
        content_type,
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn escape_double(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

fn escape_single_shell(s: &str) -> String {
    s.replace('\'', "'\\''")
}

pub fn generate_code(node: &TreeNode, env: Option<&EnvConfig>, lang: CodeLang) -> String {
    if lang == CodeLang::Curl && node.method_str().to_uppercase() != "GQL" {
        return build_curl_command(node, env);
    }
    let req = resolve_request(node, env);
    let is_multipart = req.content_type == "multipart/form-data";

    match lang {
        CodeLang::Curl => {
            let mut parts = vec![format!(
                "curl -X {} '{}'",
                req.method,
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
            let mut out = String::from("OkHttpClient client = new OkHttpClient();\n");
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
                out.push_str(&format!("    .method(\"{}\", body)\n", req.method));
            } else if matches!(req.method.as_str(), "POST" | "PUT" | "PATCH") {
                out.push_str(&format!(
                    "    .method(\"{}\", RequestBody.create(\"\", null))\n",
                    req.method
                ));
            } else {
                out.push_str(&format!("    .method(\"{}\", null)\n", req.method));
            }
            for (k, v) in &req.headers {
                out.push_str(&format!(
                    "    .addHeader(\"{}\", \"{}\")\n",
                    escape_double(k),
                    escape_double(v)
                ));
            }
            out.push_str(
                "    .build();\n\nResponse response = client.newCall(request).execute();\nSystem.out.println(response.body().string());",
            );
            out
        }
        CodeLang::JavaHutool => {
            let mut out = match req.method.as_str() {
                "GET" => format!("String result = HttpRequest.get(\"{}\")\n", escape_double(&req.url)),
                "POST" => format!("String result = HttpRequest.post(\"{}\")\n", escape_double(&req.url)),
                "PUT" => format!("String result = HttpRequest.put(\"{}\")\n", escape_double(&req.url)),
                "DELETE" => format!("String result = HttpRequest.delete(\"{}\")\n", escape_double(&req.url)),
                "PATCH" => format!("String result = HttpRequest.patch(\"{}\")\n", escape_double(&req.url)),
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
        CodeLang::PythonRequests => {
            let mut out = String::from("import requests\n\n");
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
                out.push_str("files = {\n");
                for (k, v) in &req.form_data {
                    if let Some(fp) = v.strip_prefix('@') {
                        out.push_str(&format!(
                            "    \"{}\": open(\"{}\", \"rb\"),\n",
                            escape_double(k),
                            escape_double(fp.trim())
                        ));
                    } else {
                        out.push_str(&format!(
                            "    \"{}\": (None, \"{}\"),\n",
                            escape_double(k),
                            escape_double(v)
                        ));
                    }
                }
                out.push_str("}\n");
            } else if let Some(b) = &req.body {
                out.push_str(&format!("payload = \"{}\"\n", escape_double(b)));
            }
            let mut args = vec![format!("\"{}\"", req.method), "url".to_string()];
            if !req.headers.is_empty() {
                args.push("headers=headers".to_string());
            }
            if is_multipart {
                args.push("files=files".to_string());
            } else if req.body.is_some() {
                args.push("data=payload.encode('utf-8')".to_string());
            }
            out.push_str(&format!(
                "\nresponse = requests.request({})\nprint(response.status_code, response.text)",
                args.join(", ")
            ));
            out
        }
        CodeLang::JsFetch => {
            let mut out = String::new();
            if is_multipart {
                out.push_str("const formData = new FormData();\n");
                for (k, v) in &req.form_data {
                    if let Some(fp) = v.strip_prefix('@') {
                        out.push_str(&format!(
                            "// Attach file from {}\nformData.append(\"{}\", new Blob([]), \"{}\");\n",
                            escape_double(fp.trim()),
                            escape_double(k),
                            escape_double(
                                std::path::Path::new(fp.trim())
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("file.bin")
                            )
                        ));
                    } else {
                        out.push_str(&format!(
                            "formData.append(\"{}\", \"{}\");\n",
                            escape_double(k),
                            escape_double(v)
                        ));
                    }
                }
                out.push('\n');
            }
            out.push_str(&format!(
                "const response = await fetch(\"{}\", {{\n",
                escape_double(&req.url)
            ));
            out.push_str(&format!("  method: \"{}\",\n", req.method));
            if !req.headers.is_empty() {
                out.push_str("  headers: {\n");
                for (k, v) in &req.headers {
                    out.push_str(&format!(
                        "    \"{}\": \"{}\",\n",
                        escape_double(k),
                        escape_double(v)
                    ));
                }
                out.push_str("  },\n");
            }
            if is_multipart {
                out.push_str("  body: formData,\n");
            } else if let Some(b) = &req.body {
                out.push_str(&format!("  body: \"{}\",\n", escape_double(b)));
            }
            out.push_str(
                "});\nconst data = await response.text();\nconsole.log(response.status, data);",
            );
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
                            "\tf{idx}, _ := os.Open(\"{p}\")\n\tdefer f{idx}.Close()\n\tpart{idx}, _ := writer.CreateFormFile(\"{}\", filepath.Base(\"{p}\"))\n\t_, _ = io.Copy(part{idx}, f{idx})\n",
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
                    "\treq, _ := http.NewRequest(\"{}\", \"{}\", &buf)\n",
                    req.method,
                    escape_double(&req.url)
                ));
                out.push_str("\treq.Header.Set(\"Content-Type\", writer.FormDataContentType())\n");
            } else if let Some(b) = &req.body {
                out.push_str(&format!(
                    "\tpayload := strings.NewReader(\"{}\")\n",
                    escape_double(b)
                ));
                out.push_str(&format!(
                    "\treq, _ := http.NewRequest(\"{}\", \"{}\", payload)\n",
                    req.method,
                    escape_double(&req.url)
                ));
            } else {
                out.push_str(&format!(
                    "\treq, _ := http.NewRequest(\"{}\", \"{}\", nil)\n",
                    req.method,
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
                            escape_double(k),
                            escape_double(fp.trim())
                        ));
                    } else {
                        out.push_str(&format!(
                            "    .text(\"{}\", \"{}\")\n",
                            escape_double(k),
                            escape_double(v)
                        ));
                    }
                }
                out.push_str(";\n");
            }
            out.push_str(&format!(
                "let res = client\n    .request(reqwest::Method::from_bytes(b\"{}\")?, \"{}\")\n",
                req.method,
                escape_double(&req.url)
            ));
            for (k, v) in &req.headers {
                out.push_str(&format!(
                    "    .header(\"{}\", \"{}\")\n",
                    escape_double(k),
                    escape_double(v)
                ));
            }
            if is_multipart {
                out.push_str("    .multipart(form)\n");
            } else if let Some(b) = &req.body {
                out.push_str(&format!("    .body(\"{}\")\n", escape_double(b)));
            }
            out.push_str(
                "    .send()\n    .await?;\nprintln!(\"{} {}\", res.status(), res.text().await?);",
            );
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{new_id, KVItem};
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
    fn generates_all_seven_languages() {
        let req = sample_req();
        for &lang in CodeLang::ALL {
            let code = generate_code(&req, None, lang);
            assert!(
                code.contains("https://api.example.com/v1/orders"),
                "missing url in {:?}",
                lang
            );
            assert!(
                code.contains("X-Trace-Id"),
                "missing header in {:?}",
                lang
            );
        }
    }

    #[test]
    fn generates_form_data_across_all_seven_languages() {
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
        assert!(generate_code(&req, None, CodeLang::JavaHutool).contains(".form(\"user\", \"alice\")"));
        assert!(generate_code(&req, None, CodeLang::PythonRequests).contains("files=files"));
        assert!(generate_code(&req, None, CodeLang::JsFetch).contains("new FormData()"));
        assert!(generate_code(&req, None, CodeLang::GoHttp).contains("multipart.NewWriter"));
        assert!(generate_code(&req, None, CodeLang::RustReqwest).contains("reqwest::multipart::Form"));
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

        // Python body with backslash & trailing quote must be safely double-quoted
        let mut py_req = sample_req();
        py_req.body = Some("c:\\path\\to\\\"".to_string());
        let py_body = generate_code(&py_req, None, CodeLang::PythonRequests);
        assert!(py_body.contains(r#"payload = "c:\\path\\to\\\"""#));

        // OkHttp empty POST must not pass null
        let mut empty_post = sample_req();
        empty_post.body = None;
        empty_post.body_type = Some("none".into());
        let ok = generate_code(&empty_post, None, CodeLang::JavaOkHttp);
        assert!(ok.contains("RequestBody.create(\"\", null)"));

        // Hutool HEAD/OPTIONS uses HttpRequest.of(url).method(Method.valueOf(...))
        let mut head_req = sample_req();
        head_req.method = Some("OPTIONS".into());
        head_req.body_type = Some("none".into());
        let hutool = generate_code(&head_req, None, CodeLang::JavaHutool);
        assert!(hutool.contains("HttpRequest.of(\"https://api.example.com/v1/orders\").method(Method.valueOf(\"OPTIONS\"))"));

        // GQL cURL escapes single quotes in URL (path/query) and header names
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
    }
}
