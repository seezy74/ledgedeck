//! Walks the TOML tree by hand so that every message is in the
//! language of the user and has a line.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use toml::Spanned;
use toml::de::{DeTable, DeValue};

use crate::fl;
use crate::hass::Kind;
use crate::hass::protocol::websocket_url;

use super::{Action, Config, ConfigError, Home, Key, Page};

/// On a page.
pub const MAX_KEYS: usize = 18;
/// Characters of a name for an entity. The settings use it for keys and pages too.
pub const MAX_NAME: usize = 40;
/// `[home]` names its devices in one list, `entities`, or in these separate ones.
/// What stands in them, in the order in which the deck shows them.
const SEPARATE_LISTS: [(&str, Kind); 3] = [
    ("climate", Kind::Climate),
    ("lights", Kind::Light),
    ("sensors", Kind::Sensor),
];

type Value<'i> = Spanned<DeValue<'i>>;

pub fn parse(text: &str) -> Result<Config, ConfigError> {
    read_config(text).map_err(|problem| ConfigError {
        line: problem.span.map(|span| line_of(text, span.start)),
        reason: problem.reason,
    })
}

fn line_of(text: &str, offset: usize) -> usize {
    let before = &text.as_bytes()[..offset.min(text.len())];
    1 + before.iter().filter(|&&byte| byte == b'\n').count()
}

struct Problem {
    span: Option<Range<usize>>,
    reason: String,
}

fn problem(span: Range<usize>, reason: String) -> Problem {
    Problem {
        span: Some(span),
        reason,
    }
}

fn syntax_problem(error: &toml::de::Error) -> Problem {
    let reason = if error.message().contains("duplicate key") {
        fl!("config-duplicate")
    } else {
        fl!("config-not-toml")
    };
    Problem {
        span: error.span(),
        reason,
    }
}

/// What has to be a section of its own.
enum Part {
    Page,
    Key,
    Field(&'static str),
}

struct Section<'a, 'i> {
    table: &'a DeTable<'i>,
    span: Range<usize>,
}

impl<'a, 'i> Section<'a, 'i> {
    fn from_value(value: &'a Value<'i>, part: Part) -> Result<Self, Problem> {
        match value.get_ref() {
            DeValue::Table(table) => Ok(Self {
                table,
                span: value.span(),
            }),
            _ => Err(problem(
                value.span(),
                match part {
                    Part::Page => fl!("config-page-no-section"),
                    Part::Key => fl!("config-key-no-section"),
                    Part::Field(field) => fl!("config-field-no-section", field = field),
                },
            )),
        }
    }

    fn only(&self, allowed: &[&str]) -> Result<(), Problem> {
        let unknown = self
            .table
            .iter()
            .map(|(key, _)| key)
            .filter(|key| !allowed.contains(&key.get_ref().as_ref()))
            .min_by_key(|key| key.span().start);
        match unknown {
            Some(key) => Err(problem(
                key.span(),
                fl!(
                    "config-unknown-entry",
                    entry = key.get_ref().as_ref(),
                    allowed = allowed.join(", ")
                ),
            )),
            None => Ok(()),
        }
    }

    fn get(&self, field: &str) -> Option<&'a Value<'i>> {
        self.table.get(field)
    }

    fn required(&self, field: &str) -> Result<&'a Value<'i>, Problem> {
        let missing = || fl!("config-missing-entry", field = field);
        self.get(field)
            .ok_or_else(|| problem(self.span.clone(), missing()))
    }

    fn string(&self, field: &str) -> Result<String, Problem> {
        string(self.required(field)?, field)
    }

    /// A missing list is an empty one.
    fn list(&self, field: &str) -> Result<&'a [Value<'i>], Problem> {
        let Some(value) = self.get(field) else {
            return Ok(&[]);
        };
        match value.get_ref() {
            DeValue::Array(items) => Ok(items),
            _ => Err(problem(value.span(), fl!("config-no-list", field = field))),
        }
    }

