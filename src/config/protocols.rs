//! Saved per-world Telnet negotiation preferences, with a legacy wildcard default.
use super::{ConfigStore, write_json_atomic};
use std::{collections::BTreeMap, fs, io};

pub type ProtocolOptions = BTreeMap<String, (bool, bool)>;

pub fn load(store: &ConfigStore) -> io::Result<ProtocolOptions> {
    let path = store.paths.root.join("protocols.json");
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(ProtocolOptions::new()),
        Err(error) => Err(error),
    }
}

pub fn save(store: &ConfigStore, options: &ProtocolOptions) -> io::Result<()> {
    write_json_atomic(&store.paths.root.join("protocols.json"), options, false)
}

pub fn effective(options: &ProtocolOptions, id: &str) -> (bool, bool) {
    options
        .get(id)
        .or_else(|| options.get("*"))
        .copied()
        .unwrap_or((true, true))
}

pub fn features(store: &ConfigStore, id: &str) -> io::Result<(bool, bool)> {
    Ok(effective(&load(store)?, id))
}
