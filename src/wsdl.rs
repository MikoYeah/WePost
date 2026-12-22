use crate::model::{new_id, KVItem, TreeNode};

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
    pub operations: Vec<WsdlOperation>,
}

fn extract_attr(tag: &str, attr_name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let pat = format!("{attr_name}={quote}");
        if let Some(idx) = tag.find(&pat) {
            let rest = &tag[idx + pat.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(rest[..end].to_string());
            }
        }
    }
    None
}

/// Parse a WSDL 1.1 / 2.0 XML document into service metadata and SOAP operations.
pub fn parse_wsdl_xml(xml: &str, source_url: &str) -> Result<ParsedWsdl, String> {
    let mut target_ns = String::new();
    let mut service_name = "SOAP Service".to_string();
    let mut endpoint_url = source_url
        .split('?')
        .next()
        .unwrap_or(source_url)
        .to_string();
    let mut operations: Vec<WsdlOperation> = Vec::new();
    let mut seen_ops: Vec<String> = Vec::new();

    // Scan XML tags cleanly
    let mut pos = 0;
    while let Some(rel_start) = xml[pos..].find('<') {
        let start = pos + rel_start;
        let Some(rel_end) = xml[start..].find('>') else {
            break;
        };
        let tag = &xml[start..start + rel_end + 1];
        pos = start + rel_end + 1;

        if tag.contains("definitions") && target_ns.is_empty() {
            if let Some(ns) = extract_attr(tag, "targetNamespace") {
                target_ns = ns;
            }
            if let Some(n) = extract_attr(tag, "name") {
                service_name = n;
            }
        } else if (tag.contains("<service ") || tag.contains(":service ")) && service_name == "SOAP Service" {
            if let Some(n) = extract_attr(tag, "name") {
                service_name = n;
            }
        } else if tag.contains("address ") && tag.contains("location=") {
            if let Some(loc) = extract_attr(tag, "location") {
                if loc.starts_with("http://") || loc.starts_with("https://") {
                    endpoint_url = loc;
                }
            }
        } else if (tag.contains("<operation ") || tag.contains(":operation "))
            && !tag.contains("</")
        {
            if let Some(name) = extract_attr(tag, "name") {
                if !name.is_empty() && !seen_ops.contains(&name) {
                    seen_ops.push(name.clone());
                    let soap_action = extract_attr(tag, "soapAction").unwrap_or_else(|| {
                        if target_ns.is_empty() {
                            name.clone()
                        } else {
                            format!("{}/{}", target_ns.trim_end_matches('/'), name)
                        }
                    });
                    operations.push(WsdlOperation { name, soap_action });
                }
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
        operations,
    })
}

/// Build a SOAP 1.1 XML Envelope body for a given WSDL operation.
pub fn build_soap_envelope(target_namespace: &str, op_name: &str) -> String {
    let ns_attr = if target_namespace.is_empty() {
        String::new()
    } else {
        format!(" xmlns:tns=\"{target_namespace}\"")
    };
    let tag_prefix = if target_namespace.is_empty() { "" } else { "tns:" };
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<soapenv:Envelope xmlns:soapenv="http://schemas.xmlsoap.org/soap/envelope/"{ns_attr}>
  <soapenv:Header/>
  <soapenv:Body>
    <{tag_prefix}{op_name}>
      <!-- TODO: 填写参数 -->
    </{tag_prefix}{op_name}>
  </soapenv:Body>
</soapenv:Envelope>"#
    )
}

/// Convert a parsed WSDL into a WePost Collection + Request TreeNodes.
pub fn wsdl_to_tree_nodes(wsdl: &ParsedWsdl) -> Vec<TreeNode> {
    let col_id = new_id();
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
            "# {}\n\n- **Endpoint**: `{}`\n- **Target Namespace**: `{}`\n- **Operations**: {}",
            wsdl.service_name,
            wsdl.endpoint_url,
            wsdl.target_namespace,
            wsdl.operations.len()
        )),
        saved_example: None,
        response_notes: std::collections::HashMap::new(),
        is_draft: None,
    }];

    for op in &wsdl.operations {
        nodes.push(TreeNode {
            id: new_id(),
            name: op.name.clone(),
            node_type: "request".to_string(),
            parent_id: Some(col_id.clone()),
            method: Some("POST".to_string()),
            url: Some(wsdl.endpoint_url.clone()),
            headers: vec![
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
            ],
            params: vec![],
            body: Some(build_soap_envelope(&wsdl.target_namespace, &op.name)),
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

/// Fetch a remote `?wsdl` URL and parse it into TreeNodes.
pub async fn fetch_and_parse_wsdl(wsdl_url: String) -> Result<Vec<TreeNode>, String> {
    let url = wsdl_url.trim().to_string();
    if url.is_empty() {
        return Err("WSDL URL 不能为空".to_string());
    }
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))?;
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("拉取 WSDL 失败: {e}"))?;
    let xml = resp
        .text()
        .await
        .map_err(|e| format!("读取 WSDL 内容失败: {e}"))?;
    let parsed = parse_wsdl_xml(&xml, &url)?;
    Ok(wsdl_to_tree_nodes(&parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wsdl_operations_and_builds_soap_nodes() {
        let xml = r#"
        <wsdl:definitions name="WeatherService" targetNamespace="http://tempuri.org/">
          <wsdl:portType name="WeatherSoap">
            <wsdl:operation name="GetCityWeather"/>
            <wsdl:operation name="GetForecast"/>
          </wsdl:portType>
          <wsdl:service name="WeatherService">
            <wsdl:port name="WeatherSoap">
              <soap:address location="https://api.example.com/weather.asmx"/>
            </wsdl:port>
          </wsdl:service>
        </wsdl:definitions>"#;
        let parsed = parse_wsdl_xml(xml, "https://api.example.com/weather.asmx?wsdl").unwrap();
        assert_eq!(parsed.service_name, "WeatherService");
        assert_eq!(parsed.operations.len(), 2);
        let nodes = wsdl_to_tree_nodes(&parsed);
        assert_eq!(nodes.len(), 3);
        assert!(nodes[1].body_str().contains("tns:GetCityWeather"));
    }
}
