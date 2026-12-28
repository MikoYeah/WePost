//! Pure-Rust dynamic Protobuf wire codec, `.proto` schema parser,
//! `google.protobuf.FileDescriptorProto` binary parser, and gRPC framing helpers.
//! Zero `protoc` or `grpcurl` external binaries required.

use crate::toolbox::{base64_decode, base64_encode};
use flate2::read::GzDecoder;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_GRPC_FRAME_BYTES: usize = 16 * 1024 * 1024;
const MAX_PROTO_IMPORT_DEPTH: usize = 8;
const MAX_WIRE_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtoType {
    Double,
    Float,
    Int64,
    Uint64,
    Int32,
    Fixed64,
    Fixed32,
    Bool,
    String,
    Bytes,
    Uint32,
    Sfixed32,
    Sfixed64,
    Sint32,
    Sint64,
    Enum(std::string::String),
    Message(std::string::String),
}

impl ProtoType {
    fn from_proto_keyword(s: &str, scope_pkg: &str, enclosing_msg: Option<&str>) -> Self {
        match s {
            "double" => Self::Double,
            "float" => Self::Float,
            "int64" => Self::Int64,
            "uint64" => Self::Uint64,
            "int32" => Self::Int32,
            "fixed64" => Self::Fixed64,
            "fixed32" => Self::Fixed32,
            "bool" => Self::Bool,
            "string" => Self::String,
            "bytes" => Self::Bytes,
            "uint32" => Self::Uint32,
            "sfixed32" => Self::Sfixed32,
            "sfixed64" => Self::Sfixed64,
            "sint32" => Self::Sint32,
            "sint64" => Self::Sint64,
            other => {
                let clean = other.trim_start_matches('.');
                let qualified = if other.starts_with('.') || clean.contains('.') {
                    clean.to_string()
                } else if let Some(enc) = enclosing_msg {
                    format!("{enc}.{clean}")
                } else if !scope_pkg.is_empty() {
                    format!("{scope_pkg}.{clean}")
                } else {
                    clean.to_string()
                };
                Self::Message(qualified)
            }
        }
    }

    fn from_descriptor_type(type_id: i32, type_name: &str) -> Self {
        let clean = type_name.trim_start_matches('.').to_string();
        match type_id {
            1 => Self::Double,
            2 => Self::Float,
            3 => Self::Int64,
            4 => Self::Uint64,
            5 => Self::Int32,
            6 => Self::Fixed64,
            7 => Self::Fixed32,
            8 => Self::Bool,
            9 => Self::String,
            11 => Self::Message(clean),
            12 => Self::Bytes,
            13 => Self::Uint32,
            14 => Self::Enum(clean),
            15 => Self::Sfixed32,
            16 => Self::Sfixed64,
            17 => Self::Sint32,
            18 => Self::Sint64,
            _ => Self::Message(clean),
        }
    }

    fn is_packable(&self) -> bool {
        matches!(
            self,
            Self::Double
                | Self::Float
                | Self::Int64
                | Self::Uint64
                | Self::Int32
                | Self::Fixed64
                | Self::Fixed32
                | Self::Bool
                | Self::Uint32
                | Self::Sfixed32
                | Self::Sfixed64
                | Self::Sint32
                | Self::Sint64
                | Self::Enum(_)
        )
    }

