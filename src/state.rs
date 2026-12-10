use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::catalog::{Category, Offer, Retailer};

#[derive(Default, Deserialize, Serialize)]
pub struct History {
    pub low: u64,
    pub last: u64,
    pub change: i64,
}

#[derive(Default, Deserialize, Serialize)]
pub struct Snapshot {
    pub offers: Vec<Offer>,
    pub history: BTreeMap<String, History>,
    #[serde(default)]
    pub checked: BTreeMap<Retailer, u64>,
    #[serde(default, skip_serializing)]
    updated: Option<u64>,
}

impl Snapshot {
    pub fn offers_from(&self, retailer: Retailer) -> impl Iterator<Item = &Offer> {
        self.offers
            .iter()
            .filter(move |offer| offer.retailer == retailer)
    }

    fn record(&mut self, retailer: Retailer, offers: Vec<Offer>, complete: bool) {
        for offer in &offers {
            let Some(price) = offer.tracked_price() else {
                continue;
            };
            let history = self.history.entry(offer.history_key()).or_insert(History {
                low: price,
                last: price,
                change: 0,
            });
            history.change = price as i64 - history.last as i64;
            history.last = price;
            history.low = history.low.min(price);
        }
        let refreshed_ids: HashSet<_> = offers.iter().map(|offer| offer.id.as_str()).collect();
        self.offers.retain(|offer| {
            offer.retailer != retailer || (!complete && !refreshed_ids.contains(offer.id.as_str()))
        });
        self.offers.extend(offers);
        if complete {
            self.checked.insert(retailer, now());
        }
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub type State = [Snapshot; 2];

pub fn state_path() -> Result<PathBuf> {
    let dir = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))
        .context("could not find a state directory (XDG_STATE_HOME or HOME)")?;
    Ok(dir.join("ram-gpu-watch").join("prices.json"))
}

pub fn load(path: &Path) -> Result<State> {
    match File::open(path) {
        Ok(file) => {
            // Files written by the unmerged PS5 Pro branch have a third section; ignore it.
            let mut sections: Vec<serde_json::Value> =
                serde_json::from_reader(io::BufReader::new(file))
                    .context("reading saved prices")?;
            sections.truncate(State::default().len());
            let mut state: State = serde_json::from_value(serde_json::Value::Array(sections))
                .context("reading saved prices")?;
            let ram = &mut state[Category::Ram.index()];
            ram.offers
                .retain(|offer| !crate::catalog::is_laptop_ram(&offer.title));
            for offer in &mut ram.offers {
                if offer.ram_gb.is_none() {
                    offer.ram_gb = Category::Ram.ram_capacity(&offer.title, "");
                }
            }
            for snapshot in &mut state {
                if let Some(timestamp) = snapshot.updated.take() {
                    snapshot
                        .checked
                        .entry(Retailer::Paradigit)
                        .or_insert(timestamp);
                }
            }
            Ok(state)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(State::default()),
        Err(error) => Err(error).context("opening saved prices"),
    }
}

pub fn update(
    path: &Path,
    category: Category,
    retailer: Retailer,
    offers: Vec<Offer>,
    complete: bool,
    state: &mut State,
) -> Result<()> {
    let index = category.index();
    let mut offers = Some(offers);
    let result = (|| {
        let dir = path.parent().context("missing state directory")?;
        fs::create_dir_all(dir)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("prices.lock"))?;
        lock.lock()?;
        let mut saved = load(path)?;
        saved[index].record(retailer, offers.take().unwrap(), complete);
        let result = write(path, dir, &saved);
        state[index] = std::mem::take(&mut saved[index]);
        result
    })();
    if let Some(offers) = offers {
        state[index].record(retailer, offers, complete);
    }
    result.context("saving price history")
}

fn write(path: &Path, dir: &Path, state: &State) -> Result<()> {
    let mut file = NamedTempFile::new_in(dir)?;
    serde_json::to_writer(file.as_file_mut(), state)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests;
