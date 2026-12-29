//! Pure, zero-dependency, unit-tested UX helper utilities for WePost:
//! - Response search matching (case-sensitive, wildcard/regex-lite, match stepping)
//! - JSONPath resolution at cursor line
//! - Inline timestamp / JWT payload inspector
//! - HTTP status code Chinese semantic hints
//! - JSON syntax validation
//! - Smart URL percent-encoding toggle
//! - Fuzzy + Chinese pinyin-initial search matching

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    pub line_idx: usize,
    pub byte_start: usize,
    pub byte_end: usize,
}

#[derive(Debug, Clone, Default)]
pub struct RespSearchResult {
    pub matches: Vec<SearchMatch>,
    pub invalid_regex: bool,
}

/// Find all matches of `query` across `lines`, supporting case-sensitivity and
/// lightweight regex/wildcard matching (`.*`, `.`, `^`, `$`, `\d`, `\w`, `|`).
pub fn find_resp_matches(
    lines: &[String],
    query: &str,
    case_sensitive: bool,
    use_regex: bool,
) -> RespSearchResult {
    if query.is_empty() {
        return RespSearchResult::default();
    }
    if use_regex {
        // Validate balanced brackets/parens for user feedback
        let mut paren = 0i32;
        let mut bracket = 0i32;
        let mut esc = false;
        for ch in query.chars() {
            if esc {
                esc = false;
                continue;
            }
            match ch {
                '\\' => esc = true,
                '(' => paren += 1,
                ')' => paren -= 1,
                '[' => bracket += 1,
                ']' => bracket -= 1,
                _ => {}
            }
            if paren < 0 || bracket < 0 {
                return RespSearchResult {
                    matches: Vec::new(),
                    invalid_regex: true,
                };
            }
        }
        if paren != 0 || bracket != 0 || esc {
            return RespSearchResult {
                matches: Vec::new(),
                invalid_regex: true,
            };
        }
    }

    let mut matches = Vec::new();
    let alts: Vec<&str> = if use_regex {
        query.split('|').filter(|s| !s.is_empty()).collect()
    } else {
        vec![query]
    };

    for (line_idx, line) in lines.iter().enumerate() {
        if !use_regex {
            find_literal_in_line(line, query, case_sensitive, line_idx, &mut matches);
        } else {
            for alt in &alts {
                find_regex_lite_in_line(line, alt, case_sensitive, line_idx, &mut matches);
                if matches.len() >= 10_000 {
                    break;
                }
            }
        }
        if matches.len() >= 10_000 {
            break;
        }
    }
    RespSearchResult {
        matches,
        invalid_regex: false,
    }
}

fn find_literal_in_line(
    line: &str,
    query: &str,
    case_sensitive: bool,
    line_idx: usize,
    out: &mut Vec<SearchMatch>,
) {
    if case_sensitive {
        let mut start = 0;
        while let Some(pos) = line[start..].find(query) {
            let abs = start + pos;
            out.push(SearchMatch {
                line_idx,
                byte_start: abs,
                byte_end: abs + query.len(),
            });
            start = abs + query.len().max(1);
            if out.len() >= 10_000 {
                return;
            }
        }
    } else if query.is_ascii() {
        let lb = line.as_bytes();
        let nb = query.as_bytes();
        let nlen = nb.len();
        if nlen > lb.len() {
            return;
        }
        let mut i = 0;
        while i + nlen <= lb.len() {
            if lb[i..i + nlen].eq_ignore_ascii_case(nb) {
                out.push(SearchMatch {
                    line_idx,
                    byte_start: i,
                    byte_end: i + nlen,
                });
                i += nlen;
                if out.len() >= 10_000 {
                    return;
                }
            } else {
                i += 1;
            }
        }
    } else {
        let q_chars: Vec<char> = query.to_lowercase().chars().collect();
        let l_chars: Vec<(usize, char)> = line.char_indices().collect();
        if q_chars.len() > l_chars.len() {
            return;
        }
        let mut i = 0;
        while i + q_chars.len() <= l_chars.len() {
            let matched = (0..q_chars.len()).all(|k| {
                l_chars[i + k]
                    .1
                    .to_lowercase()
                    .next()
                    .is_some_and(|c| c == q_chars[k])
            });
            if matched {
                let byte_start = l_chars[i].0;
                let last_idx = i + q_chars.len() - 1;
                let byte_end = l_chars[last_idx].0 + l_chars[last_idx].1.len_utf8();
                out.push(SearchMatch {
                    line_idx,
                    byte_start,
                    byte_end,
                });
                i += q_chars.len();
                if out.len() >= 10_000 {
                    return;
                }
            } else {
                i += 1;
            }
        }
    }
}

