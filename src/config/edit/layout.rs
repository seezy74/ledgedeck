//! The file as a row of units: what stands above the first section, every page,
//! every key and every other section. Units that are not touched keep their
//! text byte for byte, as only the others go through the TOML library.
//!
//! What stands between two units is divided like this:
//!
//! - Comments right below a unit, with a blank line after them, belong to it.
//!   Such are fields that have been commented out.
//! - Comments right above a unit belong to it.
//! - Everything else, such as a heading between blank lines, belongs to nobody
//!   and stays in its place whatever happens to the units around it. So does the
//!   first block of comments in the file, even right above a unit.

use toml_edit::{Document, DocumentMut, Item, RawString, Table, TomlError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Entries above the first section.
    Root,
    /// The section of a page without its keys, unless they are written inline.
    Page,
    /// A key with everything that belongs to it.
    Key,
    Discord,
    Home,
    Names,
}

#[derive(Debug, Clone)]
pub struct Unit {
    pub kind: Kind,
    /// Belongs to nobody.
    pub heading: String,
    /// Blank lines and comments of this unit.
    pub above: String,
    text: String,
    pub below: String,
    /// Nothing but the header of the file has been above it.
    first: bool,
}

pub struct Layout {
    header: String,
    pub units: Vec<Unit>,
    /// Behind the last unit.
    pub end: String,
    begins_blank: bool,
}

/// Comments that are to be kept although the entry below them is removed.
pub type Kept = String;

impl Unit {
    /// A new section.
    pub fn new(kind: Kind, text: String) -> Self {
        Self {
            kind,
            heading: String::new(),
            above: "\n".into(),
            text,
            below: String::new(),
            first: false,
        }
    }

    /// Lets `change` work on this part of the file as if it were all of it.
    pub fn edit(&mut self, change: impl FnOnce(&mut Item, &mut Kept)) -> Result<(), TomlError> {
        let mut document: DocumentMut = self.text.parse()?;
        let mut kept = Kept::new();
        change(document.as_item_mut(), &mut kept);
        document.set_trailing(kept + document.trailing().as_str().unwrap_or_default());
        self.text = document.to_string();
        Ok(())
    }

    /// Adds whole lines of comments right above the unit.
    pub fn note(&mut self, comments: &str) {
        let line = self.above.rfind('\n').map_or(0, |end| end + 1);
        self.above.insert_str(line, comments);
    }

    pub fn read<T>(&self, read: impl FnOnce(&Item) -> T) -> Result<T, TomlError> {
        let document: DocumentMut = self.text.parse()?;
        Ok(read(document.as_item()))
    }
}

impl Layout {
    /// The text has to end with a line end if there is any.
    pub fn parse(text: &str) -> Result<Self, TomlError> {
        let document = Document::parse(text)?;
        let headers = headers(document.as_table());
        let last = document.trailing().span();
        let end = last.map_or(text.len(), |span| span.start);

        let mut layout = Self {
            header: String::new(),
            units: Vec::new(),
            end: text[end..].to_owned(),
            begins_blank: begins_blank(text),
        };
        let first = headers.first().map_or(end, |header| header.above);
        let root = &text[..first];
        if !root.is_empty() {
            let above: usize = lines(root)
                .take_while(|line| is_blank(line) || is_comment(line))
                .map(str::len)
                .sum();
            let (header, _) = split_header(&root[..above]);
            layout.header = header.to_owned();
            let mut unit = Unit::new(Kind::Root, root[header.len()..].to_owned());
            unit.above.clear();
            layout.units.push(unit);
        }

        // The unit that ends where the next gap begins.
        let mut current = 0;
        let ends = headers.iter().skip(1).map(|next| next.above).chain([end]);
        for (header, end) in headers.iter().zip(ends) {
            let gap = &text[header.above..header.start];
            let own = &text[header.start..end];
            let Some(kind) = header.kind else {
                // The action of the last key, in a section of its own.
                let key = layout.units.iter().rposition(|unit| unit.kind == Kind::Key);
                let Some(key) = key else { continue };
                if key != current {
                    let (below, rest) = split_below(gap);
                    layout.units[current].below = below.to_owned();
                    let below = std::mem::take(&mut layout.units[key].below);
                    layout.units[key].text += &(below + rest);
                } else {
                    layout.units[key].text += gap;
                }
                layout.units[key].text += own;
                current = key;
                continue;
            };
            let first = layout.units.is_empty();
            let mut unit = Unit::new(kind, own.to_owned());
            unit.first = first;
            let rest = if first {
                let (header, rest) = split_header(gap);
                layout.header = header.to_owned();
                rest
            } else {
                let (below, rest) = split_below(gap);
                layout.units[current].below = below.to_owned();
                rest
            };
            let (heading, above) = split_heading(rest);
            unit.heading = heading.to_owned();
            unit.above = above.to_owned();
            layout.units.push(unit);
            current = layout.units.len() - 1;
        }
        if let Some(unit) = layout.units.get_mut(current) {
            // Without a blank line there is nothing else it could belong to.
            let has_blank = lines(&layout.end).any(is_blank);
            let below = match split_below(&layout.end) {
                (below, _) if has_blank => below.len(),
                _ => layout.end.len(),
            };
            let end = layout.end.split_off(below);
            unit.below = std::mem::replace(&mut layout.end, end);
        }
        Ok(layout)
    }

