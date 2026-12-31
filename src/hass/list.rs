//! The devices of Home Assistant that could be put into the configuration, for
//! the settings window and for `ledgedeck ha list`.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::time::Duration;

use anyhow::anyhow;
use serde_json::{Value, json};
use tokio::time::timeout;

use super::Kind;
use super::connection::{self, Connection};
use super::login::Login;
use super::protocol::{AddressError, brief_address, clean, is_entity_id, websocket_url};
use super::setup::explain;
use crate::config::Home;
use crate::fl;
use crate::secrets::Store;

/// In this order.
const GROUPS: [Kind; 3] = [Kind::Light, Kind::Climate, Kind::Sensor];

/// For the request that the list can do without.
const PATIENCE: Duration = Duration::from_secs(3);

/// A device that the deck can show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub id: String,
    /// The ID if Home Assistant has no name.
    pub name: String,
    pub area: Option<String>,
    pub kind: Kind,
}

/// Everything that Home Assistant has for the deck.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct List {
    /// First the lights, then climate and sensors, each by area and name.
    pub available: Vec<Listed>,
    /// What the user has hidden in Home Assistant.
    pub hidden: Vec<Listed>,
    /// Those from the configuration that Home Assistant knows but does not run,
    /// because they are disabled.
    pub inactive: Vec<Listed>,
    /// Whether Home Assistant has told everything about areas and hidden devices.
    pub is_complete: bool,
}

/// Why there is no list. Never contains the token.
#[derive(Debug)]
pub enum Error {
    /// There is no address or no token.
    NotSetUp,
    /// The token was entered for another address than this one from the
    /// configuration, which is the [`brief_address`].
    OtherAddress(String),
    Address(AddressError),
    Keyring(anyhow::Error),
    Connection(connection::Error),
}

impl From<connection::Error> for Error {
    fn from(error: connection::Error) -> Self {
        Self::Connection(error)
    }
}

/// Returns the table. Only reads.
pub async fn run<S: Store>(store: &S, home: Option<&Home>) -> anyhow::Result<String> {
    let list = match home {
        Some(home) => fetch(store, home).await,
        None => Err(Error::NotSetUp),
    };
    match list {
        Ok(list) => Ok(table(&list)),
        Err(Error::NotSetUp) => Err(anyhow!(fl!("list-not-set-up"))),
        Err(Error::OtherAddress(address)) => {
            Err(anyhow!(fl!("list-other-address", address = address)))
        }
        Err(Error::Address(reason)) => Err(anyhow!(reason)),
        Err(Error::Keyring(error)) => Err(error),
        Err(Error::Connection(error)) => Err(explain(error, &fl!("hass-token-rejected-terminal"))),
    }
}

/// Asks Home Assistant for its devices. Only reads.
pub async fn fetch<S: Store>(store: &S, home: &Home) -> Result<List, Error> {
    let address = home.url.as_deref().ok_or(Error::NotSetUp)?;
    let url = websocket_url(address).map_err(Error::Address)?;
    let login = Login::read(store).await.map_err(Error::Keyring)?;
    let login = login.ok_or(Error::NotSetUp)?;
    let Some(token) = login.for_address(&url) else {
        let address = brief_address(address).map_err(Error::Address)?;
        return Err(Error::OtherAddress(address));
    };

    let mut connection = Connection::open(&url).await?;
    connection.authenticate(token).await?;
    let states = connection.call(json!({ "type": "get_states" })).await?;
    let registries = Registries::read(&mut connection).await?;
    let mut list = registries.sort_out(&states);
    let has_state: HashSet<&str> = items(Some(&states))
        .filter_map(|state| state["entity_id"].as_str())
        .collect();
    let mut missing = home.entities.clone();
    missing.retain(|id| !has_state.contains(id.as_str()) && is_entity_id(id));
    if !missing.is_empty() {
        let request =
            json!({ "type": "config/entity_registry/get_entries", "entity_ids": missing });
        // Everything else is there. Without an answer there is only no note at
        // these devices.
        if let Ok(Ok(entries)) = timeout(PATIENCE, connection.call(request)).await {
            list.inactive = registries.inactive(&missing, &entries);
        }
    }
    Ok(list)
}

/// What Home Assistant knows about areas. `None` is what it has refused.
struct Registries {
    areas: Option<Value>,
    devices: Option<Value>,
    entities: Option<Value>,
}

impl Registries {
    async fn read(connection: &mut Connection) -> Result<Self, connection::Error> {
        let mut read = async |kind: &str| match connection.call(json!({ "type": kind })).await {
            Ok(list) => Ok(Some(list)),
            Err(connection::Error::Refused(_)) => Ok(None),
            Err(error) => Err(error),
        };
        Ok(Self {
            areas: read("config/area_registry/list").await?,
            devices: read("config/device_registry/list").await?,
            entities: read("config/entity_registry/list_for_display").await?,
        })
    }

    fn is_complete(&self) -> bool {
        self.areas.is_some() && self.devices.is_some() && self.entities.is_some()
    }

