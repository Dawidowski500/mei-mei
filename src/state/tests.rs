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
