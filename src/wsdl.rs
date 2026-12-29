use crate::model::{KVItem, TreeNode, new_id};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct WsdlOperation {
    pub name: String,
    pub soap_action: String,
}

#[derive(Debug, Clone)]
pub struct ParsedWsdl {
    pub service_name: String,
    pub target_namespace: String,
    pub endpoint_url: String,
    pub is_soap12: bool,
    pub operations: Vec<WsdlOperation>,
}

/// Remove `<!-- ... -->` XML comments so commented-out operations/bindings are never parsed.
fn strip_xml_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// Extract an XML attribute value, requiring whitespace immediately before `attr_name`
/// so substrings like `namespace="..."` never match `name="..."`.
fn extract_attr(tag: &str, attr_name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let name_bytes = attr_name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Must be preceded by ASCII whitespace
        if bytes[i].is_ascii_whitespace() {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if tag[i..].starts_with(attr_name) {
                let mut j = i + name_bytes.len();
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'=' {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                        let quote = bytes[j] as char;
                        let rest = &tag[j + 1..];
                        if let Some(end) = rest.find(quote) {
                            return Some(rest[..end].to_string());
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn tag_local_name(tag: &str) -> &str {
    let inner = tag
        .trim_start_matches('<')
        .trim_start_matches('/')
        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .next()
        .unwrap_or("");
    inner.rsplit(':').next().unwrap_or(inner)
}

/// Parse a WSDL 1.1 / 2.0 XML document into service metadata and SOAP operations.
pub fn parse_wsdl_xml(xml: &str, source_url: &str) -> Result<ParsedWsdl, String> {
    let cleaned = strip_xml_comments(xml);
    let is_soap12 = cleaned.contains("schemas.xmlsoap.org/wsdl/soap12/")
        || cleaned.contains("www.w3.org/2003/05/soap-envelope");

    let mut target_ns = String::new();
    let mut service_name = "SOAP Service".to_string();
    let mut endpoint_url = source_url
        .split('?')
        .next()
        .unwrap_or(source_url)
        .to_string();
    let mut operations: Vec<WsdlOperation> = Vec::new();
    let mut op_index: HashMap<String, usize> = HashMap::new();
    let mut current_op_name: Option<String> = None;

    // Scan XML tags cleanly
    let mut pos = 0;
    while let Some(rel_start) = cleaned[pos..].find('<') {
        let start = pos + rel_start;
        let Some(rel_end) = cleaned[start..].find('>') else {
            break;
        };
        let tag = &cleaned[start..start + rel_end + 1];
        pos = start + rel_end + 1;

        if tag.starts_with("<?") || tag.starts_with("<!") {
            continue;
        }
        let is_closing = tag.starts_with("</");
        let is_self_closing = tag.ends_with("/>");
        let local = tag_local_name(tag);

        if is_closing {
            if local == "operation" {
                current_op_name = None;
            }
            continue;
        }

        if (local == "definitions" || local == "description") && target_ns.is_empty() {
            if let Some(ns) = extract_attr(tag, "targetNamespace") {
                target_ns = ns;
            }
            if let Some(n) = extract_attr(tag, "name") {
                service_name = n;
            }
        } else if local == "service" && service_name == "SOAP Service" {
            if let Some(n) = extract_attr(tag, "name") {
                service_name = n;
            }
        } else if local == "address" {
            if let Some(loc) = extract_attr(tag, "location")
                && (loc.starts_with("http://") || loc.starts_with("https://"))
            {
                endpoint_url = loc;
            }
        } else if local == "operation" {
            let soap_action_attr = extract_attr(tag, "soapAction");
            if let Some(name) = extract_attr(tag, "name")
                && !name.is_empty()
            {
                if let Some(&idx) = op_index.get(&name) {
                    if let Some(sa) = soap_action_attr {
                        operations[idx].soap_action = sa;
                    }
                } else {
                    let default_sa = soap_action_attr.unwrap_or_else(|| {
                        if target_ns.is_empty() {
                            name.clone()
                        } else {
                            format!("{}/{}", target_ns.trim_end_matches('/'), name)
                        }
                    });
                    op_index.insert(name.clone(), operations.len());
                    operations.push(WsdlOperation {
                        name: name.clone(),
                        soap_action: default_sa,
                    });
                }
                if !is_self_closing {
                    current_op_name = Some(name);
                }
            } else if let Some(sa) = soap_action_attr
                && let Some(op_name) = &current_op_name
                && let Some(&idx) = op_index.get(op_name)
            {
                // Child `<soap:operation soapAction="..."/>` or `<soap12:operation soapAction="..."/>`
                operations[idx].soap_action = sa;
            }
        }
    }

    if operations.is_empty() {
        return Err("未在 WSDL XML 中解析到任何 SOAP Operation".to_string());
    }

    Ok(ParsedWsdl {
        service_name,
        target_namespace: target_ns,
        endpoint_url,
        is_soap12,
        operations,
    })
}

/// Extract `<xsd:element name="..." type="..."/>` field hints from embedded `<xsd:schema>` (#012).
pub fn parse_wsdl_schema_elements(xml: &str) -> HashMap<String, Vec<(String, String)>> {
    let mut map: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut current_complex: Option<String> = None;
    let bytes = xml.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let Some(rel_lt) = xml[i..].find('<') else {
            break;
        };
        let start = i + rel_lt;
        let Some(rel_gt) = xml[start..].find('>') else {
            break;
        };
        let end = start + rel_gt + 1;
        let tag = &xml[start..end];
        i = end;

        let inner = tag.trim_start_matches('<').trim_end_matches('>').trim();
        if inner.starts_with('/') {
            let local = inner[1..]
                .split_whitespace()
                .next()
                .unwrap_or("")
                .rsplit(':')
                .next()
                .unwrap_or("");
            if local.eq_ignore_ascii_case("complexType") || local.eq_ignore_ascii_case("element") {
                if current_complex.is_some() && local.eq_ignore_ascii_case("complexType") {
                    current_complex = None;
                }
            }
            continue;
        }
        if inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }
        let is_self_closing = inner.ends_with('/');
        let tag_head = inner.split_whitespace().next().unwrap_or("");
        let local = tag_head.rsplit(':').next().unwrap_or(tag_head);
        let name_attr = extract_attr(inner, "name");
        let type_attr = extract_attr(inner, "type");

        if local.eq_ignore_ascii_case("complexType") {
            if let Some(n) = name_attr {
                current_complex = Some(n);
            }
        } else if local.eq_ignore_ascii_case("element") {
            if let Some(ref parent) = current_complex {
                if let Some(fname) = name_attr {
                    let ftype = type_attr.unwrap_or_else(|| "xsd:string".to_string());
                    map.entry(parent.clone()).or_default().push((fname, ftype));
                }
            } else if !is_self_closing
                && let Some(n) = name_attr
                && type_attr.is_none()
            {
                current_complex = Some(n);
            }
        }
    }
    map
}

/// Extract `<wsdl:import location="..."/>` and `<xsd:import schemaLocation="..."/>` URLs (#012).
pub fn parse_wsdl_imports(xml: &str) -> Vec<String> {
    let mut imports = Vec::new();
    let bytes = xml.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let Some(rel_lt) = xml[i..].find('<') else {
            break;
        };
        let start = i + rel_lt;
        let Some(rel_gt) = xml[start..].find('>') else {
            break;
        };
        let end = start + rel_gt + 1;
        let inner = xml[start + 1..end - 1].trim();
        i = end;
        let local = inner
            .split_whitespace()
            .next()
            .unwrap_or("")
            .rsplit(':')
            .next()
            .unwrap_or("");
        if local.eq_ignore_ascii_case("import") {
            if let Some(loc) =
                extract_attr(inner, "location").or_else(|| extract_attr(inner, "schemaLocation"))
                && !loc.trim().is_empty()
                && !imports.contains(&loc)
            {
                imports.push(loc);
            }
        }
    }
    imports
}

/// Build a typed SOAP 1.1 or SOAP 1.2 XML Envelope skeleton using discovered `<xsd:element>` fields (#012).
pub fn build_typed_soap_envelope(
    target_namespace: &str,
    op_name: &str,
    is_soap12: bool,
    fields: &[(String, String)],
) -> String {
    if fields.is_empty() {
        return build_soap_envelope_version(target_namespace, op_name, is_soap12);
    }
    let escaped_ns = xml_escape(target_namespace);
    let escaped_op = xml_escape(op_name);
    let soap_ns = if is_soap12 {
        "http://www.w3.org/2003/05/soap-envelope"
    } else {
        "http://schemas.xmlsoap.org/soap/envelope/"
    };
    let ns_attr = if escaped_ns.is_empty() {
        String::new()
    } else {
        format!(" xmlns:tns=\"{escaped_ns}\"")
    };
    let tag_prefix = if escaped_ns.is_empty() { "" } else { "tns:" };
    let mut body_fields = String::new();
    for (fname, ftype) in fields {
        let ef = xml_escape(fname);
        let et = xml_escape(ftype);
        body_fields.push_str(&format!(
            "      <{tag_prefix}{ef}><!-- type: {et} --></{tag_prefix}{ef}>\n"
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<soapenv:Envelope xmlns:soapenv=\"{soap_ns}\"{ns_attr}>\n  <soapenv:Header/>\n  <soapenv:Body>\n    <{tag_prefix}{escaped_op}>\n{body_fields}    </{tag_prefix}{escaped_op}>\n  </soapenv:Body>\n</soapenv:Envelope>"
    )
}

/// Build a SOAP 1.1 or SOAP 1.2 XML Envelope body for a given WSDL operation with XML-escaped identifiers.
pub fn build_soap_envelope_version(
    target_namespace: &str,
    op_name: &str,
    is_soap12: bool,
) -> String {
    let escaped_ns = xml_escape(target_namespace);
    let escaped_op = xml_escape(op_name);
    let soap_ns = if is_soap12 {
        "http://www.w3.org/2003/05/soap-envelope"
    } else {
        "http://schemas.xmlsoap.org/soap/envelope/"
    };
    let ns_attr = if escaped_ns.is_empty() {
        String::new()
    } else {
        format!(" xmlns:tns=\"{escaped_ns}\"")
    };
    let tag_prefix = if escaped_ns.is_empty() { "" } else { "tns:" };
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<soapenv:Envelope xmlns:soapenv="{soap_ns}"{ns_attr}>
  <soapenv:Header/>
  <soapenv:Body>
    <{tag_prefix}{escaped_op}>
      <!-- TODO: 填写参数 -->
    </{tag_prefix}{escaped_op}>
  </soapenv:Body>
</soapenv:Envelope>"#
    )
}

/// Build a SOAP 1.1 XML Envelope body for a given WSDL operation.
#[allow(dead_code)]
pub fn build_soap_envelope(target_namespace: &str, op_name: &str) -> String {
    build_soap_envelope_version(target_namespace, op_name, false)
}

/// Convert a parsed WSDL into a WePost Collection + Request TreeNodes.
pub fn wsdl_to_tree_nodes(wsdl: &ParsedWsdl) -> Vec<TreeNode> {
    let col_id = new_id();
    let soap_ver = if wsdl.is_soap12 {
        "SOAP 1.2"
    } else {
        "SOAP 1.1"
    };
    let mut nodes = vec![TreeNode {
        id: col_id.clone(),
        name: format!("WSDL · {}", wsdl.service_name),
        node_type: "collection".to_string(),
        parent_id: None,
        method: None,
        url: None,
        headers: vec![],
        params: vec![],
        body: None,
        body_type: None,
        form_params: vec![],
        auth: None,
        plugin_protocol: None,
        plugin_payload: None,
        pre_script: None,
        post_script: None,
        docs: Some(format!(
            "# {}\n\n- **Protocol**: `{}`\n- **Endpoint**: `{}`\n- **Target Namespace**: `{}`\n- **Operations**: {}",
            wsdl.service_name,
            soap_ver,
            wsdl.endpoint_url,
            wsdl.target_namespace,
            wsdl.operations.len()
        )),
        saved_example: None,
        response_notes: std::collections::HashMap::new(),
        is_draft: None,
    }];

    for op in &wsdl.operations {
        let headers = if wsdl.is_soap12 {
            let ct = if op.soap_action.is_empty() {
                "application/soap+xml; charset=utf-8".to_string()
            } else {
                format!(
                    "application/soap+xml; charset=utf-8; action=\"{}\"",
                    op.soap_action
                )
            };
            vec![KVItem {
                id: new_id(),
                key: "Content-Type".to_string(),
                value: ct,
                enabled: true,
                description: None,
            }]
        } else {
            vec![
                KVItem {
                    id: new_id(),
                    key: "Content-Type".to_string(),
                    value: "text/xml; charset=utf-8".to_string(),
                    enabled: true,
                    description: None,
                },
                KVItem {
                    id: new_id(),
                    key: "SOAPAction".to_string(),
                    value: format!("\"{}\"", op.soap_action),
                    enabled: true,
                    description: None,
                },
            ]
        };

        nodes.push(TreeNode {
            id: new_id(),
            name: op.name.clone(),
            node_type: "request".to_string(),
            parent_id: Some(col_id.clone()),
            method: Some("POST".to_string()),
            url: Some(wsdl.endpoint_url.clone()),
            headers,
            params: vec![],
            body: Some(build_soap_envelope_version(
                &wsdl.target_namespace,
                &op.name,
                wsdl.is_soap12,
            )),
            body_type: Some("xml".to_string()),
            form_params: vec![],
            auth: None,
            plugin_protocol: None,
            plugin_payload: None,
            pre_script: None,
            post_script: None,
            docs: None,
            saved_example: None,
            response_notes: std::collections::HashMap::new(),
            is_draft: Some(false),
        });
    }
    nodes
}

/// Fetch a remote `?wsdl` URL and parse it into TreeNodes, enforcing HTTP 2xx, TLS verification, and a 10 MB size guard.
pub async fn fetch_and_parse_wsdl(wsdl_url: String) -> Result<Vec<TreeNode>, String> {
    fetch_and_parse_wsdl_with_options(wsdl_url, true).await
}

pub async fn fetch_and_parse_wsdl_with_options(
    wsdl_url: String,
    verify_ssl: bool,
) -> Result<Vec<TreeNode>, String> {
    const MAX_WSDL_BYTES: usize = 10 * 1024 * 1024;
    let url = wsdl_url.trim().to_string();
    if url.is_empty() {
        return Err("WSDL URL 不能为空".to_string());
    }
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(!verify_ssl)
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?;
    let mut resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("拉取 WSDL 失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("拉取 WSDL 失败 (HTTP {})", resp.status().as_u16()));
    }
    if let Some(len) = resp.content_length()
        && len > MAX_WSDL_BYTES as u64
    {
        return Err(format!("WSDL 文档超过 10 MB 大小限制 ({len} 字节)"));
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
        .unwrap_or_default();
    let mut buf: Vec<u8> = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取 WSDL 内容失败: {e}"))?
    {
        if buf.len() + chunk.len() > MAX_WSDL_BYTES {
            return Err("WSDL 文档超过 10 MB 大小限制".to_string());
        }
        buf.extend_from_slice(&chunk);
    }
    let xml = crate::http_engine::decode_response_bytes(&buf, &content_type);
    let parsed = parse_wsdl_xml(&xml, &url)?;
    Ok(wsdl_to_tree_nodes(&parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wsdl_operations_child_soap_action_and_ignores_comments() {
        let xml = r#"
        <wsdl:definitions targetNamespace="http://tempuri.org/" name="WeatherService">
          <!-- <wsdl:operation name="CommentedOutOp"/> -->
          <wsdl:portType name="WeatherSoap">
            <wsdl:operation name="GetCityWeather"/>
            <wsdl:operation name="GetForecast"/>
          </wsdl:portType>
          <wsdl:binding name="WeatherSoapBinding" type="tns:WeatherSoap">
            <soap:binding transport="http://schemas.xmlsoap.org/soap/http"/>
            <wsdl:operation name="GetCityWeather">
              <soap:operation soapAction="urn:custom:GetCityWeather" style="document"/>
            </wsdl:operation>
          </wsdl:binding>
          <wsdl:service name="WeatherService">
            <wsdl:port name="WeatherSoap">
              <soap:address location="https://api.example.com/weather.asmx"/>
            </wsdl:port>
          </wsdl:service>
        </wsdl:definitions>"#;
        let parsed = parse_wsdl_xml(xml, "https://api.example.com/weather.asmx?wsdl").unwrap();
        assert_eq!(parsed.service_name, "WeatherService");
        assert!(!parsed.is_soap12);
        assert_eq!(parsed.operations.len(), 2);
        assert_eq!(parsed.operations[0].name, "GetCityWeather");
        assert_eq!(
            parsed.operations[0].soap_action,
            "urn:custom:GetCityWeather"
        );
        let nodes = wsdl_to_tree_nodes(&parsed);
        assert_eq!(nodes.len(), 3);
        assert!(nodes[1].body_str().contains("tns:GetCityWeather"));
    }

    #[test]
    fn extract_attr_requires_whitespace_boundary() {
        let tag = r#"<wsdl:definitions namespace="wrong" name="RightName">"#;
        assert_eq!(extract_attr(tag, "name").as_deref(), Some("RightName"));
        let tag_only_ns = r#"<wsdl:definitions namespace="wrong">"#;
        assert_eq!(extract_attr(tag_only_ns, "name"), None);
    }

    #[test]
    fn detects_soap12_and_escapes_xml_identifiers() {
        let xml = r#"
        <wsdl:definitions xmlns:soap12="http://schemas.xmlsoap.org/wsdl/soap12/" targetNamespace="http://example.com/a&b" name="Svc12">
          <wsdl:binding name="B12">
            <wsdl:operation name="DoWork">
              <soap12:operation soapAction="urn:doWork"/>
            </wsdl:operation>
          </wsdl:binding>
        </wsdl:definitions>"#;
        let parsed = parse_wsdl_xml(xml, "https://api.example.com/svc?wsdl").unwrap();
        assert!(parsed.is_soap12);
        let nodes = wsdl_to_tree_nodes(&parsed);
        assert_eq!(nodes[1].headers[0].key, "Content-Type");
        assert!(
            nodes[1].headers[0]
                .value
                .starts_with("application/soap+xml")
        );
        assert!(
            nodes[1]
                .body_str()
                .contains("http://www.w3.org/2003/05/soap-envelope")
        );
        assert!(nodes[1].body_str().contains("http://example.com/a&amp;b"));
    }
}
