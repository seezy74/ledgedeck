//! Single entries of a section, written in any of the forms that TOML has.

use toml_edit::{InlineTable, Item, Key, RawString, Table, Value};

use super::layout::{Kept, begins_blank, split_heading};

/// Text on one line, whatever is in it. As the line ends of a file may be
/// replaced, none of them can be part of a text.
pub fn text(text: &str) -> Value {
    if !text.contains(char::is_control) {
        return text.into();
    }
    let mut literal = String::from("\"");
    for character in text.chars() {
        match character {
            '"' | '\\' => literal.extend(['\\', character]),
            '\n' => literal.push_str("\\n"),
            '\t' => literal.push_str("\\t"),
            control if control.is_control() => {
                literal.push_str(&format!("\\u{:04X}", u32::from(control)));
            }
            other => literal.push(other),
        }
    }
    literal.push('"');
    literal.parse().unwrap_or_else(|_| text.into())
}

pub fn list(texts: &[String]) -> Value {
    Value::Array(texts.iter().map(|entry| text(entry)).collect())
}

/// Unlike `Item::get_mut` this does not create what is missing.
pub fn get_mut<'a>(section: &'a mut Item, name: &str) -> Option<&'a mut Item> {
    section.as_table_like_mut()?.get_mut(name)
}

/// Enters the value, at the end if there is none yet. Comments around the
/// previous one stay.
pub fn set(section: &mut Item, name: &str, mut value: Value) {
    if let Some(item) = get_mut(section, name) {
        if let Some(old) = item.as_value() {
            *value.decor_mut() = old.decor().clone();
        }
        *item = Item::Value(value);
    } else if let Some(table) = section.as_table_mut() {
        table.insert(name, Item::Value(value));
    } else if let Some(table) = section.as_inline_table_mut() {
        let space = take_end_space(table);
        table.insert(name, value);
        put_end_space(table, space);
    }
}

/// Removes the entry and the comments right above it. Headings further up stay.
pub fn remove(section: &mut Item, name: &str, kept: &mut Kept) {
    if let Some(table) = section.as_table_mut() {
        remove_from_table(table, name, kept);
    } else if let Some(table) = section.as_inline_table_mut() {
        let space = take_end_space(table);
        table.remove(name);
        put_end_space(table, space);
    }
}

fn remove_from_table(table: &mut Table, name: &str, kept: &mut Kept) {
    let Some(index) = table.iter().position(|(key, _)| key == name) else {
        return;
    };
    let Some((key, item)) = table.remove_entry(name) else {
        return;
    };
    let heading = headings(&key, &item);
    if heading.is_empty() {
        return;
    }
    match table.iter_mut().nth(index) {
        Some((mut key, Item::Value(_))) => {
            let above = raw(key.leaf_decor().prefix()).to_owned();
            let blank = if begins_blank(&above) { "" } else { "\n" };
            key.leaf_decor_mut()
                .set_prefix(format!("{heading}{blank}{above}"));
        }
        _ => kept.push_str(&heading),
    }
}

/// Of the entry itself or, if it consists of dotted keys, of all of them.
fn headings(key: &Key, item: &Item) -> String {
    match item.as_table() {
        Some(table) => {
            let entries = table.iter().map(|(name, item)| (table.key(name), item));
            entries
                .filter_map(|(key, item)| Some(headings(key?, item)))
                .collect()
        }
        None => split_heading(raw(key.leaf_decor().prefix())).0.to_owned(),
    }
}

/// Puts an entry in the place of another one, with the comments around that one.
pub fn replace(section: &mut Item, old: &str, new: &str, value: Value) {
    set(section, old, value);
    let rename = |key: Key| {
        if key.get() != old {
            return key;
        }
        Key::new(new)
            .with_leaf_decor(key.leaf_decor().clone())
            .with_dotted_decor(key.dotted_decor().clone())
    };
    // There is no way to insert in the middle, so all of them go once around.
    if let Some(table) = section.as_table_mut() {
        for name in names(table.iter().map(|(name, _)| name)) {
            if let Some((key, item)) = table.remove_entry(&name) {
                table.insert_formatted(&rename(key), item);
            }
        }
    } else if let Some(table) = section.as_inline_table_mut() {
        for name in names(table.iter().map(|(name, _)| name)) {
            if let Some((key, value)) = table.remove_entry(&name) {
                table.insert_formatted(&rename(key), value);
            }
        }
    }
}

fn names<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    names.map(str::to_owned).collect()
}

/// The names of all entries in the order of the file.
pub fn names_in(section: &Item) -> Vec<String> {
    let table = section.as_table_like();
    table.map_or_else(Vec::new, |table| names(table.iter().map(|(name, _)| name)))
}

/// What stands above an entry.
pub fn above<'a>(section: &'a Item, name: &str) -> &'a str {
    let key = match section {
        Item::Table(table) => table.key(name),
        Item::Value(Value::InlineTable(table)) => table.key(name),
        _ => None,
    };
    raw(key.and_then(|key| key.leaf_decor().prefix()))
}

pub fn raw(text: Option<&RawString>) -> &str {
    text.and_then(RawString::as_str).unwrap_or_default()
}

/// The space before the closing brace belongs to the last value.
fn take_end_space(table: &mut InlineTable) -> Option<String> {
    let (_, last) = table.iter_mut().last()?;
    let space = raw(last.decor().suffix()).to_owned();
    if !space.trim().is_empty() {
        return None;
    }
    last.decor_mut().set_suffix("");
    Some(space)
}

fn put_end_space(table: &mut InlineTable, space: Option<String>) {
    if let (Some(space), Some((_, last))) = (space, table.iter_mut().last()) {
        last.decor_mut().set_suffix(space);
    }
}
