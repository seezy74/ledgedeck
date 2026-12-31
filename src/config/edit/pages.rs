//! `[[page]]` and `[[page.key]]`, or the same as inline tables.

use toml_edit::{Array, Item, TomlError, Value};

use super::entry::{above, get_mut, list, raw, remove, replace, set, text};
use super::layout::{Kept, Kind, Layout, Unit, comments, split_heading};
use super::list::{List, Loose, Slot};
use super::pair::{Fits, pair, pair_by_place, settle};
use crate::config::{Action, Key, Page};

/// Which old page and which old key every new one continues.
pub struct Plan {
    pub pages: Vec<Option<usize>>,
    /// The page and the place on it.
    pub keys: Vec<Vec<Option<(usize, usize)>>>,
}

impl Plan {
    /// Equal content counts most. A key is found on every page, but first on its
    /// own one. After that comes what is mostly equal, and at last the place.
    pub fn new(before: &[Page], after: &[Page]) -> Self {
        let in_place = |new: usize, old: usize| new == old && after[new] == before[old];
        let equal = |new: usize, old: usize| after[new] == before[old];
        let same_name = |new: usize, old: usize| after[new].name == before[old].name;
        let same_keys = |new: usize, old: usize| {
            !after[new].keys.is_empty() && after[new].keys == before[old].keys
        };
        let steps: [Fits; 4] = [&in_place, &equal, &same_name, &same_keys];
        let mut pages = pair(after.len(), before.len(), &steps);
        pair_by_place(&mut pages, before.len());

        let (olds, news) = (places(before), places(after));
        let new_key = |new: usize| &after[news[new].0].keys[news[new].1];
        let old_key = |old: usize| &before[olds[old].0].keys[olds[old].1];
        let same_page = |new: usize, old: usize| pages[news[new].0] == Some(olds[old].0);
        let equal = |new: usize, old: usize| new_key(new) == old_key(old);
        // Then only `hold` is different.
        let twin = |new: usize, old: usize| parts_in_common(new_key(new), old_key(old)) == 3;
        let alike = |new: usize, old: usize| parts_in_common(new_key(new), old_key(old)) == 2;
        let steps: [Fits; 7] = [
            &|new, old| same_page(new, old) && news[new].1 == olds[old].1 && equal(new, old),
            &|new, old| same_page(new, old) && equal(new, old),
            &equal,
            &|new, old| same_page(new, old) && twin(new, old),
            &twin,
            &|new, old| same_page(new, old) && alike(new, old),
            &alike,
        ];
        let found = pair(news.len(), olds.len(), &steps);

        let mut keys: Vec<Vec<Option<(usize, usize)>>> = Vec::new();
        let mut rest = found.as_slice();
        for page in after {
            let (own, others) = rest.split_at(page.keys.len());
            keys.push(own.iter().map(|old| old.map(|old| olds[old])).collect());
            rest = others;
        }
        for (page, keys) in pages.iter().zip(&mut keys) {
            let Some(page) = *page else { continue };
            // Those that have gone to other pages are not free any more.
            let mut places = own_places(keys, page);
            pair_by_place(&mut places, before[page].keys.len());
            for (key, place) in keys.iter_mut().zip(places) {
                let place = place.map(|place| (page, place));
                if key.is_none() && !found.iter().flatten().any(|&old| Some(olds[old]) == place) {
                    *key = place;
                }
            }
        }
        Self { pages, keys }
    }

    /// Nothing is new, gone or somewhere else.
    fn is_in_place(&self, before: &[Page]) -> bool {
        self.pages.iter().copied().eq((0..before.len()).map(Some))
            && self
                .keys
                .iter()
                .zip(before)
                .enumerate()
                .all(|(page, (keys, before))| {
                    let places = (0..before.keys.len()).map(|key| Some((page, key)));
                    keys.iter().copied().eq(places)
                })
    }
}