#[derive(Clone)]
enum RxTok {
    Any,
    Digit,
    Word,
    Space,
    Lit(char),
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
}

fn tok_matches(tok: &RxTok, ch: char, case_sensitive: bool) -> bool {
    match tok {
        RxTok::Any => true,
        RxTok::Digit => ch.is_ascii_digit(),
        RxTok::Word => ch.is_alphanumeric() || ch == '_',
        RxTok::Space => ch.is_whitespace(),
        RxTok::Lit(expected) => {
            if case_sensitive {
                ch == *expected
            } else {
                ch.to_lowercase().eq(expected.to_lowercase())
            }
        }
        RxTok::Class { negated, ranges } => {
            let cmp = if case_sensitive {
                ch
            } else {
                ch.to_lowercase().next().unwrap_or(ch)
            };
            let hit = ranges.iter().any(|&(lo, hi)| {
                let (a, b) = if case_sensitive {
                    (lo, hi)
                } else {
                    (
                        lo.to_lowercase().next().unwrap_or(lo),
                        hi.to_lowercase().next().unwrap_or(hi),
                    )
                };
                cmp >= a && cmp <= b
            });
            if *negated { !hit } else { hit }
        }
    }
}

fn find_regex_lite_in_line(
    line: &str,
    pat: &str,
    case_sensitive: bool,
    line_idx: usize,
    out: &mut Vec<SearchMatch>,
) {
    let anchored_start = pat.starts_with('^');
    let anchored_end = pat.ends_with('$');
    let inner = pat
        .strip_prefix('^')
        .unwrap_or(pat)
        .strip_suffix('$')
        .unwrap_or(pat.strip_prefix('^').unwrap_or(pat));

    // Parse simple tokens (including `[a-z]` / `[^...]`) with optional quantifier (*, +, ?, {n})
    let mut seq: Vec<(RxTok, usize, usize)> = Vec::new();
    let pchars: Vec<char> = inner.chars().collect();
    let mut pi = 0;
    while pi < pchars.len() {
        let tok = if pchars[pi] == '[' {
            if let Some(rel_end) = pchars[pi + 1..].iter().position(|&c| c == ']') {
                let mut ci = pi + 1;
                let end_idx = pi + 1 + rel_end;
                let negated = ci < end_idx && pchars[ci] == '^';
                if negated {
                    ci += 1;
                }
                let mut ranges = Vec::new();
                while ci < end_idx {
                    if ci + 2 < end_idx && pchars[ci + 1] == '-' {
                        ranges.push((pchars[ci], pchars[ci + 2]));
                        ci += 3;
                    } else {
                        ranges.push((pchars[ci], pchars[ci]));
                        ci += 1;
                    }
                }
                pi = end_idx;
                RxTok::Class { negated, ranges }
            } else {
                RxTok::Lit('[')
            }
        } else if pchars[pi] == '\\' && pi + 1 < pchars.len() {
            pi += 1;
            match pchars[pi] {
                'd' => RxTok::Digit,
                'w' => RxTok::Word,
                's' => RxTok::Space,
                c => RxTok::Lit(c),
            }
        } else if pchars[pi] == '.' {
            RxTok::Any
        } else {
            RxTok::Lit(pchars[pi])
        };
        pi += 1;
        let (min_r, max_r) = if pi < pchars.len() && pchars[pi] == '*' {
            pi += 1;
            (0, usize::MAX)
        } else if pi < pchars.len() && pchars[pi] == '+' {
            pi += 1;
            (1, usize::MAX)
        } else if pi < pchars.len() && pchars[pi] == '?' {
            pi += 1;
            (0, 1)
        } else if pi < pchars.len() && pchars[pi] == '{' {
            if let Some(rel_end) = pchars[pi + 1..].iter().position(|&c| c == '}') {
                let num_s: String = pchars[pi + 1..pi + 1 + rel_end].iter().collect();
                if let Ok(n) = num_s.parse::<usize>() {
                    pi += rel_end + 2;
                    (n, n)
                } else {
                    (1, 1)
                }
            } else {
                (1, 1)
            }
        } else {
            (1, 1)
        };
        seq.push((tok, min_r, max_r));
    }
    if seq.is_empty() {
        return;
    }

    let lchars: Vec<(usize, char)> = line.char_indices().collect();

    // Bounded-step backtracker prevents catastrophic ReDoS on pathological patterns like `(a+)+$`
    const MAX_RX_STEPS: usize = 20_000;
    fn match_at(
        lchars: &[(usize, char)],
        pos: usize,
        seq: &[(RxTok, usize, usize)],
        si: usize,
        case_sensitive: bool,
        anchored_end: bool,
        steps: &mut usize,
    ) -> Option<usize> {
        *steps += 1;
        if *steps > MAX_RX_STEPS {
            return None;
        }
        if si == seq.len() {
            if anchored_end && pos != lchars.len() {
                return None;
            }
            return Some(pos);
        }
        let (ref tok, min_r, max_r) = seq[si];
        let mut count = 0usize;
        let mut cur = pos;
        let cap = max_r.min(lchars.len().saturating_sub(pos));
        while count < cap && tok_matches(tok, lchars[cur].1, case_sensitive) {
            cur += 1;
            count += 1;
        }
        for try_c in (min_r..=count).rev() {
            if *steps > MAX_RX_STEPS {
                return None;
            }
            if let Some(end_pos) = match_at(
                lchars,
                pos + try_c,
                seq,
                si + 1,
                case_sensitive,
                anchored_end,
                steps,
            ) {
                return Some(end_pos);
            }
        }
        None
    }

    let start_limit = if anchored_start { 1 } else { lchars.len() };
    let mut i = 0;
    let mut steps = 0usize;
    while i < start_limit && steps <= MAX_RX_STEPS {
        if let Some(end_i) = match_at(
            &lchars,
            i,
            &seq,
            0,
            case_sensitive,
            anchored_end,
            &mut steps,
        ) && end_i > i
        {
            let byte_start = lchars[i].0;
            let byte_end = lchars[end_i - 1].0 + lchars[end_i - 1].1.len_utf8();
            out.push(SearchMatch {
                line_idx,
                byte_start,
                byte_end,
            });
            i = end_i;
            if out.len() >= 10_000 {
                return;
            }
        } else {
            i += 1;
        }
    }
}