    fn strings(&self, field: &str) -> Result<Vec<String>, Problem> {
        self.list(field)?
            .iter()
            .map(|item| string(item, field))
            .collect()
    }
}

fn string(value: &Value, field: &str) -> Result<String, Problem> {
    value
        .get_ref()
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| problem(value.span(), fl!("config-no-text", field = field)))
}

fn read_config(text: &str) -> Result<Config, Problem> {
    let document = DeTable::parse(text).map_err(|error| syntax_problem(&error))?;
    let root = Section {
        span: document.span(),
        table: document.get_ref(),
    };
    root.only(&["page", "discord", "home"])?;

    let pages = root
        .list("page")?
        .iter()
        .map(read_page)
        .collect::<Result<Vec<_>, _>>()?;
    // An empty file is what a half-finished save looks like; it must not blank the deck.
    if pages.is_empty() {
        return Err(Problem {
            span: None,
            reason: fl!("config-no-page"),
        });
    }

    Ok(Config {
        pages,
        discord_client_id: root.get("discord").map(read_discord).transpose()?,
        home: root.get("home").map(read_home).transpose()?,
    })
}

fn read_page(value: &Value) -> Result<Page, Problem> {
    let page = Section::from_value(value, Part::Page)?;
    page.only(&["name", "key"])?;
    let name = page.string("name")?;
    let keys = page.list("key")?;
    if let Some(extra) = keys.get(MAX_KEYS) {
        return Err(problem(
            extra.span(),
            fl!(
                "config-too-many-keys",
                page = name,
                count = keys.len(),
                most = MAX_KEYS
            ),
        ));
    }
    Ok(Page {
        name,
        keys: keys.iter().map(read_key).collect::<Result<_, _>>()?,
    })
}

fn read_key(value: &Value) -> Result<Key, Problem> {
    let key = Section::from_value(value, Part::Key)?;
    key.only(&["label", "icon", "hold", "action"])?;
    let hold = match key.get("hold") {
        None => false,
        Some(value) => value
            .get_ref()
            .as_bool()
            .ok_or_else(|| problem(value.span(), fl!("config-hold")))?,
    };
    Ok(Key {
        label: key.string("label")?,
        icon: key.string("icon")?,
        hold,
        action: read_action(key.required("action")?)?,
    })
}

fn read_action(value: &Value) -> Result<Action, Problem> {
    let action = Section::from_value(value, Part::Field("action"))?;
    let kind = action.required("type")?;
    Ok(match string(kind, "type")?.as_str() {
        "launch" => Action::Launch {
            command: read_command(&action)?,
        },
        "run" => Action::Run {
            command: read_command(&action)?,
        },
        "workspace" => {
            action.only(&["type", "name"])?;
            let name = action.string("name")?;
            if name.trim().is_empty() {
                return Err(problem(
                    action.required("name")?.span(),
                    fl!("config-workspace-empty"),
                ));
            }
            Action::Workspace { name }
        }
        "hide-deck" => {
            action.only(&["type"])?;
            Action::HideDeck
        }
        "settings" => {
            action.only(&["type"])?;
            Action::Settings
        }
        other => {
            return Err(problem(
                kind.span(),
                fl!("config-unknown-action", action = other),
            ));
        }
    })
}

fn read_command(action: &Section) -> Result<Vec<String>, Problem> {
    action.only(&["type", "command"])?;
    let value = action.required("command")?;
    let command = action.strings("command")?;
    if command
        .first()
        .is_none_or(|program| program.trim().is_empty())
    {
        return Err(problem(value.span(), fl!("config-command-empty")));
    }
    Ok(command)
}

fn read_discord(value: &Value) -> Result<String, Problem> {
    let discord = Section::from_value(value, Part::Field("discord"))?;
    discord.only(&["client_id"])?;
    discord.string("client_id")
}