    pub fn find(&mut self, kind: Kind) -> Option<&mut Unit> {
        self.units.iter_mut().find(|unit| unit.kind == kind)
    }

    /// Entries above the first section, if one of them has this name.
    pub fn root_with(&mut self, entry: &str) -> Option<&mut Unit> {
        self.find(Kind::Root)
            .filter(|root| root.read(|root| root.get(entry).is_some()) == Ok(true))
    }

    pub fn remove(&mut self, kind: Kind) {
        if let Some(index) = self.units.iter().position(|unit| unit.kind == kind) {
            let heading = self.units.remove(index).heading;
            let next = self.units.get_mut(index);
            next.map_or(&mut self.end, |unit| &mut unit.heading)
                .insert_str(0, &heading);
        }
    }
}

impl std::fmt::Display for Layout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut text = self.header.clone();
        // Whether the last line is a comment that does not belong to what follows.
        let mut comment = false;
        let mut push = |part: &str, needs_blank: bool| {
            let part = if text.is_empty() && !self.begins_blank {
                &part[blank_lines(part)..]
            } else {
                part
            };
            if needs_blank && !part.is_empty() && !text.is_empty() && !begins_blank(part) {
                text.push('\n');
            }
            text.push_str(part);
        };
        for (index, unit) in self.units.iter().enumerate() {
            push(&unit.heading, comment);
            comment |= !unit.heading.is_empty();
            let own = format!("{}{}", unit.above, unit.text);
            let below_header = index == 0 && !unit.first && !unit.above.is_empty();
            push(&own, comment || below_header || unit.first && index > 0);
            push(&unit.below, false);
            comment = !unit.below.is_empty();
        }
        push(&self.end, comment);
        f.write_str(&text)
    }
}

struct Header {
    /// `None` for the action of a key.
    kind: Option<Kind>,
    /// Where the comments and blank lines above it begin.
    above: usize,
    start: usize,
}

fn headers(root: &Table) -> Vec<Header> {
    let mut headers = Vec::new();
    let mut add = |item: Option<&Table>, kind: Option<Kind>| {
        // Neither dotted keys nor sections that are only named by others.
        if let Some(table) = item
            && !table.is_implicit()
            && let Some(span) = table.span()
        {
            let above = table.decor().prefix().and_then(RawString::span);
            headers.push(Header {
                kind,
                above: above.map_or(span.start, |above| above.start),
                start: span.start,
            });
        }
    };
    let tables = |table: &Table, name: &str| {
        let tables = table.get(name).and_then(Item::as_array_of_tables);
        tables.map(|tables| tables.iter().cloned().collect::<Vec<_>>())
    };
    for page in tables(root, "page").unwrap_or_default() {
        add(Some(&page), Some(Kind::Page));
        for key in tables(&page, "key").unwrap_or_default() {
            add(Some(&key), Some(Kind::Key));
            add(key.get("action").and_then(Item::as_table), None);
        }
    }
    add(
        root.get("discord").and_then(Item::as_table),
        Some(Kind::Discord),
    );
    let home = root.get("home").and_then(Item::as_table);
    add(home, Some(Kind::Home));
    let names = home.and_then(|home| home.get("names"));
    add(names.and_then(Item::as_table), Some(Kind::Names));
    headers.sort_by_key(|header| header.start);
    headers
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive('\n')
}

fn is_blank(line: &str) -> bool {
    line.ends_with('\n') && line.trim().is_empty()
}

fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

pub fn begins_blank(text: &str) -> bool {
    lines(text).next().is_some_and(is_blank)
}

fn blank_lines(text: &str) -> usize {
    lines(text)
        .take_while(|line| is_blank(line))
        .map(str::len)
        .sum()
}

/// Only the comments of a text, one on each line and without indentation.
pub fn comments(text: &str) -> String {
    let comments = lines(text).filter(|line| is_comment(line));
    comments.map(|line| format!("{}\n", line.trim())).collect()
}

/// Up to the first blank line. Without one everything belongs to what follows.
fn split_below(gap: &str) -> (&str, &str) {
    let mut length = 0;
    for line in lines(gap) {
        if is_blank(line) {
            return gap.split_at(length);
        }
        length += line.len();
    }
    ("", gap)
}

/// Up to the last comment that has a blank line below it.
pub fn split_heading(gap: &str) -> (&str, &str) {
    let (mut length, mut comment, mut heading) = (0, 0, 0);
    for line in lines(gap) {
        length += line.len();
        if is_comment(line) {
            comment = length;
        } else if is_blank(line) {
            heading = comment;
        }
    }
    gap.split_at(heading)
}

/// The first block of comments and every heading below it.
fn split_header(gap: &str) -> (&str, &str) {
    let blank = blank_lines(gap);
    let block: usize = lines(&gap[blank..])
        .take_while(|line| is_comment(line))
        .map(str::len)
        .sum();
    let (heading, _) = split_heading(gap);
    gap.split_at(if block == 0 {
        0
    } else {
        heading.len().max(blank + block)
    })
}