/// Step match index forward or backward with wrap-around.
pub fn step_match_index(current: usize, total: usize, forward: bool) -> usize {
    if total == 0 {
        return 0;
    }
    if forward {
        (current + 1) % total
    } else if current == 0 {
        total - 1
    } else {
        current - 1
    }
}

/// Compute an approximate JSONPath (e.g. `$.baseAccountVO.roleVO.rolename` or `$.items[2].id`)
/// for a given 0-based line index in pretty-printed JSON.
pub fn jsonpath_at_line(lines: &[String], target_line: usize) -> Option<String> {
    if lines.is_empty() || target_line >= lines.len() {
        return None;
    }
    #[derive(Clone)]
    enum Container {
        Obj(Option<String>),
        Arr(usize),
    }

    fn extract_leading_key(trimmed: &str) -> Option<String> {
        if !trimmed.starts_with('"') {
            return None;
        }
        let bytes = trimmed.as_bytes();
        let mut i = 1;
        while i < bytes.len() {
            if bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            if bytes[i] == b'"' {
                let rest = trimmed[i + 1..].trim_start();
                if rest.starts_with(':') {
                    return Some(trimmed[1..i].to_string());
                }
                return None;
            }
            i += 1;
        }
        None
    }

    let mut stack: Vec<Container> = Vec::new();
    let mut current_key: Option<String> = None;

    for (idx, raw) in lines.iter().enumerate().take(target_line + 1) {
        let t = raw.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with('}') || t.starts_with(']') {
            stack.pop();
            if idx == target_line {
                current_key = None;
                break;
            }
            if let Some(Container::Arr(n)) = stack.last_mut()
                && t.ends_with(',')
            {
                *n += 1;
            }
            continue;
        }

        let key = extract_leading_key(t);
        if idx == target_line {
            current_key = key;
            break;
        }

        if let Some(ref k) = key
            && let Some(Container::Obj(slot)) = stack.last_mut()
        {
            *slot = Some(k.clone());
        }

        let opens_obj = t.ends_with('{');
        let opens_arr = t.ends_with('[');
        if opens_obj {
            stack.push(Container::Obj(None));
        } else if opens_arr {
            stack.push(Container::Arr(0));
        } else if let Some(Container::Arr(n)) = stack.last_mut()
            && t.ends_with(',')
        {
            *n += 1;
        }
    }

    let mut path = String::from("$");
    for frame in &stack {
        match frame {
            Container::Obj(Some(k)) => {
                if k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    path.push('.');
                    path.push_str(k);
                } else {
                    path.push_str(&format!("[\"{k}\"]"));
                }
            }
            Container::Obj(None) => {}
            Container::Arr(n) => {
                path.push_str(&format!("[{n}]"));
            }
        }
    }
    if let Some(k) = current_key {
        if k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            path.push('.');
            path.push_str(&k);
        } else {
            path.push_str(&format!("[\"{k}\"]"));
        }
    }
    Some(path)
}