fn read_home(value: &Value) -> Result<Home, Problem> {
    let home = Section::from_value(value, Part::Field("home"))?;
    home.only(&["url", "entities", "names", "climate", "lights", "sensors"])?;
    let mut read = Home {
        url: home.get("url").map(read_url).transpose()?,
        entities: read_entities(&home)?,
        names: HashMap::new(),
    };
    if let Some(names) = home.get("names") {
        read.names = read_names(names, &read.entities)?;
    }
    Ok(read)
}

fn read_entities(home: &Section) -> Result<Vec<String>, Problem> {
    if home.get("entities").is_none() {
        return read_separate_lists(home);
    }
    let keys = home.table.iter().map(|(key, _)| key);
    let first = keys
        .filter(|key| is_separate_list(key.get_ref()))
        .min_by_key(|key| key.span().start);
    if let Some(key) = first {
        let reason = fl!("config-lists-and-entities", list = key.get_ref().as_ref());
        return Err(problem(key.span(), reason));
    }
    let mut seen = HashSet::new();
    let read = |item| {
        let id = string(item, "entities")?;
        if Kind::of(&id).is_none() {
            let reason = fl!("config-id-not-shown", id = id);
            return Err(problem(item.span(), reason));
        }
        if !seen.insert(id.clone()) {
            let reason = fl!("config-id-twice", id = id);
            return Err(problem(item.span(), reason));
        }
        Ok(id)
    };
    home.list("entities")?.iter().map(read).collect()
}

fn is_separate_list(key: &str) -> bool {
    SEPARATE_LISTS.iter().any(|(field, _)| *field == key)
}

fn read_separate_lists(home: &Section) -> Result<Vec<String>, Problem> {
    let mut entities = Vec::new();
    for (field, kind) in SEPARATE_LISTS {
        for item in home.list(field)? {
            let id = string(item, field)?;
            if Kind::of(&id) != Some(kind) {
                let domain = kind.domain();
                let reason = fl!(
                    "config-id-wrong-list",
                    id = id,
                    list = field,
                    domain = domain
                );
                return Err(problem(item.span(), reason));
            }
            if !entities.contains(&id) {
                entities.push(id);
            }
        }
    }
    Ok(entities)
}

fn read_names(value: &Value, entities: &[String]) -> Result<HashMap<String, String>, Problem> {
    let mut entries: Vec<_> = Section::from_value(value, Part::Field("names"))?
        .table
        .iter()
        .collect();
    // The first mistake in the file is the one to report.
    entries.sort_by_key(|(id, _)| id.span().start);
    let mut waiting = Vec::new();
    let names = entries
        .into_iter()
        .filter_map(|(id, name)| {
            let span = id.span();
            let id = id.get_ref().as_ref();
            if matches!(name.get_ref(), DeValue::Table(_)) {
                return Some(Err(problem(span, fl!("config-id-without-quotes"))));
            }
            if !entities.iter().any(|other| other == id) {
                waiting.push(id.to_owned());
                // One that is not valid does no harm as long as its device is not
                // there.
                return read_name(id, name)
                    .ok()
                    .map(|name| Ok((id.to_owned(), name)));
            }
            Some(read_name(id, name).map(|name| (id.to_owned(), name)))
        })
        .collect::<Result<_, _>>()?;
    if !waiting.is_empty() {
        let ids = waiting.join(", ");
        tracing::warn!("{}", fl!("config-names-waiting", ids = ids));
    }
    Ok(names)
}

fn read_name(id: &str, value: &Value) -> Result<String, Problem> {
    let name = string(value, id)?.trim().to_owned();
    if name.is_empty() {
        return Err(problem(value.span(), fl!("config-name-empty", id = id)));
    }
    if name.chars().count() > MAX_NAME {
        let reason = fl!("config-name-too-long", id = id, most = MAX_NAME);
        return Err(problem(value.span(), reason));
    }
    Ok(name)
}

fn read_url(value: &Value) -> Result<String, Problem> {
    let url = string(value, "url")?;
    websocket_url(&url).map_err(|error| problem(value.span(), error.to_string()))?;
    Ok(url)
}
