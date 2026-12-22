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
    content_type: String,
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

    let url = build_final_url(node, &vars).unwrap_or_else(|_| node.url_str().to_string());
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut has_ct = false;
    let mut has_auth = false;

    for h in &node.headers {
        if !h.enabled || h.key.trim().is_empty() {
            continue;
        }
        let k = h.key.trim().to_string();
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
            "apikey" => {
                if auth.api_key_in.as_deref().unwrap_or("header") == "header" {
                    let k = resolve_template(auth.api_key_name.as_deref().unwrap_or(""), &vars);
                    let v = resolve_template(auth.api_key_value.as_deref().unwrap_or(""), &vars);
                    if !k.is_empty() {
                        headers.push((k, v));
                    }
                }
            }
            _ => {}
        }
    }

    let bt = node.body_type_str();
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
        (Some(serde_json::to_string_pretty(&payload).unwrap_or_default()), ct)
    } else if bt == "none" || method == "GET" || method == "HEAD" {
        (None, "application/json".to_string())
    } else if bt == "urlencoded" {
        let pairs: Vec<String> = node
            .form_params
            .iter()
            .filter(|p| p.enabled && !p.key.trim().is_empty())
            .map(|p| {
                format!(
                    "{}={}",
                    p.key.trim(),
                    resolve_template(&p.value, &vars)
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
        content_type,
    }
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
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

pub fn generate_code(node: &TreeNode, env: Option<&EnvConfig>, lang: CodeLang) -> String {
    if lang == CodeLang::Curl && node.method_str().to_uppercase() != "GQL" {
        return build_curl_command(node, env);
    }
    let req = resolve_request(node, env);
    match lang {
        CodeLang::Curl => {
            let mut parts = vec![format!("curl -X {} '{}'", req.method, req.url)];
            for (k, v) in &req.headers {
                parts.push(format!("  -H '{}: {}'", k, v.replace('\'', "'\\''")));
            }
            if let Some(b) = &req.body {
                parts.push(format!("  -d '{}'", b.replace('\'', "'\\''")));
            }
            parts.join(" \\\n")
        }
        CodeLang::JavaOkHttp => {
            let mut out = String::from(
                "OkHttpClient client = new OkHttpClient();\n",
            );
            if let Some(b) = &req.body {
                out.push_str(&format!(
                    "MediaType mediaType = MediaType.parse(\"{}\");\n",
                    escape_double(&req.content_type)
                ));
                out.push_str(&format!(
                    "RequestBody body = RequestBody.create(\"{}\", mediaType);\n",
                    escape_double(b)
                ));
            }
            out.push_str(&format!(
                "Request request = new Request.Builder()\n    .url(\"{}\")\n",
                escape_double(&req.url)
            ));
            if req.body.is_some() {
                out.push_str(&format!(
                    "    .method(\"{}\", body)\n",
                    req.method
                ));
            } else {
                out.push_str(&format!(
                    "    .method(\"{}\", null)\n",
                    req.method
                ));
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
            let method_fn = match req.method.as_str() {
                "POST" => "HttpRequest.post",
                "PUT" => "HttpRequest.put",
                "DELETE" => "HttpRequest.delete",
                "PATCH" => "HttpRequest.patch",
                _ => "HttpRequest.get",
            };
            let mut out = format!(
                "String result = {method_fn}(\"{}\")\n",
                escape_double(&req.url)
            );
            for (k, v) in &req.headers {
                out.push_str(&format!(
                    "    .header(\"{}\", \"{}\")\n",
                    escape_double(k),
                    escape_double(v)
                ));
            }
            if let Some(b) = &req.body {
                out.push_str(&format!("    .body(\"{}\")\n", escape_double(b)));
            }
            out.push_str("    .timeout(20000)\n    .execute()\n    .body();\nSystem.out.println(result);");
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
            if let Some(b) = &req.body {
                out.push_str(&format!("payload = \"\"\"{}\"\"\"\n", b.replace("\"\"\"", "\\\"\\\"\\\"")));
            }
            let mut args = vec![format!("\"{}\"", req.method), "url".to_string()];
            if !req.headers.is_empty() {
                args.push("headers=headers".to_string());
            }
            if req.body.is_some() {
                args.push("data=payload.encode('utf-8')".to_string());
            }
            out.push_str(&format!(
                "\nresponse = requests.request({})\nprint(response.status_code, response.text)",
                args.join(", ")
            ));
            out
        }
        CodeLang::JsFetch => {
            let mut out = format!("const response = await fetch(\"{}\", {{\n", escape_double(&req.url));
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
            if let Some(b) = &req.body {
                out.push_str(&format!("  body: \"{}\",\n", escape_double(b)));
            }
            out.push_str("});\nconst data = await response.text();\nconsole.log(response.status, data);");
            out
        }
        CodeLang::GoHttp => {
            let mut out = String::from(
                "package main\n\nimport (\n\t\"fmt\"\n\t\"io\"\n\t\"net/http\"\n",
            );
            if req.body.is_some() {
                out.push_str("\t\"strings\"\n");
            }
            out.push_str(")\n\nfunc main() {\n");
            if let Some(b) = &req.body {
                out.push_str(&format!("\tpayload := strings.NewReader(\"{}\")\n", escape_double(b)));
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
            if let Some(b) = &req.body {
                out.push_str(&format!("    .body(\"{}\")\n", escape_double(b)));
            }
            out.push_str("    .send()\n    .await?;\nprintln!(\"{} {}\", res.status(), res.text().await?);");
            out
        }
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
}
