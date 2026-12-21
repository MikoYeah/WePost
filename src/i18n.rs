/// Lightweight Chinese / English localization helper for WePost.
pub fn tr<'a>(lang: &str, zh: &'a str, en: &'a str) -> &'a str {
    if lang == "en" {
        en
    } else {
        zh
    }
}