/// Inspect a JSON line for Unix timestamps (10 or 13 digits) or JWT strings,
/// returning a concise human-readable hint if recognized.
pub fn inspect_json_line_insight(line: &str) -> Option<String> {
    let trimmed = line.trim().trim_end_matches(',');
    let val_part = trimmed
        .split_once(':')
        .map(|(_, v)| v.trim())
        .unwrap_or(trimmed);

    // 1. JWT detection using wepost::toolbox::decode_jwt
    let unquoted = val_part.trim_matches('"');
    let parts: Vec<&str> = unquoted.split('.').collect();
    if parts.len() == 3
        && parts[0].starts_with("eyJ")
        && parts[1].starts_with("eyJ")
        && let Ok((_hdr, payload_str)) = wepost::toolbox::decode_jwt(unquoted)
        && let Ok(json) = serde_json::from_str::<serde_json::Value>(&payload_str)
        && let Some(obj) = json.as_object()
    {
        let mut summary = Vec::new();
        for k in ["sub", "iss", "name", "role", "exp"] {
            if let Some(v) = obj.get(k) {
                if k == "exp"
                    && let Some(ts) = v.as_i64()
                {
                    summary.push(format!("exp={}", format_unix_secs_utc8(ts)));
                } else {
                    summary.push(format!("{k}={}", v.to_string().trim_matches('"')));
                }
            }
        }
        if !summary.is_empty() {
            return Some(format!("JWT · {}", summary.join(" · ")));
        }
    }

    // 2. Numeric Unix timestamp (10-digit seconds or 13-digit milliseconds)
    if let Ok(num) = unquoted.parse::<i64>() {
        if (1_000_000_000..=4_102_444_800).contains(&num) {
            return Some(format!("时间戳(s) · {}", format_unix_secs_utc8(num)));
        }
        if (1_000_000_000_000..=4_102_444_800_000).contains(&num) {
            return Some(format!(
                "时间戳(ms) · {}",
                format_unix_secs_utc8(num / 1000)
            ));
        }
    }

    None
}

/// Zero-dependency Howard Hinnant civil-from-days timestamp formatter with configurable UTC offset (#133, #286).
fn format_unix_secs_with_offset(secs: i64, offset_secs: i64) -> String {
    let adjusted = secs + offset_secs;
    let days = adjusted.div_euclid(86_400);
    let rem = adjusted.rem_euclid(86_400);
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
}

/// Format Unix timestamp showing both local (UTC+8 default) and UTC representations (#133, #286).
fn format_unix_secs_utc8(secs: i64) -> String {
    format!(
        "{} Local ({}Z)",
        format_unix_secs_with_offset(secs, 8 * 3600),
        format_unix_secs_with_offset(secs, 0).replace(' ', "T")
    )
}

