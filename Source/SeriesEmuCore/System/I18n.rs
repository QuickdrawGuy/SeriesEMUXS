pub const LANGUAGE_TAGS: &[&str] = &["en"];

pub fn initialize(_tag: Option<&str>) {}

pub fn set_language(_tag: Option<&str>) {}

pub fn language() -> &'static str {
    "en"
}

pub fn language_tag(_s: &str) -> Option<&'static str> {
    Some("en")
}

pub fn language_name(_tag: &str) -> Option<&'static str> {
    Some("English")
}

pub fn lookup(_key: &str) -> Option<&'static str> {
    None
}

pub fn text<'a>(key: &'a str) -> &'a str {
    key
}

pub fn format(key: &'static str, args: &[&dyn std::fmt::Display]) -> String {
    if args.is_empty() {
        return key.to_owned();
    }
    let mut out = String::from(key);
    for a in args {
        out.push(' ');
        out.push_str(&a.to_string());
    }
    out
}

pub fn char_width(c: char) -> usize {
    if c.is_control() { 0 } else { 1 }
}

pub fn display_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}