fn places(pages: &[Page]) -> Vec<(usize, usize)> {
    let keys =
        |(page, content): (usize, &Page)| (0..content.keys.len()).map(move |key| (page, key));
    pages.iter().enumerate().flat_map(keys).collect()
}

/// The old places of those keys that have been on this page before.
fn own_places(keys: &[Option<(usize, usize)>], page: usize) -> Vec<Option<usize>> {
    let own = |key: &Option<(usize, usize)>| key.filter(|key| key.0 == page).map(|key| key.1);
    keys.iter().map(own).collect()
}

/// How many of label, icon and action are the same.
fn parts_in_common(new: &Key, old: &Key) -> usize {
    let same = [
        new.label == old.label,
        new.icon == old.icon,
        new.action == old.action,
    ];
    same.into_iter().filter(|&same| same).count()
}

/// The text of an old key in the form that it has in the file.
#[derive(Clone)]
enum Source {
    Section(Unit),
    Inline(Loose),
}

struct Change<'a> {
    before: &'a [Page],
    after: &'a [Page],
    plan: Plan,
    /// The keys of every old page.
    sources: Vec<Vec<Source>>,
}

pub fn edit_pages(layout: &mut Layout, before: &[Page], after: &[Page]) -> Result<(), TomlError> {
    let mut change = Change {
        before,
        after,
        plan: Plan::new(before, after),
        sources: Vec::new(),
    };
    if !layout.units.iter().any(|unit| unit.kind == Kind::Page) {
        return match layout.root_with("page") {
            Some(root) => root.edit(|root, _| {
                if let Some(pages) = get_mut(root, "page").and_then(Item::as_array_mut) {
                    change.edit_array(pages);
                }
            }),
            None => Ok(()),
        };
    }
    for unit in &layout.units {
        match (unit.kind, change.sources.last_mut()) {
            (Kind::Page, _) => {
                let keys = unit.read(|root| page_in(root).map_or_else(Vec::new, inline_keys))?;
                change.sources.push(keys);
            }
            (Kind::Key, Some(keys)) => keys.push(Source::Section(unit.clone())),
            _ => {}
        }
    }
    if change.plan.is_in_place(before) {
        change.edit_in_place(layout)
    } else {
        change.arrange(layout)
    }
}

fn page_in(root: &Item) -> Option<&Item> {
    root.get("page")?.get(0)
}

fn has_inline_keys(page: &Unit) -> Result<bool, TomlError> {
    page.read(|root| page_in(root).is_some_and(|page| page.get("key").is_some()))
}

fn inline_keys(page: &Item) -> Vec<Source> {
    let Some(keys) = page.get("key").and_then(Item::as_array) else {
        return Vec::new();
    };
    let list = List::read(keys);
    let keys = (0..keys.len()).map(|key| Source::Inline(list.entry(key)));
    keys.collect()
}

