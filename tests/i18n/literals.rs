//! The string literals of Rust code, without a compiler.

use std::fs;
use std::path::Path;

/// Those of all files in this directory with the path of the file. What only
/// tests see does not count.
pub fn now(directory: &str) -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    let mut open = vec![root.join(directory)];
    while let Some(path) = open.pop() {
        if path.is_dir() {
            open.extend(
                fs::read_dir(path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let name = path.strip_prefix(root).unwrap().to_str().unwrap();
            let code = fs::read_to_string(&path).unwrap();
            let texts = literals(&code)
                .into_iter()
                .map(|text| (name.to_owned(), text));
            found.extend(texts);
        }
    }
    found.sort();
    found
}

/// In their order, with their escapes resolved.
fn literals(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = code;
    let mut depth = 0_usize;
    // Where the module with the tests began.
    let mut tests = None;
    let mut before = ' ';
    while let Some(char) = rest.chars().next() {
        let mut length = char.len_utf8();
        if rest.starts_with("//") {
            length = rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("/*") {
            length = rest.find("*/").unwrap() + 2;
        } else if let Some(item) = rest.strip_prefix("#[cfg(test)]") {
            // A single function ends with a brace as well.
            let ends_first = item.find(';') < item.find('{') && item.contains(';');
            if tests.is_none() && !ends_first {
                tests = Some(depth);
            }
            length = "#[cfg(test)]".len();
        } else if let Some((text, end)) = literal(rest, before) {
            if tests.is_none() {
                found.push(text);
            }
            length = end;
        } else if char == '\'' {
            length = character(rest);
        } else if char == '{' {
            depth += 1;
        } else if char == '}' {
            depth -= 1;
            if tests == Some(depth) {
                tests = None;
            }
        }
        before = rest[..length].chars().last().unwrap();
        rest = &rest[length..];
    }
    found
}

/// The literal at the beginning of the code, and where it ends.
fn literal(code: &str, before: char) -> Option<(String, usize)> {
    if let Some(text) = code.strip_prefix('"') {
        let mut escaped = false;
        let end = text.find(|char| {
            let ends = char == '"' && !escaped;
            escaped = char == '\\' && !escaped;
            ends
        });
        let end = end.unwrap();
        return Some((unescape(&text[..end]), end + 2));
    }
    if before.is_alphanumeric() || before == '_' {
        return None;
    }
    let raw = code.strip_prefix("br").or_else(|| code.strip_prefix('r'))?;
    let hashes = raw.len() - raw.trim_start_matches('#').len();
    let text = raw[hashes..].strip_prefix('"')?;
    let end = text.find(&format!("\"{}", "#".repeat(hashes))).unwrap();
    let start = code.len() - text.len();
    Some((text[..end].to_owned(), start + end + 1 + hashes))
}

/// The length of a character literal, or of the sign of a lifetime.
fn character(code: &str) -> usize {
    let inner = &code[1..];
    if inner.starts_with('\\') {
        return 3 + inner[2..].find('\'').unwrap() + 1;
    }
    let length = inner.chars().next().unwrap().len_utf8();
    if inner[length..].starts_with('\'') {
        length + 2
    } else {
        1
    }
}

fn unescape(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        plain.push_str(&rest[..at]);
        let escape = rest[at + 1..].chars().next().unwrap();
        rest = &rest[at + 1 + escape.len_utf8()..];
        match escape {
            'n' => plain.push('\n'),
            'r' => plain.push('\r'),
            't' => plain.push('\t'),
            '0' => plain.push('\0'),
            '\n' => rest = rest.trim_start(),
            'x' => {
                plain.push(char::from(u8::from_str_radix(&rest[..2], 16).unwrap()));
                rest = &rest[2..];
            }
            'u' => {
                let end = rest.find('}').unwrap();
                let code = u32::from_str_radix(&rest[1..end], 16).unwrap();
                plain.push(char::from_u32(code).unwrap());
                rest = &rest[end + 1..];
            }
            other => plain.push(other),
        }
    }
    plain + rest
}

#[test]
fn literals_are_found_wherever_they_are() {
    let code = r##"
        //! "comment"
        fn a<'a>(b: &'a str) { b"bytes"; '"'; '\''; '\u{e4}'; "ä\n\"b\" \
            c\u{e4}"; r#"raw "1""#; br"2"; bar"3"; }
        #[cfg(test)]
        use std::fmt;
        fn b() { "after use" }
        #[cfg(test)]
        mod tests { fn c() { "test" } }
        fn d() { "last" }
    "##;
    let expected = [
        "bytes",
        "ä\n\"b\" cä",
        "raw \"1\"",
        "2",
        "3",
        "after use",
        "last",
    ];
    assert_eq!(literals(code), expected);
}
