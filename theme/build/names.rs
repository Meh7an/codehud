//! Rust names for token paths and design file values.

const KEYWORDS: [&str; 51] = [
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// Whether `text` is lowercase kebab-case: ASCII lowercase letters and digits in words joined by
/// single hyphens.
pub(crate) fn is_kebab(text: &str) -> bool {
    text.split('-')
        .all(|word| !word.is_empty() && word.bytes().all(is_lower_alphanumeric))
}

fn is_lower_alphanumeric(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit()
}

/// The Rust field name for a token or group name: hyphens become underscores, a leading digit
/// gets an underscore before it and a keyword one after it.
pub(crate) fn field_name(segment: &str) -> String {
    let name = segment.replace('-', "_");
    if name.starts_with(|first: char| first.is_ascii_digit()) {
        format!("_{name}")
    } else {
        unkeyword(name)
    }
}

/// The snake_case name for a camelCase word, such as `show_inside` for `showInside`; `None`
/// unless the word is ASCII letters and digits that start with a lowercase letter.
pub(crate) fn snake_case(word: &str) -> Option<String> {
    if !word.starts_with(|first: char| first.is_ascii_lowercase())
        || !word
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
    {
        return None;
    }
    let mut name = String::new();
    for character in word.chars() {
        if character.is_ascii_uppercase() {
            name.push('_');
        }
        name.push(character.to_ascii_lowercase());
    }
    Some(name)
}

/// `name` with an underscore after it when it is a keyword.
pub(crate) fn unkeyword(name: String) -> String {
    if KEYWORDS.contains(&name.as_str()) {
        format!("{name}_")
    } else {
        name
    }
}

/// The Rust type or variant name for words joined by hyphens or spaces, such as `tone-and-rings`
/// or `Phosphor`; `None` when the result would not be a type name.
pub(crate) fn pascal_case(text: &str) -> Option<String> {
    let name = capitalize_words(text)?;
    starts_type_name(&name).then_some(name)
}

/// The struct name of a token group: its path's names in PascalCase, such as `ColorStatusNeeds`.
pub(crate) fn struct_name(group: &str) -> Option<String> {
    let name = group
        .split('.')
        .map(capitalize_words)
        .collect::<Option<String>>()?;
    starts_type_name(&name).then_some(name)
}

fn capitalize_words(text: &str) -> Option<String> {
    let mut name = String::new();
    for word in text.split(['-', ' ']) {
        let mut characters = word.chars();
        let first = characters.next()?;
        if !word
            .chars()
            .all(|character| character.is_ascii_alphanumeric())
        {
            return None;
        }
        name.push(first.to_ascii_uppercase());
        name.extend(characters);
    }
    Some(name)
}

fn starts_type_name(name: &str) -> bool {
    name.starts_with(|first: char| first.is_ascii_uppercase()) && name != "Self"
}