    fn hidden(&self) -> HashSet<&str> {
        self.entities()
            .filter(|entity| entity["hb"] == true)
            .filter_map(|entity| entity["ei"].as_str())
            .collect()
    }

    /// The name of the area for every entity that has one, be it its own or
    /// that of its device.
    fn areas(&self) -> HashMap<&str, String> {
        let names = self.names();
        let devices = self.devices();
        self.entities()
            .filter_map(|entity| {
                let area = area_of(&entity["ai"], &entity["di"], &devices)?;
                Some((entity["ei"].as_str()?, clean(names.get(area)?)))
            })
            .collect()
    }

    fn names(&self) -> HashMap<&str, &str> {
        items(self.areas.as_ref())
            .filter_map(|area| Some((area["area_id"].as_str()?, area["name"].as_str()?)))
            .collect()
    }

    fn devices(&self) -> HashMap<&str, &Value> {
        items(self.devices.as_ref())
            .filter_map(|device| Some((device["id"].as_str()?, device)))
            .collect()
    }

    fn sort_out(&self, states: &Value) -> List {
        let hidden = self.hidden();
        let areas = self.areas();
        let mut list = List {
            is_complete: self.is_complete(),
            ..List::default()
        };
        for state in items(Some(states)) {
            let Some(id) = state["entity_id"].as_str() else {
                continue;
            };
            let Some(kind) = Kind::of(id) else {
                continue;
            };
            let name = state["attributes"]["friendly_name"].as_str();
            let device = Listed {
                id: clean(id),
                name: clean(name.unwrap_or(id)),
                area: areas.get(id).cloned().filter(|area| !area.is_empty()),
                kind,
            };
            if hidden.contains(id) {
                list.hidden.push(device);
            } else {
                list.available.push(device);
            }
        }
        let group = |kind| GROUPS.iter().position(|other| *other == kind);
        list.available.sort_by_cached_key(|device| {
            (
                group(device.kind),
                device.area.is_none(),
                device.area.as_deref().map(str::to_lowercase),
                device.name.to_lowercase(),
                device.id.clone(),
            )
        });
        list
    }

    /// Those of the IDs for which there is an entry.
    fn inactive(&self, ids: &[String], entries: &Value) -> Vec<Listed> {
        let names = self.names();
        let devices = self.devices();
        let listed = |id: &String| {
            let entry = entries.get(id).filter(|entry| entry.is_object())?;
            let name = entry["name"].as_str();
            let name = name.or_else(|| entry["original_name"].as_str());
            let area = area_of(&entry["area_id"], &entry["device_id"], &devices);
            Some(Listed {
                id: id.clone(),
                name: clean(name.unwrap_or(id)),
                area: area
                    .and_then(|area| names.get(area))
                    .map(|area| clean(area)),
                kind: Kind::of(id)?,
            })
        };
        ids.iter().filter_map(listed).collect()
    }

    fn entities(&self) -> impl Iterator<Item = &Value> {
        items(self.entities.as_ref().map(|list| &list["entities"]))
    }
}

fn items(list: Option<&Value>) -> impl Iterator<Item = &Value> {
    list.and_then(Value::as_array).into_iter().flatten()
}

/// The ID of an entity's own area or of that of its device.
fn area_of<'a>(
    area: &'a Value,
    device: &Value,
    devices: &HashMap<&str, &'a Value>,
) -> Option<&'a str> {
    let of_device = || {
        let device = devices.get(device.as_str()?)?;
        // Part of another device, whose area then counts.
        let parent = || devices.get(device["parent_device_id"].as_str()?)?["area_id"].as_str();
        device["area_id"].as_str().or_else(parent)
    };
    area.as_str().or_else(of_device)
}

fn table(list: &List) -> String {
    let mut text = String::new();
    let [id, name, area] = [fl!("list-id"), fl!("list-name"), fl!("list-area")];
    for kind in GROUPS {
        let devices = list.available.iter().filter(|device| device.kind == kind);
        let mut rows: Vec<[&str; 3]> = devices
            .map(|device| {
                let area = device.area.as_deref().unwrap_or("–");
                [device.id.as_str(), &device.name, area]
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        if !text.is_empty() {
            text.push('\n');
        }
        rows.insert(0, [&id, &name, &area]);
        let width = |column: usize| rows.iter().map(|row| row[column].chars().count()).max();
        let (ids, names) = (width(0).unwrap_or(0), width(1).unwrap_or(0));
        let title = match kind {
            Kind::Light => fl!("list-lights"),
            Kind::Climate => fl!("list-climate"),
            Kind::Sensor => fl!("list-sensors"),
        };
        let _ = writeln!(text, "{title} ({})", kind.domain());
        for [id, name, area] in &rows {
            let _ = writeln!(text, "  {id:ids$}  {name:names$}  {area}");
        }
    }
    if text.is_empty() {
        let _ = writeln!(text, "{}", fl!("list-empty"));
    }
    if !list.is_complete {
        let _ = writeln!(text, "\n{}", fl!("list-incomplete"));
    }
    text
}
