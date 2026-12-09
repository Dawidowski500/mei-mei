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
use crate::fx::Rate;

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
    pub fn sort_offers(&mut self, rate: Option<&Rate>) {
        self.offers.sort_by_key(|offer| offer.sort_key(rate));
    }

    pub fn offers_for(
        &self,
        retailer: Option<Retailer>,
        ram_gb: Option<u16>,
    ) -> impl Iterator<Item = &Offer> {
        self.offers.iter().filter(move |offer| {
            retailer.is_none_or(|retailer| offer.retailer == retailer)
                && ram_gb.is_none_or(|ram_gb| offer.ram_gb == Some(ram_gb))
        })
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
        self.sort_offers(None);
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
            let mut state: State = serde_json::from_reader(io::BufReader::new(file))
                .context("reading saved prices")?;
            for offer in &mut state[Category::Ram.index()].offers {
                if offer.ram_gb.is_none() {
                    offer.ram_gb = Category::Ram.ram_capacity(&offer.title, "");
                }
            }
            for snapshot in &mut state {
                snapshot.sort_offers(None);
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
    fn cached_and_refreshed_prices_sort_before_stock_and_shipping() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prices.json");
        let mut cheap = offer(Retailer::AmazonDe, "cheap", 10000);
        cheap.stock = Availability::Unavailable;
        let mut unpriced = offer(Retailer::AmazonDe, "unpriced", 0);
        unpriced.price = None;
        let mut delivered = offer(Retailer::MemoryC, "delivery", 11000);
        delivered.shipping = Some(0);
        let mut state = State::default();
        state[0].offers = vec![
            offer(Retailer::AmazonDe, "expensive", 12000),
            unpriced,
            offer(Retailer::AmazonUk, "pounds", 9000),
            delivered,
            cheap,
        ];
        write(&path, dir.path(), &state).unwrap();

        let mut loaded = load(&path).unwrap();
        let ids = |snapshot: &Snapshot| {
            snapshot
                .offers_for(None, None)
                .map(|offer| offer.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(&loaded[0]),
            ["cheap", "delivery", "expensive", "pounds", "unpriced"]
        );
        update(
            &path,
            Category::Ram,
            Retailer::MemoryC,
            vec![offer(Retailer::MemoryC, "reduced", 8000)],
            true,
            &mut loaded,
        )
        .unwrap();
        assert_eq!(
            ids(&loaded[0]),
            ["reduced", "cheap", "expensive", "pounds", "unpriced"]
        );
        let rate =
            crate::fx::parse(r#"<Cube time="2026-12-09"><Cube currency="GBP" rate="0.8"/></Cube>"#)
                .unwrap();
        loaded[0].sort_offers(Some(&rate));
        assert_eq!(
            ids(&loaded[0]),
            ["reduced", "cheap", "pounds", "expensive", "unpriced"]
        );
        assert_eq!(loaded[0].offers[2].price, Some(9000));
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
        fs::write(&path, r#"[{"offers":[{"id":"1","title":"DDR5 2x16GB RAM kit","url":"https://www.paradigit.ie/","price":10000,"stock":"InStock"}],"history":{"1":{"low":10995,"last":10995,"change":0}},"updated":10},{"offers":[],"history":{},"updated":null}]"#).unwrap();
        let loaded = load(&path).unwrap();
        let offer = &loaded[0].offers[0];
        assert_eq!(offer.retailer, Retailer::Paradigit);
        assert_eq!(offer.delivered(), Some(10995));
        assert_eq!(loaded[0].history[&offer.history_key()].low, 10995);
        assert_eq!(loaded[0].checked[&Retailer::Paradigit], 10);
        assert_eq!(
            loaded[0]
                .offers_for(Some(Retailer::Paradigit), Some(32))
                .count(),
            1
        );
        assert_eq!(loaded[0].offers_for(None, Some(16)).count(), 0);
    }
}
