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
mod tests {
    use super::*;
    use crate::catalog::Availability;

    fn offer(retailer: Retailer, id: &str, price: u64) -> Offer {
        Offer {
            id: id.into(),
            title: "Test listing".into(),
            url: "https://example.com/".into(),
            price: Some(price),
            stock: Availability::InStock,
            retailer,
            shipping: None,
            ram_gb: None,
        }
    }

    #[test]
    fn refresh_preserves_history_and_other_stores_and_categories_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prices.json");
        let p = Retailer::Paradigit;
        let a = Retailer::AmazonUk;
        let mut watcher = State::default();
        let mut another_watcher = State::default();
        update(
            &path,
            Category::Ram,
            p,
            vec![offer(p, "1", 10000)],
            true,
            &mut watcher,
        )
        .unwrap();
        update(
            &path,
            Category::Gpu,
            p,
            vec![offer(p, "1", 80000)],
            true,
            &mut another_watcher,
        )
        .unwrap();
        update(
            &path,
            Category::Ram,
            a,
            vec![offer(a, "1", 9500)],
            true,
            &mut another_watcher,
        )
        .unwrap();
        update(
            &path,
            Category::Ram,
            p,
            vec![offer(p, "1", 12000)],
            true,
            &mut watcher,
        )
        .unwrap();

        let saved = load(&path).unwrap();
        assert_eq!(saved[0].offers.len(), 2);
        assert_eq!(saved[0].history["1"].low, 10995);
        assert_eq!(saved[0].history["1"].change, 2000);
        assert_eq!(saved[0].history["Amazon UK:1"].low, 9500);
        assert_eq!(saved[1].offers[0].delivered(), Some(80995));
    }

    #[test]
    fn partial_refresh_retains_cached_rows_and_full_check_time() {
        let store = Retailer::MemoryC;
        let mut snapshot = Snapshot::default();
        snapshot.checked.insert(store, 10);
        snapshot.offers.push(offer(store, "2", 15000));
        snapshot.record(store, vec![offer(store, "1", 9000)], false);
        assert_eq!(snapshot.offers.len(), 2);
        assert_eq!(snapshot.checked[&store], 10);
    }

    #[test]
    fn old_cache_loads_as_paradigit_with_original_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prices.json");
        fs::write(&path, r#"[{"offers":[{"id":"1","title":"DDR5 2x16GB RAM kit","url":"https://www.paradigit.ie/","price":10000,"stock":"InStock"},{"id":"2","title":"DDR5 32GB SO DIMM","url":"https://www.amazon.ie/","price":3000,"stock":"InStock","retailer":"AmazonIe","ram_gb":32}],"history":{"1":{"low":10995,"last":10995,"change":0}},"updated":10},{"offers":[],"history":{},"updated":null}]"#).unwrap();
        let loaded = load(&path).unwrap();
        let offer = &loaded[0].offers[0];
        assert_eq!(offer.retailer, Retailer::Paradigit);
        assert_eq!(offer.delivered(), Some(10995));
        assert_eq!(loaded[0].history[&offer.history_key()].low, 10995);
        assert_eq!(loaded[0].checked[&Retailer::Paradigit], 10);
        assert_eq!(offer.ram_gb, Some(32));
        assert_eq!(loaded[0].offers_from(Retailer::Paradigit).count(), 1);
        assert_eq!(loaded[0].offers_from(Retailer::AmazonIe).count(), 0);
    }
    #[test]
    fn a_third_section_from_the_ps5_pro_branch_is_ignored_and_history_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prices.json");
        fs::write(&path, r#"[{"offers":[],"history":{"k":{"low":1,"last":2,"change":3}},"updated":5},{"offers":[],"history":{"g":{"low":7,"last":8,"change":9}},"updated":6},{"offers":[{"id":"1","title":"Sony PlayStation 5 Pro Console","url":"https://www.smythstoys.com/x","price":79900,"stock":"InStock","retailer":"Smyths"}],"history":{},"updated":null}]"#).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded[Category::Ram.index()].history["k"].low, 1);
        assert_eq!(loaded[Category::Gpu.index()].history["g"].low, 7);
        let mut state = loaded;
        let store = Retailer::Paradigit;
        update(
            &path,
            Category::Ram,
            store,
            vec![offer(store, "1", 10000)],
            true,
            &mut state,
        )
        .unwrap();
        let saved: Vec<serde_json::Value> =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.len(), 2);
        assert_eq!(
            load(&path).unwrap()[Category::Gpu.index()].history["g"].low,
            7
        );
    }
}