/// Concise Chinese semantic hint for standard HTTP status codes.
pub fn http_status_hint(status: u16) -> &'static str {
    match status {
        200 => "请求成功，服务器已正常返回数据",
        201 => "资源创建成功",
        202 => "请求已接收，正在后台异步处理",
        204 => "请求成功，无返回正文",
        301 => "永久重定向，目标地址已迁移",
        302 => "临时重定向（常见于登录态跳转）",
        304 => "资源未修改，命中缓存",
        400 => "请求参数或 JSON 格式有误，请检查入参",
        401 => "未认证或 Token 已过期，请检查鉴权/Cookie",
        403 => "无权访问该资源，请检查账号权限或网关白名单",
        404 => "接口路径不存在或资源未找到",
        405 => "HTTP 方法不被允许（如 GET/POST 不匹配）",
        408 => "请求超时，服务端未及时收到完整请求",
        409 => "资源状态冲突（如重复提交或版本冲突）",
        413 => "请求体过大，超出网关/服务端限制",
        415 => "不支持的 Content-Type，请检查请求头",
        422 => "语义校验失败，请检查必填字段或格式约束",
        429 => "触发限流，请稍后重试",
        500 => "服务端内部异常，请查看后端日志",
        502 => "网关错误，上游服务无响应或返回异常",
        503 => "服务暂时不可用或正在重启维护",
        504 => "网关超时，上游服务响应过慢",
        _ if (200..300).contains(&status) => "请求成功",
        _ if (300..400).contains(&status) => "重定向响应",
        _ if (400..500).contains(&status) => "客户端请求错误",
        _ if status >= 500 => "服务端错误",
        _ => "信息性响应",
    }
}

/// Validate JSON text and return `(1-based line, 1-based col, message)` if invalid.
/// Tolerates `{{templateVar}}` placeholders with same-length substitution to preserve column numbers.
pub fn validate_json_syntax(body: &str) -> Option<(usize, usize, String)> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut sanitized = String::with_capacity(body.len());
    let chars: Vec<char> = body.chars().collect();
    let mut i = 0;
    let mut in_str = false;
    let mut escaped = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            sanitized.push(c);
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            sanitized.push(c);
            i += 1;
            continue;
        }
        if c == '{'
            && i + 1 < chars.len()
            && chars[i + 1] == '{'
            && let Some(end) = (i + 2..chars.len().saturating_sub(1))
                .find(|&j| chars[j] == '}' && chars[j + 1] == '}')
        {
            let span_len = (end + 2) - i;
            sanitized.push('0');
            for _ in 1..span_len {
                sanitized.push(' ');
            }
            i = end + 2;
            continue;
        }
        sanitized.push(c);
        i += 1;
    }
    match serde_json::from_str::<serde_json::Value>(&sanitized) {
        Ok(_) => None,
        Err(err) => Some((err.line(), err.column(), err.to_string())),
    }
}

/// Toggle URL query percent-encoding:
/// - If query contains `%XX`, decode it to readable UTF-8 (e.g. Chinese params).
/// - Otherwise, percent-encode non-ASCII / space characters in the query string.
pub fn toggle_url_percent_encoding(url: &str) -> String {
    let Some((base, query)) = url.split_once('?') else {
        return url.to_string();
    };
    let has_pct = query.as_bytes().windows(3).any(|w| {
        w[0] == b'%' && (w[1] as char).is_ascii_hexdigit() && (w[2] as char).is_ascii_hexdigit()
    });
    if has_pct {
        let mut out = Vec::with_capacity(query.len());
        let bytes = query.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%'
                && i + 2 < bytes.len()
                && let (Some(h), Some(l)) = (
                    (bytes[i + 1] as char).to_digit(16),
                    (bytes[i + 2] as char).to_digit(16),
                )
            {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
            out.push(bytes[i]);
            i += 1;
        }
        let decoded = String::from_utf8_lossy(&out);
        format!("{base}?{decoded}")
    } else {
        let mut encoded = String::with_capacity(query.len() + 16);
        for ch in query.chars() {
            if ch.is_ascii_alphanumeric()
                || matches!(
                    ch,
                    '-' | '_' | '.' | '~' | '=' | '&' | '{' | '}' | ':' | '/'
                )
            {
                encoded.push(ch);
            } else {
                let mut buf = [0u8; 4];
                for &b in ch.encode_utf8(&mut buf).as_bytes() {
                    encoded.push_str(&format!("%{b:02X}"));
                }
            }
        }
        format!("{base}?{encoded}")
    }
}

