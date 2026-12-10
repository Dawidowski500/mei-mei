use super::*;
use crate::catalog::{RamTier, Retailer};

fn offer(retailer: Retailer, price: u64) -> Offer {
    Offer {
        id: "1".into(),
        title: "Test part DDR5 6000MHz CL30".into(),
        url: "https://example.com/product".into(),
        price: Some(price),
        stock: Availability::InStock,
        retailer,
        shipping: None,
        ram_gb: None,
    }
}

#[test]
fn thresholds_distinguish_delivered_from_checkout_prices() {
    let limits = Thresholds::default();
    let mut gpu = offer(Retailer::Paradigit, 84_005);
    let target = limits.target(Category::Gpu, &gpu).unwrap();
    assert_eq!(target, 85_000);
    assert_eq!(
        observe(&gpu, None).under(target),
        Observation::AboveOrUnavailable
    );
    gpu.price = Some(84_004);
    assert_eq!(
        observe(&gpu, None).under(target),
        Observation::Priced {
            cents: 84_999,
            delivered: true
        }
    );

    let uk = offer(Retailer::Overclockers, 60_000);
    let rate =
        fx::parse(r#"<Cube time="2026-12-09"><Cube currency="GBP" rate="0.8"/></Cube>"#).unwrap();
    assert_eq!(observe(&uk, None).under(target), Observation::Unknown);
    assert_eq!(
        observe(&uk, Some(&rate)).under(target),
        Observation::Priced {
            cents: 75_000,
            delivered: false
        }
    );

    let mut ram = offer(Retailer::MemoryC, 0);
    for (capacity, target) in [(16, 15_000), (32, 30_000), (64, 60_000)] {
        ram.ram_gb = Some(capacity);
        assert_eq!(limits.target(Category::Ram, &ram), Some(target));
        ram.price = Some(target);
        assert_eq!(
            observe(&ram, None).under(target),
            Observation::AboveOrUnavailable
        );
        ram.price = Some(target - 1);
        assert_eq!(
            observe(&ram, None).under(target),
            Observation::Priced {
                cents: target - 1,
                delivered: false
            }
        );
    }
    ram.ram_gb = Some(8);
    assert_eq!(limits.target(Category::Ram, &ram), None);
}

#[test]
fn current_best_includes_amazon_above_the_alert_target_and_excludes_unavailable_offers() {
    let target = 85_000;
    let amazon = Offer {
        stock: Availability::Unknown,
        ..offer(Retailer::AmazonIe, 86_000)
    };
    let unavailable = Offer {
        stock: Availability::Unavailable,
        ..offer(Retailer::AmazonDe, 70_000)
    };
    let uk = offer(Retailer::AmazonUk, 69_600);
    let rate =
        fx::parse(r#"<Cube time="2026-12-09"><Cube currency="GBP" rate="0.8"/></Cube>"#).unwrap();
    let other = offer(Retailer::Paradigit, 84_105);
    let mut best = BestListings::new(&Thresholds::default(), BTreeSet::new());
    for listing in [&unavailable, &other, &uk, &amazon] {
        assert_eq!(
            consider_listing(&mut best, Category::Gpu, listing, Some(target), Some(&rate)),
            Observation::AboveOrUnavailable,
        );
    }
    assert_eq!(best.all[&None].0.retailer, "Paradigit");
    assert_eq!(best.other[&None].0.retailer, "Paradigit");
    let (deal, limit) = &best.amazon[&None];
    assert_eq!(deal.retailer, "Amazon IE");
    assert_eq!(deal.cents, 86_000);
    assert!(!deal.delivered);
    assert!(deal.cents > limit.unwrap());
}

#[test]
fn eight_gb_is_compared_without_enabling_alerts() {
    let thresholds = Thresholds::default();
    let mut listing = offer(Retailer::AmazonDe, 12_000);
    listing.ram_gb = Some(8);
    let mut best = BestListings::new(&thresholds, BTreeSet::new());
    let target = thresholds.target(Category::Ram, &listing);
    assert_eq!(
        consider_listing(&mut best, Category::Ram, &listing, target, None),
        Observation::AboveOrUnavailable
    );
    assert_eq!(
        best.all[&Some((8, RamTier::Good))].0.watch,
        "8 GB DDR5 · Good"
    );
    assert_eq!(best.amazon[&Some((8, RamTier::Good))].0.cents, 12_000);
    assert_eq!(
        best.watch_labels(),
        [
            "RX 9070 XT",
            "8 GB DDR5 · Good",
            "8 GB DDR5 · Mid",
            "16 GB DDR5 · Good",
            "16 GB DDR5 · Mid",
            "32 GB DDR5 · Good",
            "32 GB DDR5 · Mid",
            "64 GB DDR5 · Good",
            "64 GB DDR5 · Mid"
        ]
    );
}

#[test]
fn failed_amazon_checks_only_fill_missing_fresh_comparisons() {
    let thresholds = Thresholds::default();
    let mut prices = state::State::default();
    let ram = &mut prices[Category::Ram.index()];
    ram.checked.insert(Retailer::AmazonDe, 100);
    ram.checked.insert(Retailer::AmazonIe, 200);
    ram.offers = vec![
        Offer {
            ram_gb: Some(16),
            ..offer(Retailer::AmazonDe, 10_000)
        },
        Offer {
            ram_gb: Some(32),
            ..offer(Retailer::AmazonDe, 20_000)
        },
        Offer {
            ram_gb: Some(32),
            ..offer(Retailer::AmazonIe, 19_000)
        },
        Offer {
            ram_gb: Some(64),
            stock: Availability::Unavailable,
            ..offer(Retailer::AmazonDe, 8_000)
        },
    ];
    let fresh = Offer {
        ram_gb: Some(16),
        ..offer(Retailer::AmazonIe, 13_000)
    };
    let mut best = BestListings::new(&thresholds, BTreeSet::new());
    consider_listing(&mut best, Category::Ram, &fresh, Some(15_000), None);
    best.add_amazon_fallbacks(&prices, &[(Category::Ram, Retailer::AmazonDe)], None);

    assert_eq!(best.amazon[&Some((16, RamTier::Good))].0.cents, 13_000);
    assert_eq!(best.amazon[&Some((16, RamTier::Good))].0.cached_at, None);
    assert_eq!(best.amazon[&Some((32, RamTier::Good))].0.cents, 20_000);
    assert_eq!(
        best.amazon[&Some((32, RamTier::Good))].0.cached_at,
        Some(100)
    );
    assert!(!best.amazon.contains_key(&Some((64, RamTier::Good))));
    assert!(!best.all.contains_key(&Some((32, RamTier::Good))));
}

#[test]
fn deduplication_persists_and_rearms_after_stock_or_price_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("discord-123.json");
    let key = "RX 9070 XT:Scan UK:gpu";
    let qualifying = || Observation::Priced {
        cents: 70_000,
        delivered: false,
    };
    let mut active = BTreeSet::new();
    assert!(
        record(&mut active, key.into(), qualifying(), |_, _| anyhow::bail!(
            "Discord unavailable"
        ))
        .is_err()
    );
    assert!(!active.contains(key));
    assert_eq!(
        record(&mut active, key.into(), qualifying(), |_, _| Ok(())).unwrap(),
        Some(true)
    );
    save_json(&path, &active).unwrap();

    let mut active = read_json(&path).unwrap().unwrap();
    assert_eq!(
        record(
            &mut active,
            key.into(),
            Observation::Unknown,
            |_, _| unreachable!()
        )
        .unwrap(),
        None
    );
    assert_eq!(
        record(&mut active, key.into(), qualifying(), |_, _| unreachable!()).unwrap(),
        None
    );
    assert_eq!(
        record(
            &mut active,
            key.into(),
            Observation::AboveOrUnavailable,
            |_, _| unreachable!()
        )
        .unwrap(),
        Some(false)
    );
    assert_eq!(
        record(&mut active, key.into(), qualifying(), |_, _| Ok(())).unwrap(),
        Some(true)
    );
}
#[test]
fn config_with_a_ps5_pro_target_still_loads_and_is_not_reported() {
    let config: Thresholds =
        serde_json::from_str(r#"{"gpu_under_eur": 800, "ps5_pro_under_eur": 750}"#).unwrap();
    assert_eq!(config.gpu_under_eur, Some(800));
    assert!(!serde_json::to_string(&config).unwrap().contains("ps5"));
}

#[test]
fn scan_report_matches_the_shape_the_discord_launcher_reads() {
    let thresholds = Thresholds {
        gpu_under_eur: Some(850),
        ram_under_eur: BTreeMap::from([(16, 150), (32, 300)]),
        ps5_pro_under_eur: None,
    };
    let deal = Deal {
        watch: "RX 9070 XT".into(),
        title: "Test RX 9070 XT",
        url: "https://example.com/gpu",
        retailer: "Paradigit",
        cents: 84_999,
        delivered: true,
        estimated: false,
        cached_at: None,
    };
    let report = ScanReport {
        checked_at: 1_796_800_000,
        complete: 14,
        partial: 1,
        failed: 2,
        sent: 1,
        notification_failed: false,
        targets: &thresholds,
        deals: vec![&deal],
        current_best: vec![&deal],
        amazon_best: vec![],
        other_best: vec![&deal],
        amazon_failed: vec![],
        amazon_uk_rate_missing: false,
        comparison_watches: vec!["RX 9070 XT".into()],
    };
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/fixtures/scan_report.json")).unwrap();
    assert_eq!(serde_json::to_value(&report).unwrap(), expected);
}

#[test]
fn slow_ram_and_listings_marked_fake_are_not_shown_or_alerted() {
    let ram = |url: &str, title: &str, price| Offer {
        url: url.into(),
        title: title.into(),
        ram_gb: Some(32),
        ..offer(Retailer::AmazonDe, price)
    };
    let fake = ram("https://example.com/fake", "DDR5 6000MHz CL30", 1_000);
    let slow = ram("https://example.com/slow", "DDR5 4800MHz CL40", 2_000);
    let mid = ram("https://example.com/mid", "DDR5 5600MHz CL40", 3_000);
    let good = ram("https://example.com/good", "DDR5 6000MHz CL30", 4_000);
    let mut best = BestListings::new(&Thresholds::default(), BTreeSet::from([fake.url.clone()]));
    for (listing, alerts) in [(&fake, false), (&slow, false), (&mid, true), (&good, true)] {
        let observation = consider_listing(&mut best, Category::Ram, listing, Some(30_000), None);
        assert_eq!(observation != Observation::AboveOrUnavailable, alerts);
    }
    assert_eq!(best.all[&Some((32, RamTier::Good))].0.url, good.url);
    assert_eq!(best.all[&Some((32, RamTier::Mid))].0.url, mid.url);
    assert_eq!(best.all.len(), 2);
}
