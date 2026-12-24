/// Lightweight Chinese / English localization helper for WePost.
pub fn tr<'a>(lang: &str, zh: &'a str, en: &'a str) -> &'a str {
    if lang == "en" {
        en
    } else {
        zh
    }
}

/// Translates common runtime toast messages when the user selects English UI (`en`).
pub fn translate_toast(lang: &str, msg: &str) -> String {
    if lang != "en" {
        return msg.to_string();
    }
    match msg {
        "已保存" => "Saved".to_string(),
        "已保存并关闭标签" => "Saved and closed tab".to_string(),
        "已复制响应体到剪贴板" => "Response body copied to clipboard".to_string(),
        "已复制插件参数 JSON" => "Plugin params JSON copied".to_string(),
        "已复制 cURL 命令" => "cURL command copied".to_string(),
        "已复制选中内容" => "Selection copied".to_string(),
        "已格式化参数 JSON" => "Params JSON formatted".to_string(),
        "已展开顶层集合" => "Expanded top-level collections".to_string(),
        "已折叠全部目录" => "Collapsed all folders".to_string(),
        "已清空历史记录" => "History cleared".to_string(),
        "已重命名接口" => "Request renamed".to_string(),
        "已恢复刚关闭的标签页" => "Reopened last closed tab".to_string(),
        "已开启截屏脱敏模式" => "Privacy mask enabled".to_string(),
        "已退出截屏脱敏模式" => "Privacy mask disabled".to_string(),
        "已开启 W3C traceparent 链路追踪头自动注入" => "W3C traceparent auto-injection enabled".to_string(),
        "已关闭 traceparent 自动注入" => "W3C traceparent auto-injection disabled".to_string(),
        "已反转义嵌套 JSON" => "Unescaped nested JSON".to_string(),
        "已移除 JAR 依赖" => "JAR dependency removed".to_string(),
        "已移动节点" => "Item moved".to_string(),
        "当前未打开任何接口" => "No active request open".to_string(),
        "已自动解析 cURL 并填充当前请求" => "Parsed cURL and populated request".to_string(),
        other => other.to_string(),
    }
}