    fn wire_type(&self) -> u64 {
        match self {
            Self::Double | Self::Fixed64 | Self::Sfixed64 => 1,
            Self::Float | Self::Fixed32 | Self::Sfixed32 => 5,
            Self::String | Self::Bytes | Self::Message(_) => 2,
            Self::Int64
            | Self::Uint64
            | Self::Int32
            | Self::Bool
            | Self::Uint32
            | Self::Sint32
            | Self::Sint64
            | Self::Enum(_) => 0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProtoFieldDef {
    pub number: u32,
    pub name: String,
    pub json_name: String,
    pub field_type: ProtoType,
    pub repeated: bool,
    pub is_map: bool,
    pub map_key_type: Option<ProtoType>,
    pub map_val_type: Option<ProtoType>,
}

#[derive(Debug, Clone, Default)]
pub struct ProtoMessageDef {
    pub full_name: String,
    pub is_map_entry: bool,
    pub fields: Vec<ProtoFieldDef>,
}

#[derive(Debug, Clone, Default)]
pub struct ProtoEnumDef {
    pub name_to_num: HashMap<String, i32>,
    pub num_to_name: HashMap<i32, String>,
}

#[derive(Debug, Clone)]
pub struct ProtoMethodDef {
    pub service: String,
    pub method: String,
    pub full_name: String, // e.g. "pkg.UserService/GetUser"
    pub input_type: String,
    pub output_type: String,
    pub client_streaming: bool,
    pub server_streaming: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ProtoSchema {
    pub messages: HashMap<String, ProtoMessageDef>,
    pub enums: HashMap<String, ProtoEnumDef>,
    pub methods: Vec<ProtoMethodDef>,
}

impl ProtoSchema {
    /// Resolves a message definition by exact full name, stripped leading dot, or unambiguous suffix.
    pub fn resolve_message(&self, raw_name: &str) -> Option<&ProtoMessageDef> {
        let clean = raw_name.trim().trim_start_matches('.');
        if clean.is_empty() {
            return None;
        }
        if let Some(m) = self.messages.get(clean) {
            return Some(m);
        }
        let short = clean.rsplit('.').next().unwrap_or(clean);
        let suffix = format!(".{short}");
        if let Some((_, m)) = self
            .messages
            .iter()
            .find(|(k, _)| k.ends_with(&suffix) || k.as_str() == short)
        {
            return Some(m);
        }
        // Fallback when raw_name was a nested relative reference like `Outer.Inner`
        let dotted = format!(".{clean}");
        self.messages
            .iter()
            .find(|(k, _)| k.ends_with(&dotted))
            .map(|(_, m)| m)
    }

    pub fn resolve_enum(&self, raw_name: &str) -> Option<&ProtoEnumDef> {
        let clean = raw_name.trim().trim_start_matches('.');
        if clean.is_empty() {
            return None;
        }
        if let Some(e) = self.enums.get(clean) {
            return Some(e);
        }
        let dotted = format!(".{clean}");
        if let Some((_, e)) = self.enums.iter().find(|(k, _)| k.ends_with(&dotted)) {
            return Some(e);
        }
        let short = clean.rsplit('.').next().unwrap_or(clean);
        let suffix = format!(".{short}");
        self.enums
            .iter()
            .find(|(k, _)| k.ends_with(&suffix) || k.as_str() == short)
            .map(|(_, e)| e)
    }

    pub fn find_method(&self, service_method: &str) -> Option<&ProtoMethodDef> {
        let clean = service_method.trim().trim_start_matches('/');
        if let Some(m) = self.methods.iter().find(|m| m.full_name == clean) {
            return Some(m);
        }
        let (svc, meth) = clean.split_once('/')?;
        self.methods.iter().find(|m| {
            m.method == meth && (m.service == svc || m.service.ends_with(&format!(".{svc}")))
        })
    }

    /// Re-classify `ProtoType::Message(name)` fields that actually refer to known enums
    /// and mark `map<K, V>` fields parsed from `FileDescriptorProto` map_entry messages.
    pub fn finalize(&mut self) {
        let enum_keys: Vec<String> = self.enums.keys().cloned().collect();
        let enum_set: HashSet<String> = enum_keys.into_iter().collect();
        let map_entries: HashMap<String, (ProtoType, ProtoType)> = self
            .messages
            .iter()
            .filter(|(_, m)| m.is_map_entry)
            .filter_map(|(name, m)| {
                let k = m.fields.iter().find(|f| f.number == 1)?;
                let v = m.fields.iter().find(|f| f.number == 2)?;
                Some((name.clone(), (k.field_type.clone(), v.field_type.clone())))
            })
            .collect();

        let resolve_enum_key = |raw: &str| -> Option<String> {
            let clean = raw.trim_start_matches('.');
            if enum_set.contains(clean) {
                return Some(clean.to_string());
            }
            let short = clean.rsplit('.').next().unwrap_or(clean);
            let suffix = format!(".{short}");
            enum_set
                .iter()
                .find(|k| k.ends_with(&suffix) || k.as_str() == short)
                .cloned()
        };

        for msg in self.messages.values_mut() {
            for field in &mut msg.fields {
                if let ProtoType::Message(ref mname) = field.field_type {
                    let clean = mname.trim_start_matches('.');
                    if let Some((kt, vt)) = map_entries.get(clean) {
                        field.is_map = true;
                        field.repeated = false;
                        field.map_key_type = Some(kt.clone());
                        field.map_val_type = Some(vt.clone());
                    } else if let Some(ek) = resolve_enum_key(clean) {
                        field.field_type = ProtoType::Enum(ek);
                    }
                }
            }
        }
    }

    pub fn build_sample_json(&self, msg_type: &str) -> String {
        let v = self.sample_message_value(msg_type, 0);
        serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{\n  \n}".to_string())
    }

    fn sample_message_value(&self, msg_type: &str, depth: usize) -> Value {
        if depth >= 4 {
            return Value::Object(Map::new());
        }
        let Some(msg) = self.resolve_message(msg_type) else {
            return Value::Object(Map::new());
        };
        let mut obj = Map::new();
        for f in &msg.fields {
            if f.is_map {
                let mut m = Map::new();
                if let Some(vt) = &f.map_val_type {
                    m.insert("key".to_string(), self.sample_scalar_or_msg(vt, depth + 1));
                }
                obj.insert(f.name.clone(), Value::Object(m));
            } else {
                let sample = self.sample_scalar_or_msg(&f.field_type, depth + 1);
                if f.repeated {
                    obj.insert(f.name.clone(), Value::Array(vec![sample]));
                } else {
                    obj.insert(f.name.clone(), sample);
                }
            }
        }
        Value::Object(obj)
    }

    fn sample_scalar_or_msg(&self, ft: &ProtoType, depth: usize) -> Value {
        match ft {
            ProtoType::Double | ProtoType::Float => serde_json::json!(0.0),
            ProtoType::Int64
            | ProtoType::Uint64
            | ProtoType::Int32
            | ProtoType::Fixed64
            | ProtoType::Fixed32
            | ProtoType::Uint32
            | ProtoType::Sfixed32
            | ProtoType::Sfixed64
            | ProtoType::Sint32
            | ProtoType::Sint64 => serde_json::json!(0),
            ProtoType::Bool => serde_json::json!(false),
            ProtoType::String | ProtoType::Bytes => serde_json::json!(""),
            ProtoType::Enum(en) => {
                if let Some(ed) = self.resolve_enum(en)
                    && let Some(name) = ed.num_to_name.get(&0)
                {
                    return Value::String(name.clone());
                }
                serde_json::json!(0)
            }
            ProtoType::Message(mn) => self.sample_message_value(mn, depth),
        }
    }
}

fn snake_to_camel(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut upper_next = false;
    for ch in s.chars() {
        if ch == '_' {
            upper_next = true;
        } else if upper_next {
            out.push(ch.to_ascii_uppercase());
            upper_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

/// Strip `/* ... */` block comments and `// ...` line comments while preserving string literals.
pub fn strip_proto_comments(content: &str) -> String {
    let bytes = content.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut i = 0;
    let mut in_str: Option<u8> = None;
    let mut esc = false;

    while i < n {
        let b = bytes[i];
        if let Some(q) = in_str {
            let ch = content[i..].chars().next().unwrap();
            out.push(ch);
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == q {
                in_str = None;
            }
            i += ch.len_utf8();
            continue;
        }
        if b == b'"' || b == b'\'' {
            in_str = Some(b);
            out.push(b as char);
            i += 1;
        } else if b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < n && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            if i + 1 < n {
                i += 2;
            } else {
                break;
            }
        } else if b == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            i += 2;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
        } else {
            let ch = content[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn parse_field_tag(line: &str) -> Option<u32> {
    let (_, rhs) = line.split_once('=')?;
    let rhs = rhs.trim_end_matches(';').trim();
    let num_part = rhs.split(|c: char| c.is_whitespace() || c == '[').next()?;
    num_part.parse::<u32>().ok().filter(|&n| n > 0)
}

fn parse_proto_field_def(
    line: &str,
    scope_pkg: &str,
    enclosing_msg: Option<&str>,
) -> Option<ProtoFieldDef> {
    if !line.contains('=') || !line.ends_with(';') {
        return None;
    }
    let left = line.split('=').next()?.trim();
    if left.is_empty()
        || left.starts_with("option ")
        || left.starts_with("reserved ")
        || left.starts_with("syntax ")
        || left.starts_with("import ")
        || left.starts_with("edition ")
    {
        return None;
    }
    let number = parse_field_tag(line)?;

    // Handle `map<K, V> field_name = N;`
    if let Some(rest) = left.strip_prefix("map")
        && let Some(lt) = rest.find('<')
        && rest[..lt].trim().is_empty()
        && let Some(gt_rel) = rest[lt + 1..].find('>')
    {
        let map_inner = &rest[lt + 1..lt + 1 + gt_rel];
        let after_gt = rest[lt + 1 + gt_rel + 1..].trim();
        let fname = after_gt.split_whitespace().next()?.trim().to_string();
        let mut parts = map_inner.split(',');
        let key_s = parts.next().map(str::trim).unwrap_or("string");
        let val_s = parts.next().map(str::trim).unwrap_or("string");
        if !fname.is_empty() {
            return Some(ProtoFieldDef {
                number,
                json_name: snake_to_camel(&fname),
                name: fname,
                field_type: ProtoType::Message("map".to_string()),
                repeated: false,
                is_map: true,
                map_key_type: Some(ProtoType::from_proto_keyword(
                    key_s,
                    scope_pkg,
                    enclosing_msg,
                )),
                map_val_type: Some(ProtoType::from_proto_keyword(
                    val_s,
                    scope_pkg,
                    enclosing_msg,
                )),
            });
        }
    }

    let raw_tokens: Vec<&str> = left.split_whitespace().collect();
    let repeated = raw_tokens.contains(&"repeated");
    let tokens: Vec<&str> = raw_tokens
        .into_iter()
        .filter(|t| !matches!(*t, "optional" | "repeated" | "required"))
        .collect();
    if tokens.len() >= 2 {
        let fname = tokens[1].to_string();
        Some(ProtoFieldDef {
            number,
            json_name: snake_to_camel(&fname),
            name: fname,
            field_type: ProtoType::from_proto_keyword(tokens[0], scope_pkg, enclosing_msg),
            repeated,
            is_map: false,
            map_key_type: None,
            map_val_type: None,
        })
    } else {
        None
    }
}

fn qualify_type(raw: &str, package: &str) -> String {
    let clean = raw.trim().trim_start_matches('.');
    if clean.is_empty() || raw.trim().starts_with('.') || clean.contains('.') || package.is_empty()
    {
        clean.to_string()
    } else {
        format!("{package}.{clean}")
    }
}

/// Parse a `.proto` file (with optional relative `import` resolution under `import_base`).
pub fn parse_proto_to_schema(content: &str, import_base: Option<&Path>) -> ProtoSchema {
    let mut schema = ProtoSchema::default();
    let mut visited = HashSet::new();
    parse_proto_recursive(content, import_base, 0, &mut visited, &mut schema);
    schema.finalize();
    schema
}

fn parse_proto_recursive(
    content: &str,
    import_base: Option<&Path>,
    depth: usize,
    visited: &mut HashSet<PathBuf>,
    schema: &mut ProtoSchema,
) {
    if depth > MAX_PROTO_IMPORT_DEPTH {
        return;
    }
    let cleaned = strip_proto_comments(content);
    let mut package = String::new();

    #[derive(Debug, Clone)]
    enum Scope {
        Service(String),
        Message(String),
        Enum(String),
        Oneof,
        Other,
    }

    let mut stack: Vec<Scope> = Vec::new();
    let mut pending_scope: Option<Scope> = None;

    let current_message = |stack: &[Scope]| -> Option<String> {
        for s in stack.iter().rev() {
            match s {
                Scope::Message(m) => return Some(m.clone()),
                Scope::Oneof => continue,
                _ => return None,
            }
        }
        None
    };

    let current_enum = |stack: &[Scope]| -> Option<String> {
        match stack.last() {
            Some(Scope::Enum(e)) => Some(e.clone()),
            _ => None,
        }
    };

    let current_service = |stack: &[Scope]| -> Option<String> {
        for s in stack.iter().rev() {
            if let Scope::Service(svc) = s {
                return Some(svc.clone());
            }
        }
        None
    };

    for raw_line in cleaned.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("package ") {
            package = rest.trim_end_matches(';').trim().to_string();
            continue;
        }
        if let Some(rest) = line.strip_prefix("import ")
            && let Some(base) = import_base
            && let Some(q1) = rest.find('"')
            && let Some(q2_rel) = rest[q1 + 1..].find('"')
        {
            let rel = &rest[q1 + 1..q1 + 1 + q2_rel];
            // Block traversal outside import_base for safety
            if !rel.contains("..") && !Path::new(rel).is_absolute() {
                let candidate = base.join(rel);
                if let Ok(canon) = candidate.canonicalize()
                    && visited.insert(canon.clone())
                    && let Ok(imp_content) = std::fs::read_to_string(&canon)
                {
                    parse_proto_recursive(&imp_content, canon.parent(), depth + 1, visited, schema);
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("service ") {
            let name = rest
                .split(|c: char| c.is_whitespace() || c == '{')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !name.is_empty() {
                pending_scope = Some(Scope::Service(name));
            }
        } else if let Some(rest) = line.strip_prefix("message ") {
            let name = rest
                .split(|c: char| c.is_whitespace() || c == '{')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !name.is_empty() {
                let qualified = if let Some(parent_msg) = current_message(&stack) {
                    format!("{parent_msg}.{name}")
                } else if !package.is_empty() {
                    format!("{package}.{name}")
                } else {
                    name
                };
                schema
                    .messages
                    .entry(qualified.clone())
                    .or_insert_with(|| ProtoMessageDef {
                        full_name: qualified.clone(),
                        is_map_entry: false,
                        fields: Vec::new(),
                    });
                pending_scope = Some(Scope::Message(qualified));
            }
        } else if let Some(rest) = line.strip_prefix("enum ") {
            let name = rest
                .split(|c: char| c.is_whitespace() || c == '{')
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if !name.is_empty() {
                let qualified = if let Some(parent_msg) = current_message(&stack) {
                    format!("{parent_msg}.{name}")
                } else if !package.is_empty() {
                    format!("{package}.{name}")
                } else {
                    name
                };
                schema.enums.entry(qualified.clone()).or_default();
                pending_scope = Some(Scope::Enum(qualified));
            }
        } else if line.starts_with("oneof ") {
            pending_scope = Some(Scope::Oneof);
        } else if line.starts_with("extend ") {
            pending_scope = Some(Scope::Other);
        } else if let Some(svc) = current_service(&stack) {
            if let Some(rest) = line.strip_prefix("rpc ")
                && let Some((mname, after_m)) = rest.split_once('(')
            {
                let method_name = mname.trim().to_string();
                if let Some((req_t, after_req)) = after_m.split_once(')') {
                    let client_streaming = req_t.contains("stream ");
                    let req_type = qualify_type(&req_t.replace("stream ", ""), &package);
                    let (resp_type, server_streaming) = after_req
                        .split_once('(')
                        .and_then(|(_, r)| r.split_once(')'))
                        .map(|(rt, _)| {
                            let ss = rt.contains("stream ");
                            (qualify_type(&rt.replace("stream ", ""), &package), ss)
                        })
                        .unwrap_or_default();
                    if !method_name.is_empty() {
                        let full_svc = if package.is_empty() {
                            svc.clone()
                        } else {
                            format!("{package}.{svc}")
                        };
                        schema.methods.push(ProtoMethodDef {
                            full_name: format!("{full_svc}/{method_name}"),
                            service: full_svc,
                            method: method_name,
                            input_type: req_type,
                            output_type: resp_type,
                            client_streaming,
                            server_streaming,
                        });
                    }
                }
            }
        } else if let Some(en) = current_enum(&stack) {
            if !line.starts_with('}')
                && !line.starts_with("option ")
                && !line.starts_with("reserved ")
                && let Some((k, v)) = line.split_once('=')
            {
                let vname = k.trim().to_string();
                let vnum_s = v
                    .trim_end_matches(';')
                    .trim()
                    .split(|c: char| c.is_whitespace() || c == '[')
                    .next()
                    .unwrap_or("");
                if let Ok(num) = vnum_s.parse::<i32>()
                    && !vname.is_empty()
                {
                    let ed = schema.enums.entry(en).or_default();
                    ed.name_to_num.insert(vname.clone(), num);
                    ed.num_to_name.entry(num).or_insert(vname);
                }
            }
        } else if let Some(msg_name) = current_message(&stack)
            && !line.starts_with('}')
            && let Some(field) = parse_proto_field_def(line, &package, Some(&msg_name))
            && let Some(msg) = schema.messages.get_mut(&msg_name)
        {
            if !msg.fields.iter().any(|f| f.number == field.number) {
                msg.fields.push(field);
            }
        }

        for ch in line.chars() {
            if ch == '{' {
                let sc = pending_scope.take().unwrap_or(Scope::Other);
                stack.push(sc);
            } else if ch == '}' {
                stack.pop();
                pending_scope = None;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Low-level Protobuf Wire Codec
// ---------------------------------------------------------------------------

pub fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

pub fn decode_varint(buf: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut val = 0u64;
    let mut shift = 0u32;
    loop {
        if *pos >= buf.len() {
            return Err("Protobuf Varint 数据被截断".to_string());
        }
        let b = buf[*pos];
        *pos += 1;
        val |= ((b & 0x7f) as u64) << shift;
        if b & 0x80 == 0 {
            return Ok(val);
        }
        shift += 7;
        if shift >= 70 {
            return Err("Protobuf Varint 溢出".to_string());
        }
    }
}

pub fn zigzag32(n: i32) -> u32 {
    ((n << 1) ^ (n >> 31)) as u32
}

pub fn unzigzag32(n: u32) -> i32 {
    ((n >> 1) as i32) ^ -((n & 1) as i32)
}

pub fn zigzag64(n: i64) -> u64 {
    ((n << 1) ^ (n >> 63)) as u64
}

pub fn unzigzag64(n: u64) -> i64 {
    ((n >> 1) as i64) ^ -((n & 1) as i64)
}

pub fn encode_tag(field_number: u32, wire_type: u64, out: &mut Vec<u8>) {
    encode_varint(((field_number as u64) << 3) | wire_type, out);
}

pub fn encode_bytes_field(field_number: u32, data: &[u8], out: &mut Vec<u8>) {
    encode_tag(field_number, 2, out);
    encode_varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

pub fn encode_string_field(field_number: u32, s: &str, out: &mut Vec<u8>) {
    encode_bytes_field(field_number, s.as_bytes(), out);
}

pub fn read_length_delimited<'a>(buf: &'a [u8], pos: &mut usize) -> Result<&'a [u8], String> {
    let len = decode_varint(buf, pos)? as usize;
    if len > buf.len().saturating_sub(*pos) {
        return Err("Protobuf length-delimited 字段越界".to_string());
    }
    let slice = &buf[*pos..*pos + len];
    *pos += len;
    Ok(slice)
}

pub fn skip_wire_field(buf: &[u8], pos: &mut usize, wire_type: u64) -> Result<(), String> {
    match wire_type {
        0 => {
            decode_varint(buf, pos)?;
        }
        1 => {
            if buf.len().saturating_sub(*pos) < 8 {
                return Err("Protobuf 64-bit 字段越界".to_string());
            }
            *pos += 8;
        }
        2 => {
            let _ = read_length_delimited(buf, pos)?;
        }
        5 => {
            if buf.len().saturating_sub(*pos) < 4 {
                return Err("Protobuf 32-bit 字段越界".to_string());
            }
            *pos += 4;
        }
        other => return Err(format!("不支持的 Protobuf wire type: {other}")),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// google.protobuf.FileDescriptorProto Binary Parser (for Server Reflection)
// ---------------------------------------------------------------------------

pub fn parse_file_descriptor_proto(bytes: &[u8], schema: &mut ProtoSchema) -> Result<(), String> {
    let mut pos = 0usize;
    let mut package = String::new();
    let mut raw_messages: Vec<Vec<u8>> = Vec::new();
    let mut raw_enums: Vec<Vec<u8>> = Vec::new();
    let mut raw_services: Vec<Vec<u8>> = Vec::new();

    while pos < bytes.len() {
        let tag = decode_varint(bytes, &mut pos)?;
        let field_num = tag >> 3;
        let wire_type = tag & 0x7;
        match (field_num, wire_type) {
            (2, 2) => {
                let b = read_length_delimited(bytes, &mut pos)?;
                package = String::from_utf8_lossy(b).to_string();
            }
            (4, 2) => raw_messages.push(read_length_delimited(bytes, &mut pos)?.to_vec()),
            (5, 2) => raw_enums.push(read_length_delimited(bytes, &mut pos)?.to_vec()),
            (6, 2) => raw_services.push(read_length_delimited(bytes, &mut pos)?.to_vec()),
            _ => skip_wire_field(bytes, &mut pos, wire_type)?,
        }
    }

    for eb in raw_enums {
        parse_enum_descriptor(&eb, &package, schema)?;
    }
    for mb in raw_messages {
        parse_message_descriptor(&mb, &package, schema)?;
    }
    for sb in raw_services {
        parse_service_descriptor(&sb, &package, schema)?;
    }
    schema.finalize();
    Ok(())
}

fn parse_enum_descriptor(
    bytes: &[u8],
    prefix: &str,
    schema: &mut ProtoSchema,
) -> Result<(), String> {
    let mut pos = 0usize;
    let mut name = String::new();
    let mut ed = ProtoEnumDef::default();

    while pos < bytes.len() {
        let tag = decode_varint(bytes, &mut pos)?;
        match (tag >> 3, tag & 0x7) {
            (1, 2) => {
                name = String::from_utf8_lossy(read_length_delimited(bytes, &mut pos)?).to_string();
            }
            (2, 2) => {
                let vb = read_length_delimited(bytes, &mut pos)?;
                let mut vp = 0usize;
                let mut vname = String::new();
                let mut vnum = 0i32;
                while vp < vb.len() {
                    let vt = decode_varint(vb, &mut vp)?;
                    match (vt >> 3, vt & 0x7) {
                        (1, 2) => {
                            vname = String::from_utf8_lossy(read_length_delimited(vb, &mut vp)?)
                                .to_string();
                        }
                        (2, 0) => vnum = decode_varint(vb, &mut vp)? as i32,
                        _ => skip_wire_field(vb, &mut vp, vt & 0x7)?,
                    }
                }
                if !vname.is_empty() {
                    ed.name_to_num.insert(vname.clone(), vnum);
                    ed.num_to_name.entry(vnum).or_insert(vname);
                }
            }
            _ => skip_wire_field(bytes, &mut pos, tag & 0x7)?,
        }
    }
    if !name.is_empty() {
        let full = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}.{name}")
        };
        schema.enums.insert(full, ed);
    }
    Ok(())
}

fn parse_message_descriptor(
    bytes: &[u8],
    prefix: &str,
    schema: &mut ProtoSchema,
) -> Result<(), String> {
    let mut pos = 0usize;
    let mut name = String::new();
    let mut fields: Vec<ProtoFieldDef> = Vec::new();
    let mut nested_msgs: Vec<Vec<u8>> = Vec::new();
    let mut nested_enums: Vec<Vec<u8>> = Vec::new();
    let mut is_map_entry = false;

    while pos < bytes.len() {
        let tag = decode_varint(bytes, &mut pos)?;
        match (tag >> 3, tag & 0x7) {
            (1, 2) => {
                name = String::from_utf8_lossy(read_length_delimited(bytes, &mut pos)?).to_string();
            }
            (2, 2) => {
                let fb = read_length_delimited(bytes, &mut pos)?;
                if let Some(f) = parse_field_descriptor(fb)? {
                    fields.push(f);
                }
            }
            (3, 2) => nested_msgs.push(read_length_delimited(bytes, &mut pos)?.to_vec()),
            (4, 2) => nested_enums.push(read_length_delimited(bytes, &mut pos)?.to_vec()),
            (7, 2) => {
                // MessageOptions.map_entry = field 7
                let ob = read_length_delimited(bytes, &mut pos)?;
                let mut op = 0usize;
                while op < ob.len() {
                    let ot = decode_varint(ob, &mut op)?;
                    match (ot >> 3, ot & 0x7) {
                        (7, 0) => is_map_entry = decode_varint(ob, &mut op)? != 0,
                        _ => skip_wire_field(ob, &mut op, ot & 0x7)?,
                    }
                }
            }
            _ => skip_wire_field(bytes, &mut pos, tag & 0x7)?,
        }
    }

    if !name.is_empty() {
        let full = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}.{name}")
        };
        for eb in nested_enums {
            parse_enum_descriptor(&eb, &full, schema)?;
        }
        for nb in nested_msgs {
            parse_message_descriptor(&nb, &full, schema)?;
        }
        schema.messages.insert(
            full.clone(),
            ProtoMessageDef {
                full_name: full,
                is_map_entry,
                fields,
            },
        );
    }
    Ok(())
}

fn parse_field_descriptor(bytes: &[u8]) -> Result<Option<ProtoFieldDef>, String> {
    let mut pos = 0usize;
    let mut name = String::new();
    let mut json_name = String::new();
    let mut number = 0u32;
    let mut label = 1i32; // LABEL_REPEATED = 3
    let mut type_id = 0i32;
    let mut type_name = String::new();

    while pos < bytes.len() {
        let tag = decode_varint(bytes, &mut pos)?;
        match (tag >> 3, tag & 0x7) {
            (1, 2) => {
                name = String::from_utf8_lossy(read_length_delimited(bytes, &mut pos)?).to_string();
            }
            (3, 0) => number = decode_varint(bytes, &mut pos)? as u32,
            (4, 0) => label = decode_varint(bytes, &mut pos)? as i32,
            (5, 0) => type_id = decode_varint(bytes, &mut pos)? as i32,
            (6, 2) => {
                type_name =
                    String::from_utf8_lossy(read_length_delimited(bytes, &mut pos)?).to_string();
            }
            (10, 2) => {
                json_name =
                    String::from_utf8_lossy(read_length_delimited(bytes, &mut pos)?).to_string();
            }
            _ => skip_wire_field(bytes, &mut pos, tag & 0x7)?,
        }
    }
    if name.is_empty() || number == 0 {
        return Ok(None);
    }
    if json_name.is_empty() {
        json_name = snake_to_camel(&name);
    }
    Ok(Some(ProtoFieldDef {
        number,
        name,
        json_name,
        field_type: ProtoType::from_descriptor_type(type_id, &type_name),
        repeated: label == 3,
        is_map: false,
        map_key_type: None,
        map_val_type: None,
    }))
}

fn parse_service_descriptor(
    bytes: &[u8],
    package: &str,
    schema: &mut ProtoSchema,
) -> Result<(), String> {
    let mut pos = 0usize;
    let mut svc_name = String::new();
    let mut raw_methods: Vec<Vec<u8>> = Vec::new();

    while pos < bytes.len() {
        let tag = decode_varint(bytes, &mut pos)?;
        match (tag >> 3, tag & 0x7) {
            (1, 2) => {
                svc_name =
                    String::from_utf8_lossy(read_length_delimited(bytes, &mut pos)?).to_string();
            }
            (2, 2) => raw_methods.push(read_length_delimited(bytes, &mut pos)?.to_vec()),
            _ => skip_wire_field(bytes, &mut pos, tag & 0x7)?,
        }
    }
    if svc_name.is_empty() {
        return Ok(());
    }
    let full_svc = if package.is_empty() {
        svc_name
    } else {
        format!("{package}.{svc_name}")
    };
    for mb in raw_methods {
        let mut mp = 0usize;
        let mut mname = String::new();
        let mut input_type = String::new();
        let mut output_type = String::new();
        let mut client_streaming = false;
        let mut server_streaming = false;
        while mp < mb.len() {
            let mt = decode_varint(&mb, &mut mp)?;
            match (mt >> 3, mt & 0x7) {
                (1, 2) => {
                    mname =
                        String::from_utf8_lossy(read_length_delimited(&mb, &mut mp)?).to_string();
                }
                (2, 2) => {
                    input_type = String::from_utf8_lossy(read_length_delimited(&mb, &mut mp)?)
                        .trim_start_matches('.')
                        .to_string();
                }
                (3, 2) => {
                    output_type = String::from_utf8_lossy(read_length_delimited(&mb, &mut mp)?)
                        .trim_start_matches('.')
                        .to_string();
                }
                (5, 0) => client_streaming = decode_varint(&mb, &mut mp)? != 0,
                (6, 0) => server_streaming = decode_varint(&mb, &mut mp)? != 0,
                _ => skip_wire_field(&mb, &mut mp, mt & 0x7)?,
            }
        }
        if !mname.is_empty() {
            let full_name = format!("{full_svc}/{mname}");
            if !schema.methods.iter().any(|m| m.full_name == full_name) {
                schema.methods.push(ProtoMethodDef {
                    service: full_svc.clone(),
                    method: mname,
                    full_name,
                    input_type,
                    output_type,
                    client_streaming,
                    server_streaming,
                });
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Dynamic JSON <-> Protobuf Wire Encoding / Decoding
// ---------------------------------------------------------------------------

pub fn encode_json_to_wire(
    val: &Value,
    msg_type: &str,
    schema: &ProtoSchema,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    encode_message_value(val, msg_type, schema, 0, &mut out)?;
    Ok(out)
}

fn encode_message_value(
    val: &Value,
    msg_type: &str,
    schema: &ProtoSchema,
    depth: usize,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    if depth >= MAX_WIRE_DEPTH {
        return Err("Protobuf 消息嵌套超过最大深度限制".to_string());
    }
    let Some(obj) = val.as_object() else {
        return Err(format!("Protobuf 消息 {msg_type} 期望 JSON 对象"));
    };
    let Some(msg) = schema.resolve_message(msg_type) else {
        // Empty payload when no schema is available (e.g. Empty message)
        return Ok(());
    };
    for field in &msg.fields {
        let Some(fv) = obj.get(&field.name).or_else(|| obj.get(&field.json_name)) else {
            continue;
        };
        if fv.is_null() {
            continue;
        }
        if field.is_map {
            let (Some(kt), Some(vt)) = (&field.map_key_type, &field.map_val_type) else {
                continue;
            };
            let Some(map_obj) = fv.as_object() else {
                continue;
            };
            for (k_str, mv) in map_obj {
                let mut entry = Vec::new();
                let k_val = match kt {
                    ProtoType::Bool => Value::Bool(k_str == "true"),
                    ProtoType::Int32
                    | ProtoType::Int64
                    | ProtoType::Sint32
                    | ProtoType::Sint64
                    | ProtoType::Sfixed32
                    | ProtoType::Sfixed64 => {
                        Value::Number(k_str.parse::<i64>().unwrap_or(0).into())
                    }
                    ProtoType::Uint32
                    | ProtoType::Uint64
                    | ProtoType::Fixed32
                    | ProtoType::Fixed64 => Value::Number(k_str.parse::<u64>().unwrap_or(0).into()),
                    _ => Value::String(k_str.clone()),
                };
                encode_single_field(1, kt, &k_val, schema, depth + 1, &mut entry)?;
                encode_single_field(2, vt, mv, schema, depth + 1, &mut entry)?;
                encode_bytes_field(field.number, &entry, out);
            }
        } else if field.repeated {
            let Some(arr) = fv.as_array() else {
                return Err(format!("字段 {} 期望 JSON 数组", field.name));
            };
            for item in arr {
                encode_single_field(
                    field.number,
                    &field.field_type,
                    item,
                    schema,
                    depth + 1,
                    out,
                )?;
            }
        } else {
            encode_single_field(field.number, &field.field_type, fv, schema, depth + 1, out)?;
        }
    }
    Ok(())
}

fn json_as_i64(v: &Value) -> i64 {
    if let Some(i) = v.as_i64() {
        i
    } else if let Some(u) = v.as_u64() {
        u as i64
    } else if let Some(f) = v.as_f64() {
        f as i64
    } else if let Some(s) = v.as_str() {
        s.trim().parse::<i64>().unwrap_or(0)
    } else {
        0
    }
}

fn json_as_u64(v: &Value) -> u64 {
    if let Some(u) = v.as_u64() {
        u
    } else if let Some(i) = v.as_i64() {
        i as u64
    } else if let Some(f) = v.as_f64() {
        f as u64
    } else if let Some(s) = v.as_str() {
        s.trim().parse::<u64>().unwrap_or(0)
    } else {
        0
    }
}

fn json_as_f64(v: &Value) -> f64 {
    if let Some(f) = v.as_f64() {
        f
    } else if let Some(s) = v.as_str() {
        s.trim().parse::<f64>().unwrap_or(0.0)
    } else {
        0.0
    }
}

fn encode_single_field(
    field_number: u32,
    ft: &ProtoType,
    v: &Value,
    schema: &ProtoSchema,
    depth: usize,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    match ft {
        ProtoType::Double => {
            encode_tag(field_number, 1, out);
            out.extend_from_slice(&json_as_f64(v).to_le_bytes());
        }
        ProtoType::Float => {
            encode_tag(field_number, 5, out);
            out.extend_from_slice(&(json_as_f64(v) as f32).to_le_bytes());
        }
        ProtoType::Int64 | ProtoType::Int32 => {
            encode_tag(field_number, 0, out);
            encode_varint(json_as_i64(v) as u64, out);
        }
        ProtoType::Uint64 | ProtoType::Uint32 => {
            encode_tag(field_number, 0, out);
            encode_varint(json_as_u64(v), out);
        }
        ProtoType::Sint32 => {
            encode_tag(field_number, 0, out);
            encode_varint(zigzag32(json_as_i64(v) as i32) as u64, out);
        }
        ProtoType::Sint64 => {
            encode_tag(field_number, 0, out);
            encode_varint(zigzag64(json_as_i64(v)), out);
        }
        ProtoType::Fixed64 => {
            encode_tag(field_number, 1, out);
            out.extend_from_slice(&json_as_u64(v).to_le_bytes());
        }
        ProtoType::Sfixed64 => {
            encode_tag(field_number, 1, out);
            out.extend_from_slice(&json_as_i64(v).to_le_bytes());
        }
        ProtoType::Fixed32 => {
            encode_tag(field_number, 5, out);
            out.extend_from_slice(&(json_as_u64(v) as u32).to_le_bytes());
        }
        ProtoType::Sfixed32 => {
            encode_tag(field_number, 5, out);
            out.extend_from_slice(&(json_as_i64(v) as i32).to_le_bytes());
        }
        ProtoType::Bool => {
            let b = v
                .as_bool()
                .unwrap_or_else(|| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("true")));
            encode_tag(field_number, 0, out);
            encode_varint(u64::from(b), out);
        }
        ProtoType::String => {
            let owned;
            let s = match v.as_str() {
                Some(s) => s,
                None => {
                    owned = v.to_string();
                    &owned
                }
            };
            encode_string_field(field_number, s, out);
        }
        ProtoType::Bytes => {
            let b64 = v.as_str().unwrap_or("");
            let decoded = base64_decode(b64).unwrap_or_else(|_| b64.as_bytes().to_vec());
            encode_bytes_field(field_number, &decoded, out);
        }
        ProtoType::Enum(en) => {
            let num = if let Some(s) = v.as_str() {
                schema
                    .resolve_enum(en)
                    .and_then(|ed| ed.name_to_num.get(s).copied())
                    .unwrap_or_else(|| s.parse::<i32>().unwrap_or(0))
            } else {
                json_as_i64(v) as i32
            };
            encode_tag(field_number, 0, out);
            encode_varint(num as i64 as u64, out);
        }
        ProtoType::Message(mn) => {
            let mut sub = Vec::new();
            encode_message_value(v, mn, schema, depth, &mut sub)?;
            encode_bytes_field(field_number, &sub, out);
        }
    }
    Ok(())
}

pub fn decode_wire_to_json(
    bytes: &[u8],
    msg_type: Option<&str>,
    schema: &ProtoSchema,
) -> Result<Value, String> {
    if let Some(mt) = msg_type
        && let Some(msg) = schema.resolve_message(mt)
    {
        return decode_typed_message(bytes, msg, schema, 0);
    }
    decode_schemaless_message(bytes, 0)
}

fn decode_typed_message(
    bytes: &[u8],
    msg: &ProtoMessageDef,
    schema: &ProtoSchema,
    depth: usize,
) -> Result<Value, String> {
    if depth >= MAX_WIRE_DEPTH {
        return Err("Protobuf 解码超过最大嵌套深度".to_string());
    }
    let field_map: HashMap<u32, &ProtoFieldDef> =
        msg.fields.iter().map(|f| (f.number, f)).collect();
    let mut obj = Map::new();
    let mut pos = 0usize;

    while pos < bytes.len() {
        let tag = decode_varint(bytes, &mut pos)?;
        let fnum = (tag >> 3) as u32;
        let wire_type = tag & 0x7;

        let Some(field) = field_map.get(&fnum).copied() else {
            let raw_val = decode_unknown_value(bytes, &mut pos, wire_type, depth)?;
            insert_or_append(&mut obj, format!("_{fnum}"), raw_val, false);
            continue;
        };

        if field.is_map && wire_type == 2 {
            let entry_bytes = read_length_delimited(bytes, &mut pos)?;
            let (Some(kt), Some(vt)) = (&field.map_key_type, &field.map_val_type) else {
                continue;
            };
            let (k_str, v_val) = decode_map_entry(entry_bytes, kt, vt, schema, depth + 1)?;
            let entry_map = obj
                .entry(field.name.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Value::Object(m) = entry_map {
                m.insert(k_str, v_val);
            }
            continue;
        }

        // Packed repeated scalar encoding (wire_type == 2 for packable scalar fields)
        if field.repeated && wire_type == 2 && field.field_type.is_packable() {
            let packed = read_length_delimited(bytes, &mut pos)?;
            let mut pp = 0usize;
            while pp < packed.len() {
                let wt = field.field_type.wire_type();
                let item =
                    decode_single_value(packed, &mut pp, wt, &field.field_type, schema, depth + 1)?;
                insert_or_append(&mut obj, field.name.clone(), item, true);
            }
            continue;
        }

        let item = decode_single_value(
            bytes,
            &mut pos,
            wire_type,
            &field.field_type,
            schema,
            depth + 1,
        )?;
        insert_or_append(&mut obj, field.name.clone(), item, field.repeated);
    }

    Ok(Value::Object(obj))
}

fn decode_map_entry(
    bytes: &[u8],
    kt: &ProtoType,
    vt: &ProtoType,
    schema: &ProtoSchema,
    depth: usize,
) -> Result<(String, Value), String> {
    let mut pos = 0usize;
    let mut key_val = Value::String(String::new());
    let mut val_val = Value::Null;
    while pos < bytes.len() {
        let tag = decode_varint(bytes, &mut pos)?;
        let fnum = tag >> 3;
        let wt = tag & 0x7;
        match fnum {
            1 => key_val = decode_single_value(bytes, &mut pos, wt, kt, schema, depth)?,
            2 => val_val = decode_single_value(bytes, &mut pos, wt, vt, schema, depth)?,
            _ => skip_wire_field(bytes, &mut pos, wt)?,
        }
    }
    let key_str = match key_val {
        Value::String(s) => s,
        other => other.to_string(),
    };
    Ok((key_str, val_val))
}

fn decode_single_value(
    bytes: &[u8],
    pos: &mut usize,
    wire_type: u64,
    ft: &ProtoType,
    schema: &ProtoSchema,
    depth: usize,
) -> Result<Value, String> {
    match (ft, wire_type) {
        (ProtoType::Double, 1) => {
            let b = read_fixed_8(bytes, pos)?;
            Ok(serde_json::json!(f64::from_le_bytes(b)))
        }
        (ProtoType::Fixed64, 1) => Ok(serde_json::json!(u64::from_le_bytes(read_fixed_8(
            bytes, pos
        )?))),
        (ProtoType::Sfixed64, 1) => Ok(serde_json::json!(i64::from_le_bytes(read_fixed_8(
            bytes, pos
        )?))),
        (ProtoType::Float, 5) => Ok(serde_json::json!(f32::from_le_bytes(read_fixed_4(
            bytes, pos
        )?))),
        (ProtoType::Fixed32, 5) => Ok(serde_json::json!(u32::from_le_bytes(read_fixed_4(
            bytes, pos
        )?))),
        (ProtoType::Sfixed32, 5) => Ok(serde_json::json!(i32::from_le_bytes(read_fixed_4(
            bytes, pos
        )?))),
        (ProtoType::Int64, 0) => Ok(serde_json::json!(decode_varint(bytes, pos)? as i64)),
        (ProtoType::Uint64, 0) => Ok(serde_json::json!(decode_varint(bytes, pos)?)),
        (ProtoType::Int32, 0) => Ok(serde_json::json!(decode_varint(bytes, pos)? as i32)),
        (ProtoType::Uint32, 0) => Ok(serde_json::json!(decode_varint(bytes, pos)? as u32)),
        (ProtoType::Sint32, 0) => Ok(serde_json::json!(unzigzag32(
            decode_varint(bytes, pos)? as u32
        ))),
        (ProtoType::Sint64, 0) => Ok(serde_json::json!(unzigzag64(decode_varint(bytes, pos)?))),
        (ProtoType::Bool, 0) => Ok(Value::Bool(decode_varint(bytes, pos)? != 0)),
        (ProtoType::Enum(en), 0) => {
            let num = decode_varint(bytes, pos)? as i32;
            if let Some(ed) = schema.resolve_enum(en)
                && let Some(name) = ed.num_to_name.get(&num)
            {
                Ok(Value::String(name.clone()))
            } else {
                Ok(serde_json::json!(num))
            }
        }
        (ProtoType::String, 2) => {
            let b = read_length_delimited(bytes, pos)?;
            Ok(Value::String(String::from_utf8_lossy(b).to_string()))
        }
        (ProtoType::Bytes, 2) => {
            let b = read_length_delimited(bytes, pos)?;
            Ok(Value::String(base64_encode(b)))
        }
        (ProtoType::Message(mn), 2) => {
            let sub = read_length_delimited(bytes, pos)?;
            if let Some(sub_msg) = schema.resolve_message(mn) {
                decode_typed_message(sub, sub_msg, schema, depth)
            } else {
                decode_schemaless_message(sub, depth)
            }
        }
        _ => decode_unknown_value(bytes, pos, wire_type, depth),
    }
}

fn read_fixed_4(bytes: &[u8], pos: &mut usize) -> Result<[u8; 4], String> {
    if bytes.len().saturating_sub(*pos) < 4 {
        return Err("Protobuf 32-bit 数据截断".to_string());
    }
    let mut arr = [0u8; 4];
    arr.copy_from_slice(&bytes[*pos..*pos + 4]);
    *pos += 4;
    Ok(arr)
}

fn read_fixed_8(bytes: &[u8], pos: &mut usize) -> Result<[u8; 8], String> {
    if bytes.len().saturating_sub(*pos) < 8 {
        return Err("Protobuf 64-bit 数据截断".to_string());
    }
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&bytes[*pos..*pos + 8]);
    *pos += 8;
    Ok(arr)
}

fn decode_unknown_value(
    bytes: &[u8],
    pos: &mut usize,
    wire_type: u64,
    depth: usize,
) -> Result<Value, String> {
    match wire_type {
        0 => Ok(serde_json::json!(decode_varint(bytes, pos)?)),
        1 => Ok(serde_json::json!(u64::from_le_bytes(read_fixed_8(
            bytes, pos
        )?))),
        5 => Ok(serde_json::json!(u32::from_le_bytes(read_fixed_4(
            bytes, pos
        )?))),
        2 => {
            let b = read_length_delimited(bytes, pos)?;
            if b.is_empty() {
                return Ok(Value::String(String::new()));
            }
            if let Ok(s) = std::str::from_utf8(b)
                && s.chars()
                    .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
            {
                return Ok(Value::String(s.to_string()));
            }
            if depth < 8
                && let Ok(sub) = decode_schemaless_message(b, depth + 1)
                && sub.as_object().is_some_and(|m| !m.is_empty())
            {
                return Ok(sub);
            }
            Ok(Value::String(base64_encode(b)))
        }
        other => Err(format!("不支持的 Protobuf wire type: {other}")),
    }
}

fn decode_schemaless_message(bytes: &[u8], depth: usize) -> Result<Value, String> {
    if depth >= MAX_WIRE_DEPTH {
        return Err("Protobuf 解码超过最大嵌套深度".to_string());
    }
    let mut obj = Map::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let tag = decode_varint(bytes, &mut pos)?;
        let fnum = tag >> 3;
        let wt = tag & 0x7;
        if fnum == 0 {
            return Err("无效的 Protobuf 字段号 0".to_string());
        }
        let val = decode_unknown_value(bytes, &mut pos, wt, depth)?;
        insert_or_append(&mut obj, fnum.to_string(), val, false);
    }
    Ok(Value::Object(obj))
}

fn insert_or_append(obj: &mut Map<String, Value>, key: String, val: Value, force_array: bool) {
    if let Some(existing) = obj.get_mut(&key) {
        if let Value::Array(arr) = existing {
            arr.push(val);
        } else {
            let prev = std::mem::replace(existing, Value::Null);
            *existing = Value::Array(vec![prev, val]);
        }
    } else if force_array {
        obj.insert(key, Value::Array(vec![val]));
    } else {
        obj.insert(key, val);
    }
}

// ---------------------------------------------------------------------------
// gRPC Length-Prefixed Framing (identity + gzip with decompression cap)
// ---------------------------------------------------------------------------

pub fn encode_grpc_frame(msg: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(5 + msg.len());
    frame.push(0u8); // uncompressed
    frame.extend_from_slice(&(msg.len() as u32).to_be_bytes());
    frame.extend_from_slice(msg);
    frame
}

pub fn decode_grpc_frames(buf: &[u8], max_bytes: usize) -> Result<Vec<Vec<u8>>, String> {
    let mut frames = Vec::new();
    let mut pos = 0usize;
    let mut total_decoded = 0usize;
    while pos < buf.len() {
        if buf.len() - pos < 5 {
            return Err("gRPC 响应帧头不完整（不足 5 字节）".to_string());
        }
        let compressed = buf[pos];
        let len =
            u32::from_be_bytes([buf[pos + 1], buf[pos + 2], buf[pos + 3], buf[pos + 4]]) as usize;
        pos += 5;
        if len > max_bytes || len > buf.len().saturating_sub(pos) {
            return Err(format!("gRPC 响应帧长度非法或超出上限: {len} 字节"));
        }
        let payload = &buf[pos..pos + len];
        pos += len;

        let msg = if compressed == 1 {
            let decoder = GzDecoder::new(payload);
            let mut out = Vec::new();
            let remaining = max_bytes.saturating_sub(total_decoded) as u64;
            decoder
                .take(remaining + 1)
                .read_to_end(&mut out)
                .map_err(|e| format!("gRPC gzip 解压失败: {e}"))?;
            if out.len() as u64 > remaining {
                return Err("gRPC gzip 解压后超出大小上限".to_string());
            }
            out
        } else {
            payload.to_vec()
        };
        total_decoded = total_decoded.saturating_add(msg.len());
        if total_decoded > max_bytes {
            return Err("gRPC 响应累计大小超出上限".to_string());
        }
        frames.push(msg);
    }
    Ok(frames)
}

pub fn grpc_status_name(code: i32) -> &'static str {
    match code {
        0 => "OK",
        1 => "CANCELLED",
        2 => "UNKNOWN",
        3 => "INVALID_ARGUMENT",
        4 => "DEADLINE_EXCEEDED",
        5 => "NOT_FOUND",
        6 => "ALREADY_EXISTS",
        7 => "PERMISSION_DENIED",
        8 => "RESOURCE_EXHAUSTED",
        9 => "FAILED_PRECONDITION",
        10 => "ABORTED",
        11 => "OUT_OF_RANGE",
        12 => "UNIMPLEMENTED",
        13 => "INTERNAL",
        14 => "UNAVAILABLE",
        15 => "DATA_LOSS",
        16 => "UNAUTHENTICATED",
        _ => "UNKNOWN_STATUS",
    }
}
