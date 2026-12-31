//! Arrays whose entries move with their comments. A comment belongs to the entry
//! on the same line or, on a line of its own, to the one right below it. One with
//! a blank line below it is a heading and stays where it is.

use toml_edit::{Array, Value};

use super::entry::raw;
use super::layout::{begins_blank, comments, split_heading};
use super::pair::settle;

const INDENT: &str = "  ";

pub struct List {
    /// Behind the bracket on the same line.
    opening: String,
    entries: Vec<Entry>,
    /// The lines below the last entry. `None` if the bracket is on the same one.
    end: Option<String>,
    /// Before a bracket on the same line.
    end_space: String,
    is_long: bool,
}

struct Entry {
    heading: String,
    /// Comments and the indentation, or the space on a shared line.
    above: String,
    has_own_line: bool,
    value: Value,
    behind: String,
}

/// What stands in one place of the new list.
pub enum Slot {
    Old(usize),
    Changed(usize, Value),
    New(Loose),
}

/// An entry outside of any list.
#[derive(Clone)]
pub struct Loose {
    pub value: Value,
    /// Whole lines without indentation.
    pub above: String,
    pub behind: String,
}

impl From<Value> for Loose {
    fn from(value: Value) -> Self {
        Self {
            value,
            above: String::new(),
            behind: String::new(),
        }
    }
}

impl List {
    pub fn read(array: &Array) -> Self {
        let mut list = Self {
            opening: String::new(),
            entries: Vec::new(),
            end: None,
            end_space: String::new(),
            is_long: false,
        };
        let mut gap = String::new();
        for value in array {
            let decor = value.decor();
            gap += raw(decor.prefix());
            let suffix = raw(decor.suffix()).to_owned();
            let lines = list.end_line(&gap);
            let has_own_line = lines.is_some();
            let gap_below = lines.unwrap_or_else(|| std::mem::take(&mut gap));
            let (heading, above) = split_heading(&gap_below);
            list.entries.push(Entry {
                heading: heading.to_owned(),
                above: above.to_owned(),
                has_own_line,
                value: value.clone().decorated("", ""),
                behind: String::new(),
            });
            gap = suffix;
        }
        gap += array.trailing().as_str().unwrap_or_default();
        list.end = list.end_line(&gap);
        if list.end.is_none() {
            list.end_space = gap;
        }
        list
    }

    /// Gives what is left of the line to whoever stands there and returns the
    /// lines after it, if there are any.
    fn end_line(&mut self, gap: &str) -> Option<String> {
        let (line, rest) = gap.split_once('\n')?;
        self.is_long = true;
        if line.contains('#') {
            let last = self.entries.last_mut();
            *last.map_or(&mut self.opening, |last| &mut last.behind) = line.trim_end().to_owned();
        }
        Some(rest.to_owned())
    }

    /// The comments behind the opening bracket, the entries with theirs, and those
    /// below the last entry. Headings count as comments of the entry below them.
    pub fn loosen(&self) -> (String, Vec<Loose>, String) {
        let mut entries: Vec<Loose> = self.entries.iter().map(Entry::loosen).collect();
        let headings = self.entries.iter().map(|entry| entry.heading.as_str());
        for (entry, heading) in entries.iter_mut().zip(headings) {
            entry.above.insert_str(0, &comments(heading));
        }
        let end = self.end.as_deref().unwrap_or_default();
        (comments(&self.opening), entries, comments(end))
    }

    /// The entry without the headings around it.
    pub fn entry(&self, index: usize) -> Loose {
        self.entries[index].loosen()
    }

    /// Without entries a list gets a line for each new one.
    pub fn write(mut self, slots: Vec<Slot>, array: &mut Array) {
        let was_empty = self.entries.is_empty();
        let is_long = self.is_long || was_empty;
        let indent = self.indent();
        let first_space = match self.entries.first() {
            Some(first) if !first.has_own_line => first.above.clone(),
            _ => String::new(),
        };
        let headings = self
            .entries
            .iter_mut()
            .map(|entry| std::mem::take(&mut entry.heading));
        let found: Vec<Option<usize>> = slots.iter().map(Slot::old).collect();
        let (headings, end_heading) = settle(headings.collect(), &found);

        let is_empty = slots.is_empty();
        let mut old: Vec<Option<Entry>> = self.entries.into_iter().map(Some).collect();
        let mut take = |index: usize| old[index].take().expect("every entry goes to one place");
        array.clear();
        let mut line = self.opening;
        for (index, (slot, heading)) in slots.into_iter().zip(headings).enumerate() {
            let entry = match slot {
                Slot::Old(old) => take(old),
                Slot::Changed(old, value) => Entry { value, ..take(old) },
                Slot::New(new) => new.indented(&indent, is_long),
            };
            let mut gap = line;
            if entry.has_own_line || !gap.is_empty() || !heading.is_empty() {
                let above = if entry.has_own_line {
                    &entry.above
                } else {
                    &indent
                };
                gap.push('\n');
                gap += &heading;
                if !heading.is_empty() && !begins_blank(above) {
                    gap.push('\n');
                }
                gap += above;
            } else if index == 0 {
                gap = first_space.clone();
            } else if entry.above.is_empty() {
                gap = " ".into();
            } else {
                gap = entry.above;
            }
            array.push_formatted(entry.value.decorated(gap, ""));
            line = entry.behind;
        }
        if was_empty && !is_empty {
            array.set_trailing_comma(true);
            self.end.get_or_insert_default();
        }
        if self.end.is_some() || !line.is_empty() || !end_heading.is_empty() {
            line.push('\n');
            line += &end_heading;
            line += &self.end.unwrap_or_default();
        } else if !is_empty {
            line = self.end_space;
        }
        array.set_trailing(line);
    }

    fn indent(&self) -> String {
        let own = self.entries.iter().find(|entry| entry.has_own_line);
        own.map_or(INDENT, |entry| {
            entry.above.rsplit('\n').next().unwrap_or_default()
        })
        .to_owned()
    }
}

impl Slot {
    fn old(&self) -> Option<usize> {
        match self {
            Self::Old(old) | Self::Changed(old, _) => Some(*old),
            Self::New(_) => None,
        }
    }
}

impl Entry {
    fn loosen(&self) -> Loose {
        Loose {
            value: self.value.clone(),
            above: comments(&self.above),
            behind: self.behind.clone(),
        }
    }
}

impl Loose {
    fn indented(self, indent: &str, is_long: bool) -> Entry {
        let mut above: String = self
            .above
            .lines()
            .map(|line| format!("{indent}{line}\n"))
            .collect();
        let has_own_line = is_long || !above.is_empty();
        if has_own_line {
            above += indent;
        }
        Entry {
            heading: String::new(),
            above,
            has_own_line,
            value: self.value.decorated("", ""),
            behind: self.behind,
        }
    }
}