impl Change<'_> {
    fn edit_in_place(&self, layout: &mut Layout) -> Result<(), TomlError> {
        let mut pages = 0;
        let mut keys = 0;
        for unit in &mut layout.units {
            match unit.kind {
                Kind::Page => {
                    self.edit_head(unit, pages)?;
                    pages += 1;
                    keys = 0;
                }
                Kind::Key => {
                    let (before, after) = (&self.before[pages - 1], &self.after[pages - 1]);
                    edit_key_unit(unit, &before.keys[keys], &after.keys[keys])?;
                    keys += 1;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Puts the units into their new order.
    fn arrange(&self, layout: &mut Layout) -> Result<(), TomlError> {
        let mut heads: Vec<Unit> = Vec::new();
        let mut page_headings: Vec<String> = Vec::new();
        let mut key_headings: Vec<Vec<String>> = Vec::new();
        // The other sections and how many pages begin above them.
        let mut others: Vec<(usize, Unit)> = Vec::new();
        for mut unit in std::mem::take(&mut layout.units) {
            let page = heads.len();
            match unit.kind {
                Kind::Page => {
                    page_headings.push(std::mem::take(&mut unit.heading));
                    key_headings.push(Vec::new());
                    heads.push(unit);
                }
                Kind::Key if self.plan.pages.contains(&Some(page - 1)) => {
                    key_headings[page - 1].push(unit.heading);
                }
                // The page is gone, but not what belongs to nobody.
                Kind::Key => page_headings[page - 1] += &unit.heading,
                _ => others.push((page, unit)),
            }
        }
        let (page_headings, last_heading) = settle(page_headings, &self.plan.pages);

        let mut others = others.into_iter().peekable();
        let mut order = Order::default();
        for (index, page) in self.after.iter().enumerate() {
            // What has been below the last page stays there.
            let is_next = |other: &(usize, Unit)| other.0 <= index && other.0 < heads.len();
            while let Some((_, unit)) = others.next_if(is_next) {
                order.push(unit);
            }
            let old = self.plan.pages[index];
            let mut head = match old {
                Some(old) => heads[old].clone(),
                None => Unit::new(Kind::Page, page_section(page)),
            };
            head.heading.clone_from(&page_headings[index]);
            self.edit_head(&mut head, index)?;
            let is_inline = has_inline_keys(&head)?;
            order.push(head);
            if is_inline {
                continue;
            }
            let places = self.own_places(index);
            let headings = old.map(|old| std::mem::take(&mut key_headings[old]));
            let (headings, rest) = settle(headings.unwrap_or_default(), &places);
            for ((key, old), heading) in page.keys.iter().zip(&self.plan.keys[index]).zip(headings)
            {
                let mut unit = self.key_unit(key, *old)?;
                unit.heading = heading;
                order.push(unit);
            }
            order.pending += &rest;
        }
        order.pending += &last_heading;
        for (_, unit) in others {
            order.push(unit);
        }
        layout.units = order.units;
        layout.end.insert_str(0, &order.pending);
        Ok(())
    }

    fn own_places(&self, page: usize) -> Vec<Option<usize>> {
        match self.plan.pages[page] {
            Some(old) => own_places(&self.plan.keys[page], old),
            None => vec![None; self.after[page].keys.len()],
        }
    }

    /// The section of a page, including its keys if they are written inline.
    fn edit_head(&self, head: &mut Unit, page: usize) -> Result<(), TomlError> {
        let Some(old) = self.plan.pages[page] else {
            return Ok(());
        };
        let is_inline = has_inline_keys(head)?;
        let same_name = self.before[old].name == self.after[page].name;
        if same_name && (!is_inline || self.has_same_keys(page)) {
            return Ok(());
        }
        head.edit(|root, _| {
            let content = get_mut(root, "page").and_then(|pages| pages.get_mut(0));
            if let Some(content) = content {
                if !same_name {
                    set(content, "name", text(&self.after[page].name));
                }
                if is_inline {
                    self.edit_inline_keys(content, page);
                }
            }
        })
    }

    fn has_same_keys(&self, page: usize) -> bool {
        self.plan.pages[page].is_some_and(|old| {
            let keys = &self.before[old].keys;
            let places = (0..keys.len()).map(Some);
            *keys == self.after[page].keys && self.own_places(page).into_iter().eq(places)
        })
    }

    fn key_unit(&self, key: &Key, old: Option<(usize, usize)>) -> Result<Unit, TomlError> {
        let mut new = Unit::new(Kind::Key, key_section(key));
        let Some((page, place)) = old else {
            return Ok(new);
        };
        match &self.sources[page][place] {
            Source::Section(unit) => {
                let mut unit = unit.clone();
                edit_key_unit(&mut unit, &self.before[page].keys[place], key)?;
                Ok(unit)
            }
            Source::Inline(entry) => {
                new.above += &entry.above;
                new.above += &comments(&entry.behind);
                Ok(new)
            }
        }
    }

    /// All pages as inline tables.
    fn edit_array(&mut self, array: &mut Array) {
        let list = List::read(array);
        let olds: Vec<Item> = (0..array.len())
            .map(|page| Item::Value(list.entry(page).value))
            .collect();
        self.sources = olds.iter().map(inline_keys).collect();
        let slots = self.after.iter().enumerate().map(|(index, page)| {
            let old = self.plan.pages[index];
            let mut content = match old {
                Some(old) if self.before[old] == *page && self.has_same_keys(index) => {
                    return Slot::Old(old);
                }
                Some(old) => olds[old].clone(),
                None => Item::Value(inline([("name", text(&page.name))])),
            };
            if old.is_some_and(|old| self.before[old].name != page.name) {
                set(&mut content, "name", text(&page.name));
            }
            if !self.has_same_keys(index) && (old.is_some() || !page.keys.is_empty()) {
                self.edit_inline_keys(&mut content, index);
            }
            let value = content.into_value().unwrap_or_else(|_| Array::new().into());
            match old {
                Some(old) => Slot::Changed(old, value),
                None => Slot::New(value.into()),
            }
        });
        let slots = slots.collect();
        list.write(slots, array);
    }

    fn edit_inline_keys(&self, content: &mut Item, page: usize) {
        if content.get("key").is_none() {
            set(content, "key", Array::new().into());
        }
        let Some(array) = get_mut(content, "key").and_then(Item::as_array_mut) else {
            return;
        };
        let keys = self.after[page].keys.iter().zip(&self.plan.keys[page]);
        let slots = keys.map(|(key, old)| self.inline_slot(key, *old, self.plan.pages[page]));
        List::read(array).write(slots.collect(), array);
    }

    fn inline_slot(&self, key: &Key, old: Option<(usize, usize)>, own: Option<usize>) -> Slot {
        let Some((page, place)) = old else {
            return Slot::New(inline_key(key).into());
        };
        let before = &self.before[page].keys[place];
        match &self.sources[page][place] {
            Source::Inline(_) if own == Some(page) && before == key => Slot::Old(place),
            Source::Inline(entry) => {
                let mut content = Item::Value(entry.value.clone());
                edit_key(
                    &mut content,
                    before,
                    key,
                    &mut Kept::new(),
                    &mut String::new(),
                );
                let value = content.into_value().unwrap_or_else(|_| inline_key(key));
                if own == Some(page) {
                    Slot::Changed(place, value)
                } else {
                    Slot::New(Loose {
                        value,
                        ..entry.clone()
                    })
                }
            }
            Source::Section(unit) => Slot::New(Loose {
                above: comments(&unit.above) + &comments(&unit.below),
                ..inline_key(key).into()
            }),
        }
    }
}

/// Units in their new order, with the headings that wait for the next one.
#[derive(Default)]
struct Order {
    units: Vec<Unit>,
    pending: String,
}

impl Order {
    fn push(&mut self, mut unit: Unit) {
        unit.heading
            .insert_str(0, &std::mem::take(&mut self.pending));
        self.units.push(unit);
    }
}

fn edit_key_unit(unit: &mut Unit, before: &Key, after: &Key) -> Result<(), TomlError> {
    if before == after {
        return Ok(());
    }
    let mut note = String::new();
    unit.edit(|root, kept| {
        let keys = get_mut(root, "page").and_then(|page| get_mut(page, "key"));
        if let Some(key) = keys.and_then(|keys| keys.get_mut(0)) {
            edit_key(key, before, after, kept, &mut note);
        }
    })?;
    unit.note(&note);
    Ok(())
}

/// `note` receives the comments on a field that the key does not have any more.
fn edit_key(section: &mut Item, before: &Key, after: &Key, kept: &mut Kept, note: &mut String) {
    if before.label != after.label {
        set(section, "label", text(&after.label));
    }
    if before.icon != after.icon {
        set(section, "icon", text(&after.icon));
    }
    if before.hold != after.hold {
        set(section, "hold", after.hold.into());
    }
    if let Some(action) = get_mut(section, "action") {
        edit_action(action, &before.action, &after.action, kept, note);
    }
}

fn edit_action(
    section: &mut Item,
    before: &Action,
    after: &Action,
    kept: &mut Kept,
    note: &mut String,
) {
    let ((old_kind, old), (new_kind, new)) = (parts(before), parts(after));
    if old_kind != new_kind {
        set(section, "type", new_kind.into());
    }
    match (old, new) {
        (Some(Content::Command(old)), Some(Content::Command(new))) => {
            if let Some(array) = get_mut(section, "command").and_then(Item::as_array_mut)
                && old != new
            {
                edit_command(array, old, new);
            }
        }
        (Some(Content::Name(old)), Some(Content::Name(new))) => {
            if old != new {
                set(section, "name", text(new));
            }
        }
        (Some(old), Some(new)) => replace(section, old.field(), new.field(), new.value()),
        (Some(old), None) => {
            let field = old.field();
            // The headings above it are kept by `remove`.
            *note += &comments(split_heading(above(section, field)).1);
            let value = section.get(field).and_then(Item::as_value);
            *note += &comments(raw(value.and_then(|value| value.decor().suffix())));
            remove(section, field, kept);
        }
        (None, Some(new)) => set(section, new.field(), new.value()),
        (None, None) => {}
    }
}

fn edit_command(array: &mut Array, before: &[String], after: &[String]) {
    let equal = |new: usize, old: usize| after[new] == before[old];
    let in_place = |new: usize, old: usize| new == old && equal(new, old);
    let mut found = pair(after.len(), before.len(), &[&in_place, &equal]);
    pair_by_place(&mut found, before.len());
    let slots = after.iter().zip(found).map(|(word, old)| match old {
        Some(old) if before[old] == *word => Slot::Old(old),
        Some(old) => Slot::Changed(old, text(word)),
        None => Slot::New(text(word).into()),
    });
    List::read(array).write(slots.collect(), array);
}

/// What an action has besides its type.
enum Content<'a> {
    Command(&'a [String]),
    Name(&'a str),
}

impl Content<'_> {
    fn field(&self) -> &'static str {
        match self {
            Self::Command(_) => "command",
            Self::Name(_) => "name",
        }
    }

    fn value(&self) -> Value {
        match self {
            Self::Command(command) => list(command),
            Self::Name(name) => text(name),
        }
    }
}

fn parts(action: &Action) -> (&'static str, Option<Content<'_>>) {
    match action {
        Action::Launch { command } => ("launch", Some(Content::Command(command))),
        Action::Run { command } => ("run", Some(Content::Command(command))),
        Action::Workspace { name } => ("workspace", Some(Content::Name(name))),
        Action::HideDeck => ("hide-deck", None),
        Action::Settings => ("settings", None),
    }
}

fn key_entries(key: &Key) -> impl Iterator<Item = (&'static str, Value)> {
    let (kind, content) = parts(&key.action);
    let content = content.map(|content| (content.field(), content.value()));
    let action = inline([("type", kind.into())].into_iter().chain(content));
    [
        ("label", text(&key.label)),
        ("icon", text(&key.icon)),
        ("action", action),
    ]
    .into_iter()
    .chain(key.hold.then(|| ("hold", true.into())))
}

fn key_section(key: &Key) -> String {
    let entries = key_entries(key).map(|(name, value)| format!("{name} = {value}\n"));
    "[[page.key]]\n".to_owned() + &entries.collect::<String>()
}

fn inline_key(key: &Key) -> Value {
    inline(key_entries(key))
}

fn inline(entries: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::InlineTable(entries.into_iter().collect())
}

fn page_section(page: &Page) -> String {
    format!("[[page]]\nname = {}\n", text(&page.name))
}
