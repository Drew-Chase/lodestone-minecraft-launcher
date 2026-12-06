//! The servers in `servers.dat`, the multiplayer list the game keeps in the instance folder. The game writes it as NBT: a
//! `servers` list of compounds, each with the server's `name`, its `ip` and, once the game has pinged it, its `icon` as
//! base64 PNG. The reader lists the servers. `add` appends one to the list and keeps every tag the game wrote.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use fastnbt::Value;
use iced::widget::image::Handle;
use lodestone_server::address::ServerAddress;
use serde::Deserialize;

use super::read_nbt;

/// The prefix an icon carries when it is written as a data URL, as a server's ping favicon is. The game writes its icons
/// without it.
const ICON_PREFIX: &str = "data:image/png;base64,";
/// The file the game keeps its list in.
const LIST: &str = "servers.dat";
/// The copy of the list as it was before a change, under the name the game gives the copy it keeps beside its own writes.
const PREVIOUS: &str = "servers.dat_old";

/// One server the instance's list holds.
#[derive(Debug, Clone)]
pub struct ServerFile {
    /// The name the list gives the server, or its address when the list gives none.
    pub name: String,
    /// The address as the list holds it, such as `mc.hypixel.net` or `192.168.1.42:25565`.
    pub address: String,
    /// The icon the list keeps for the server, when it holds one that decodes.
    pub icon: Option<Handle>,
}

impl ServerFile {
    /// Whether the server's name or its address contains `query`, which is lower case. An empty query matches every server.
    pub fn matches(&self, query: &str) -> bool {
        query.is_empty() || self.name.to_lowercase().contains(query) || self.address.to_lowercase().contains(query)
    }
}

/// Why a server could not be added to an instance's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddError {
    /// The list already holds the address.
    AlreadyListed,
    /// The list is there but does not decode as a list of servers. It is left as it was.
    Unreadable,
    /// The list or its folder could not be read or written, for the reason given.
    Io(String),
}

/// Serializes the read-modify-write of each `servers.dat`, so two adds cannot start from the same list and drop one server.
static WRITES: Mutex<()> = Mutex::new(());

/// The servers `servers.dat` in `folder` lists, in the list's order. A file that is missing or does not decode lists none,
/// and an entry with no address is skipped.
pub fn scan(folder: &Path) -> Vec<ServerFile> {
    let Some(file) = read_nbt::<ServersFile>(&folder.join(LIST)) else {
        return Vec::new();
    };
    file.servers.into_iter().filter_map(from_entry).collect()
}

/// Adds the server `name` at `address` to the list in the instance folder `folder`, which is created when the instance has
/// none. Every entry and tag the list held stays as it was. The list as it was before is kept as `servers.dat_old`, and a
/// list that does not decode is left as it is. A server the list already holds is not added again.
pub fn add(folder: &Path, name: &str, address: &str) -> Result<(), AddError> {
    let _turn = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
    if !folder.is_dir() {
        return Err(AddError::Io(format!("the instance folder {} is missing", folder.display())));
    }
    let path = folder.join(LIST);
    let mut root: HashMap<String, Value> = if path.exists() {
        read_nbt(&path).ok_or(AddError::Unreadable)?
    } else {
        HashMap::new()
    };
    let servers = match root.entry("servers".to_owned()).or_insert_with(|| Value::List(Vec::new())) {
        Value::List(servers) => servers,
        _ => return Err(AddError::Unreadable),
    };
    if servers.iter().any(|entry| names(entry, address)) {
        return Err(AddError::AlreadyListed);
    }
    servers.push(entry(name, address));
    let bytes = fastnbt::to_bytes(&root).map_err(|error| AddError::Io(error.to_string()))?;
    if path.is_file() {
        fs::copy(&path, folder.join(PREVIOUS)).map_err(io_error)?;
    }
    lodestone_fs::write_atomic(&path, &bytes).map_err(io_error)
}

/// A server from its entry in the list, or `None` when the entry gives no address.
fn from_entry(entry: ServerEntry) -> Option<ServerFile> {
    let address = entry.ip.trim().to_owned();
    if address.is_empty() {
        return None;
    }
    let name = entry.name.trim().to_owned();
    Some(ServerFile {
        name: if name.is_empty() { address.clone() } else { name },
        icon: entry.icon.as_deref().and_then(decode_icon),
        address,
    })
}

/// The icon an entry holds, decoded from base64. `None` when it does not decode.
fn decode_icon(icon: &str) -> Option<Handle> {
    let encoded = icon.strip_prefix(ICON_PREFIX).unwrap_or(icon);
    STANDARD.decode(encoded.trim()).ok().map(Handle::from_bytes)
}

/// The compound a new entry is: its name, and its address under the `ip` key the game reads.
fn entry(name: &str, address: &str) -> Value {
    Value::Compound(HashMap::from([
        ("name".to_owned(), Value::String(name.to_owned())),
        ("ip".to_owned(), Value::String(address.to_owned())),
    ]))
}

/// Whether a list entry names the server at `address`.
fn names(entry: &Value, address: &str) -> bool {
    let Value::Compound(fields) = entry else {
        return false;
    };
    matches!(fields.get("ip"), Some(Value::String(ip)) if same_server(ip, address))
}

/// Whether two addresses name the same server: as the launcher reads them, without case and with the default port left out.
/// An address that does not read is compared as it is written.
fn same_server(first: &str, second: &str) -> bool {
    match (ServerAddress::parse(first), ServerAddress::parse(second)) {
        (Ok(first), Ok(second)) => first.to_string().eq_ignore_ascii_case(&second.to_string()),
        _ => first.trim().eq_ignore_ascii_case(second.trim()),
    }
}

/// The error an I/O failure is reported as.
fn io_error(error: io::Error) -> AddError {
    AddError::Io(error.to_string())
}

/// The top of `servers.dat`: the list sits under `servers`.
#[derive(Deserialize)]
struct ServersFile {
    #[serde(default)]
    servers: Vec<ServerEntry>,
}

/// One entry of the list. Each key is optional, since the game writes only what a server has.
#[derive(Deserialize)]
struct ServerEntry {
    #[serde(default)]
    name: String,
    #[serde(default)]
    ip: String,
    #[serde(default)]
    icon: Option<String>,
}

#[cfg(test)]
#[path = "../../../../../tests/app/pages/instance/files/servers.rs"]
mod tests;