/// Fuzzy + Chinese pinyin-initial matcher for sidebar search.
pub fn matches_fuzzy_or_pinyin(text: &str, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let t_lower = text.to_lowercase();
    if t_lower.contains(&q) || is_subsequence(&t_lower, &q) {
        return true;
    }
    if q.is_ascii() {
        let initials: String = text
            .chars()
            .filter_map(|c| {
                if c.is_ascii_alphanumeric() {
                    Some(c.to_ascii_lowercase())
                } else {
                    cjk_pinyin_initial(c)
                }
            })
            .collect();
        if initials.contains(&q) || is_subsequence(&initials, &q) {
            return true;
        }
    }
    false
}

fn is_subsequence(haystack: &str, needle: &str) -> bool {
    let mut n_iter = needle.chars();
    let mut cur = match n_iter.next() {
        Some(c) => c,
        None => return true,
    };
    for h in haystack.chars() {
        if h == cur {
            match n_iter.next() {
                Some(next) => cur = next,
                None => return true,
            }
        }
    }
    false
}

fn cjk_pinyin_initial(c: char) -> Option<char> {
    match c {
        '安' | '按' => Some('a'),
        '报' | '保' | '备' | '本' | '编' | '表' | '部' | '补' | '白' => Some('b'),
        '查' | '差' | '产' | '常' | '车' | '成' | '乘' | '出' | '创' | '存' | '参' | '操'
        | '测' => Some('c'),
        '打' | '大' | '代' | '单' | '导' | '登' | '底' | '地' | '电' | '订' | '定' | '动'
        | '兜' | '对' | '多' | '档' => Some('d'),
        '二' => Some('e'),
        '发' | '返' | '方' | '访' | '分' | '服' | '付' | '附' => Some('f'),
        '改' | '个' | '更' | '工' | '公' | '功' | '供' | '购' | '关' | '管' | '规' | '国'
        | '过' => Some('g'),
        '航' | '号' | '合' | '核' | '黑' | '候' | '后' | '户' | '化' | '换' | '回' | '会'
        | '获' | '货' => Some('h'),
        '机' | '基' | '级' | '集' | '计' | '记' | '加' | '家' | '价' | '检' | '建' | '交'
        | '角' | '接' | '结' | '解' | '金' | '进' | '经' | '警' | '旧' | '据' => {
            Some('j')
        }
        '开' | '看' | '考' | '客' | '空' | '控' | '口' | '扣' | '快' | '款' => Some('k'),
        '来' | '老' | '类' | '离' | '理' | '历' | '立' | '联' | '列' | '流' | '录' | '旅'
        | '绿' => Some('l'),
        '码' | '买' | '满' | '门' | '免' | '面' | '民' | '名' | '明' | '模' | '默' | '目' => {
            Some('m')
        }
        '内' | '能' | '年' => Some('n'),
        '批' | '票' | '品' | '平' | '评' | '配' | '排' => Some('p'),
        '企' | '启' | '签' | '前' | '钱' | '请' | '清' | '权' | '全' | '确' | '取' | '去' => {
            Some('q')
        }
        '人' | '认' | '任' | '日' | '入' => Some('r'),
        '三' | '删' | '商' | '上' | '设' | '审' | '生' | '省' | '射' | '失' | '时' | '实'
        | '使' | '事' | '市' | '收' | '手' | '授' | '数' | '刷' | '税' | '司' | '私' | '搜'
        | '算' | '锁' | '所' | '梳' => Some('s'),
        '台' | '态' | '提' | '体' | '天' | '条' | '跳' | '贴' | '通' | '同' | '统' | '头'
        | '图' | '推' | '退' => Some('t'),
        '外' | '完' | '网' | '微' | '维' | '未' | '位' | '文' | '问' | '我' | '无' | '物'
        | '务' => Some('w'),
        '息' | '系' | '下' | '先' | '显' | '限' | '线' | '现' | '详' | '项' | '消' | '销'
        | '小' | '效' | '协' | '写' | '新' | '信' | '星' | '行' | '修' | '需' | '选' | '学'
        | '询' => Some('x'),
        '压' | '验' | '业' | '页' | '一' | '移' | '已' | '异' | '易' | '意' | '银' | '引'
        | '隐' | '印' | '应' | '映' | '用' | '优' | '邮' | '油' | '游' | '有' | '余' | '预'
        | '域' | '员' | '原' | '源' | '远' | '月' | '云' | '运' => Some('y'),
        '再' | '在' | '载' | '暂' | '增' | '站' | '账' | '找' | '照' | '折' | '者' | '真'
        | '正' | '证' | '政' | '支' | '知' | '直' | '职' | '值' | '指' | '制' | '质' | '置'
        | '中' | '终' | '重' | '主' | '注' | '助' | '转' | '装' | '状' | '追' | '准' | '资'
        | '子' | '自' | '字' | '总' | '租' | '组' | '最' | '作' | '座' => Some('z'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resp_search_supports_case_and_regex_and_stepping() {
        let lines = vec![
            "\"Account\": \"Alice\"".to_string(),
            "\"accountId\": 822".to_string(),
            "\"email\": \"alice@example.com\"".to_string(),
        ];
        let ci = find_resp_matches(&lines, "account", false, false);
        assert_eq!(ci.matches.len(), 2);
        let cs = find_resp_matches(&lines, "Account", true, false);
        assert_eq!(cs.matches.len(), 1);
        assert_eq!(cs.matches[0].line_idx, 0);

        let rx = find_resp_matches(&lines, r"\d{3}", false, true);
        assert_eq!(rx.matches.len(), 1);
        assert_eq!(rx.matches[0].line_idx, 1);

        let bad = find_resp_matches(&lines, "[unclosed", false, true);
        assert!(bad.invalid_regex);

        assert_eq!(step_match_index(0, 3, true), 1);
        assert_eq!(step_match_index(2, 3, true), 0);
        assert_eq!(step_match_index(0, 3, false), 2);
    }

    #[test]
    fn jsonpath_at_line_tracks_nested_objects_and_arrays() {
        let lines: Vec<String> = r#"{
  "baseAccountVO": {
    "roleVO": {
      "rolename": "admin"
    },
    "items": [
      {
        "id": 1
      },
      {
        "id": 2
      }
    ]
  }
}"#
        .lines()
        .map(str::to_string)
        .collect();
        assert_eq!(
            jsonpath_at_line(&lines, 3).as_deref(),
            Some("$.baseAccountVO.roleVO.rolename")
        );
        assert_eq!(
            jsonpath_at_line(&lines, 10).as_deref(),
            Some("$.baseAccountVO.items[1].id")
        );
    }

    #[test]
    fn inspects_timestamp_and_jwt() {
        let ts_hint = inspect_json_line_insight("  \"createdAt\": 1700000000000,").unwrap();
        assert!(ts_hint.starts_with("时间戳(ms) · 2023-11-"));

        let header = wepost::toolbox::base64_encode(br#"{"alg":"HS256","typ":"JWT"}"#)
            .trim_end_matches('=')
            .replace('+', "-")
            .replace('/', "_");
        let payload = wepost::toolbox::base64_encode(br#"{"sub":"u123","role":"admin"}"#)
            .trim_end_matches('=')
            .replace('+', "-")
            .replace('/', "_");
        let jwt_line = format!("  \"token\": \"{header}.{payload}.sig\"");
        let jwt_hint = inspect_json_line_insight(&jwt_line).unwrap();
        assert!(jwt_hint.contains("sub=u123"));
        assert!(jwt_hint.contains("role=admin"));
    }

    #[test]
    fn toggles_url_percent_encoding_roundtrip() {
        let raw = "https://api.example.com/sync?dxId=替换成DXID&ok=1";
        let enc = toggle_url_percent_encoding(raw);
        assert!(enc.contains("%E6%9B%BF"));
        assert_eq!(toggle_url_percent_encoding(&enc), raw);
    }

    #[test]
    fn fuzzy_and_pinyin_initial_matching_works() {
        assert!(matches_fuzzy_or_pinyin("订单查询", "ddcx"));
        assert!(matches_fuzzy_or_pinyin("查账号部门映射", "czhbmys"));
        assert!(matches_fuzzy_or_pinyin("getUserDeptInfo", "gudi"));
        assert!(!matches_fuzzy_or_pinyin("订单查询", "zzzz"));
    }

    #[test]
    fn json_syntax_validator_handles_templates_and_errors() {
        assert!(validate_json_syntax(r#"{"id": {{userId}}, "name": "ok"}"#).is_none());
        let err = validate_json_syntax("{\n  \"a\": 1,\n}").unwrap();
        assert_eq!(err.0, 3);
    }
}
