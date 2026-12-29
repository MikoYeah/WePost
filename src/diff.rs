//! Structural JSON semantic diff + line-oriented text diff for Response Diff
//! and History Snapshot comparison.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffLineKind {
    Unchanged,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub left_line: Option<usize>,
    pub right_line: Option<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonChangeKind {
    Added,
    Removed,
    Changed,
    TypeChanged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonDiffItem {
    pub path: String,
    pub kind: JsonChangeKind,
    pub left: Option<String>,
    pub right: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResponseDiffReport {
    pub is_json_semantic: bool,
    pub json_changes: Vec<JsonDiffItem>,
    pub truncated: bool,
    pub text_lines: Vec<DiffLine>,
    pub added_count: usize,
    pub removed_count: usize,
    pub unchanged_count: usize,
}

/// Computes a semantic JSON diff when both sides are valid JSON, alongside a line diff.
pub fn diff_responses(left: &str, right: &str) -> ResponseDiffReport {
    diff_responses_with_ignore(left, right, &[])
}

/// Computes a semantic JSON diff while ignoring any paths/field names listed in `ignore_fields`.
pub fn diff_responses_with_ignore(
    left: &str,
    right: &str,
    ignore_fields: &[String],
) -> ResponseDiffReport {
    let mut json_changes = Vec::new();
    let mut truncated = false;
    let mut is_json_semantic = false;
    let (norm_left, norm_right) = if let (Ok(lv), Ok(rv)) = (
        serde_json::from_str::<Value>(left),
        serde_json::from_str::<Value>(right),
    ) {
        is_json_semantic = true;
        diff_json_values(
            "$",
            &lv,
            &rv,
            &mut json_changes,
            &mut truncated,
            ignore_fields,
            0,
        );
        (
            serde_json::to_string_pretty(&lv).unwrap_or_else(|_| left.to_string()),
            serde_json::to_string_pretty(&rv).unwrap_or_else(|_| right.to_string()),
        )
    } else {
        (left.to_string(), right.to_string())
    };

    let text_lines = diff_text_lines(&norm_left, &norm_right);
    let added_count = text_lines
        .iter()
        .filter(|l| l.kind == DiffLineKind::Added)
        .count();
    let removed_count = text_lines
        .iter()
        .filter(|l| l.kind == DiffLineKind::Removed)
        .count();
    let unchanged_count = text_lines
        .iter()
        .filter(|l| l.kind == DiffLineKind::Unchanged)
        .count();

    ResponseDiffReport {
        is_json_semantic,
        json_changes,
        truncated,
        text_lines,
        added_count,
        removed_count,
        unchanged_count,
    }
}

fn json_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn diff_json_values(
    path: &str,
    left: &Value,
    right: &Value,
    out: &mut Vec<JsonDiffItem>,
    truncated: &mut bool,
    ignore_fields: &[String],
    depth: usize,
) {
    if depth > 64 || left == right {
        return;
    }
    if out.len() >= 1000 {
        *truncated = true;
        return;
    }
    match (left, right) {
        (Value::Object(lm), Value::Object(rm)) => {
            let mut keys: Vec<&String> = lm.keys().chain(rm.keys()).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                if ignore_fields.iter().any(|ig| ig == k || ig == path) {
                    continue;
                }
                let child_path = if k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    format!("{path}.{k}")
                } else {
                    format!("{path}[\"{k}\"]")
                };
                if ignore_fields.iter().any(|ig| ig == &child_path) {
                    continue;
                }
                match (lm.get(k), rm.get(k)) {
                    (Some(lv), Some(rv)) => diff_json_values(
                        &child_path,
                        lv,
                        rv,
                        out,
                        truncated,
                        ignore_fields,
                        depth + 1,
                    ),
                    (Some(lv), None) => out.push(JsonDiffItem {
                        path: child_path,
                        kind: JsonChangeKind::Removed,
                        left: Some(lv.to_string()),
                        right: None,
                    }),
                    (None, Some(rv)) => out.push(JsonDiffItem {
                        path: child_path,
                        kind: JsonChangeKind::Added,
                        left: None,
                        right: Some(rv.to_string()),
                    }),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(la), Value::Array(ra)) => {
            let max_len = la.len().max(ra.len()).min(2000);
            for i in 0..max_len {
                let child_path = format!("{path}[{i}]");
                match (la.get(i), ra.get(i)) {
                    (Some(lv), Some(rv)) => diff_json_values(
                        &child_path,
                        lv,
                        rv,
                        out,
                        truncated,
                        ignore_fields,
                        depth + 1,
                    ),
                    (Some(lv), None) => out.push(JsonDiffItem {
                        path: child_path,
                        kind: JsonChangeKind::Removed,
                        left: Some(lv.to_string()),
                        right: None,
                    }),
                    (None, Some(rv)) => out.push(JsonDiffItem {
                        path: child_path,
                        kind: JsonChangeKind::Added,
                        left: None,
                        right: Some(rv.to_string()),
                    }),
                    (None, None) => {}
                }
            }
        }
        _ => {
            let kind = if json_type_name(left) != json_type_name(right) {
                JsonChangeKind::TypeChanged
            } else {
                JsonChangeKind::Changed
            };
            out.push(JsonDiffItem {
                path: path.to_string(),
                kind,
                left: Some(left.to_string()),
                right: Some(right.to_string()),
            });
        }
    }
}

/// Computes a bounded LCS line diff (falls back to linear streaming diff above 1,500 lines to stay fast).
pub fn diff_text_lines(left: &str, right: &str) -> Vec<DiffLine> {
    let a: Vec<&str> = left.lines().collect();
    let b: Vec<&str> = right.lines().collect();
    let n = a.len();
    let m = b.len();

    // Trim common prefix & suffix for speed
    let mut prefix = 0usize;
    while prefix < n && prefix < m && a[prefix] == b[prefix] {
        prefix += 1;
    }
    let mut suffix = 0usize;
    while suffix < (n - prefix) && suffix < (m - prefix) && a[n - 1 - suffix] == b[m - 1 - suffix] {
        suffix += 1;
    }

    let mut out = Vec::with_capacity(n.max(m));
    for (i, line) in a.iter().enumerate().take(prefix) {
        out.push(DiffLine {
            kind: DiffLineKind::Unchanged,
            left_line: Some(i + 1),
            right_line: Some(i + 1),
            text: (*line).to_string(),
        });
    }

    let mid_a = &a[prefix..n - suffix];
    let mid_b = &b[prefix..m - suffix];

    if mid_a.len().saturating_mul(mid_b.len()) <= 400_000 {
        // Exact DP LCS over the changed window
        let la = mid_a.len();
        let lb = mid_b.len();
        let mut dp = vec![vec![0u32; lb + 1]; la + 1];
        for i in (0..la).rev() {
            for j in (0..lb).rev() {
                dp[i][j] = if mid_a[i] == mid_b[j] {
                    dp[i + 1][j + 1] + 1
                } else {
                    dp[i + 1][j].max(dp[i][j + 1])
                };
            }
        }
        let (mut i, mut j) = (0usize, 0usize);
        while i < la && j < lb {
            if mid_a[i] == mid_b[j] {
                out.push(DiffLine {
                    kind: DiffLineKind::Unchanged,
                    left_line: Some(prefix + i + 1),
                    right_line: Some(prefix + j + 1),
                    text: mid_a[i].to_string(),
                });
                i += 1;
                j += 1;
            } else if dp[i + 1][j] >= dp[i][j + 1] {
                out.push(DiffLine {
                    kind: DiffLineKind::Removed,
                    left_line: Some(prefix + i + 1),
                    right_line: None,
                    text: mid_a[i].to_string(),
                });
                i += 1;
            } else {
                out.push(DiffLine {
                    kind: DiffLineKind::Added,
                    left_line: None,
                    right_line: Some(prefix + j + 1),
                    text: mid_b[j].to_string(),
                });
                j += 1;
            }
        }
        while i < la {
            out.push(DiffLine {
                kind: DiffLineKind::Removed,
                left_line: Some(prefix + i + 1),
                right_line: None,
                text: mid_a[i].to_string(),
            });
            i += 1;
        }
        while j < lb {
            out.push(DiffLine {
                kind: DiffLineKind::Added,
                left_line: None,
                right_line: Some(prefix + j + 1),
                text: mid_b[j].to_string(),
            });
            j += 1;
        }
    } else {
        for (i, line) in mid_a.iter().enumerate() {
            out.push(DiffLine {
                kind: DiffLineKind::Removed,
                left_line: Some(prefix + i + 1),
                right_line: None,
                text: (*line).to_string(),
            });
        }
        for (j, line) in mid_b.iter().enumerate() {
            out.push(DiffLine {
                kind: DiffLineKind::Added,
                left_line: None,
                right_line: Some(prefix + j + 1),
                text: (*line).to_string(),
            });
        }
    }

    for k in 0..suffix {
        let li = n - suffix + k;
        let ri = m - suffix + k;
        out.push(DiffLine {
            kind: DiffLineKind::Unchanged,
            left_line: Some(li + 1),
            right_line: Some(ri + 1),
            text: a[li].to_string(),
        });
    }
    out
}

pub fn format_unified_diff(report: &ResponseDiffReport) -> String {
    let mut out = String::new();
    for line in &report.text_lines {
        let prefix = match line.kind {
            DiffLineKind::Unchanged => ' ',
            DiffLineKind::Added => '+',
            DiffLineKind::Removed => '-',
        };
        out.push(prefix);
        out.push_str(&line.text);
        out.push('\n');
    }
    out
}

/// Inline character-level diff spans `(prefix_eq, left_mid, right_mid, suffix_eq)` for side-by-side highlighting (#191, #281).
pub fn compute_inline_char_diff(left: &str, right: &str) -> (String, String, String, String) {
    let lc: Vec<char> = left.chars().collect();
    let rc: Vec<char> = right.chars().collect();
    let mut pre = 0usize;
    while pre < lc.len() && pre < rc.len() && lc[pre] == rc[pre] {
        pre += 1;
    }
    let mut suf = 0usize;
    while suf < lc.len() - pre
        && suf < rc.len() - pre
        && lc[lc.len() - 1 - suf] == rc[rc.len() - 1 - suf]
    {
        suf += 1;
    }
    let prefix: String = lc[..pre].iter().collect();
    let suffix: String = lc[lc.len() - suf..].iter().collect();
    let l_mid: String = lc[pre..lc.len() - suf].iter().collect();
    let r_mid: String = rc[pre..rc.len() - suf].iter().collect();
    (prefix, l_mid, r_mid, suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_json_diff_detects_added_removed_and_changed() {
        let a = r#"{"id":1,"status":"pending","tags":["a","b"],"legacy":true}"#;
        let b = r#"{"id":1,"status":"paid","tags":["a","c"],"amount":99.5}"#;
        let rep = diff_responses(a, b);
        assert!(rep.is_json_semantic);
        assert!(
            rep.json_changes
                .iter()
                .any(|c| c.path == "$.status" && c.kind == JsonChangeKind::Changed)
        );
        assert!(
            rep.json_changes
                .iter()
                .any(|c| c.path == "$.legacy" && c.kind == JsonChangeKind::Removed)
        );
        assert!(
            rep.json_changes
                .iter()
                .any(|c| c.path == "$.amount" && c.kind == JsonChangeKind::Added)
        );
        assert!(
            rep.json_changes
                .iter()
                .any(|c| c.path == "$.tags[1]" && c.kind == JsonChangeKind::Changed)
        );
    }

    #[test]
    fn text_diff_handles_plain_lines() {
        let rep = diff_responses("line1\nline2\nline3\n", "line1\nline2-mod\nline3\nline4\n");
        assert!(!rep.is_json_semantic);
        assert_eq!(rep.removed_count, 1);
        assert_eq!(rep.added_count, 2);
        assert_eq!(rep.unchanged_count, 2);
    }
}
