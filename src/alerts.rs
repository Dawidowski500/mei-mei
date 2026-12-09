use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::{
    RAM_CAPACITIES, Refresh,
    catalog::{Availability, Category, Offer, Retailer},
    discord::Bot,
    fx, start_refresh, state,
};

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Thresholds {
    gpu_under_eur: Option<u64>,
    ram_under_eur: BTreeMap<u16, u64>,
    ps5_pro_under_eur: Option<u64>,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            gpu_under_eur: Some(850),
            ram_under_eur: BTreeMap::from([(16, 150), (32, 300), (64, 600)]),
            ps5_pro_under_eur: Some(750),
        }
    }
}

impl Thresholds {
    fn load() -> Result<Self> {
        let root = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .context("could not find the alert configuration directory")?;
        let path = root.join("ram-gpu-watch").join("alerts.json");
        let Some(config): Option<Self> = read_json(&path)? else {
            return Ok(Self::default());
        };
        ensure!(
            config
                .gpu_under_eur
                .iter()
                .chain(config.ps5_pro_under_eur.iter())
                .chain(config.ram_under_eur.values())
                .all(|eur| *eur <= u64::MAX / 100),
            "alert thresholds must fit in euro cents"
        );
        Ok(config)
    }

    fn target(&self, category: Category, offer: &Offer) -> Option<u64> {
        let euros = match category {
            Category::Gpu => self.gpu_under_eur?,
            Category::Ram => *self.ram_under_eur.get(&offer.ram_gb?)?,
            Category::Ps5Pro => self.ps5_pro_under_eur?,
        };
        euros.checked_mul(100).filter(|cents| *cents > 0)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Observation {
    Unknown,
    AboveOrUnavailable,
    Priced { cents: u64, delivered: bool },
}

impl Observation {
    fn under(self, target: u64) -> Self {
        match self {
            Self::Priced { cents, .. } if cents >= target => Self::AboveOrUnavailable,
            _ => self,
        }
    }
}

#[derive(Serialize)]
struct Deal<'a> {
    watch: String,
    title: &'a str,
    url: &'a str,
    retailer: &'static str,
    cents: u64,
    delivered: bool,
    estimated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    cached_at: Option<u64>,
}

#[derive(Serialize)]
struct ScanReport<'a> {
    checked_at: u64,
    complete: usize,
    partial: usize,
    failed: usize,
    sent: usize,
    notification_failed: bool,
    targets: &'a Thresholds,
    deals: Vec<&'a Deal<'a>>,
    current_best: Vec<&'a Deal<'a>>,
    amazon_best: Vec<&'a Deal<'a>>,
    amazon_failed: Vec<String>,
    amazon_uk_rate_missing: bool,
    comparison_watches: Vec<String>,
    ps5_pro: Vec<ConsoleListing<'a>>,
}

#[derive(Serialize)]
struct ConsoleListing<'a> {
    retailer: &'static str,
    title: Option<&'a str>,
    url: Option<&'a str>,
    cents: Option<u64>,
    stock: Availability,
    check_failed: bool,
    /// Why the last check failed or was partial, shortened for Discord.
    error: Option<String>,
    cached_at: Option<u64>,
}

/// One line of the reason a check failed, short enough for an embed field.
fn short_error(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut short: String = line.chars().take(200).collect();
    if line.chars().count() > 200 {
        short.push('…');
    }
    short
}

fn console_listings<'a>(
    catalogs: &'a [(Category, Retailer, crate::catalog::Catalog)],
    saved: &'a state::Snapshot,
    errors: &[(Retailer, String)],
) -> Vec<ConsoleListing<'a>> {
    let mut listings: Vec<_> = Retailer::PS5_PRO
        .iter()
        .map(|&retailer| {
            let fresh = catalogs
                .iter()
                .find(|(category, store, _)| *category == Category::Ps5Pro && *store == retailer);
            let select = |offer: &&Offer| (offer.stock, offer.price.unwrap_or(u64::MAX));
            let fresh_offer =
                fresh.and_then(|(_, _, catalog)| catalog.offers.iter().min_by_key(select));
            let cached = fresh
                .is_none()
                .then(|| saved.offers_from(retailer).min_by_key(select))
                .flatten();
            let offer = fresh_offer.or(cached);
            ConsoleListing {
                retailer: retailer.label(),
                title: offer.map(|offer| offer.title.as_str()),
                url: offer.map(|offer| offer.url.as_str()),
                cents: offer.and_then(|offer| offer.price),
                stock: offer.map_or(Availability::Unknown, |offer| offer.stock),
                check_failed: fresh.is_none()
                    || fresh.is_some_and(|(_, _, catalog)| catalog.warning.is_some()),
                error: errors
                    .iter()
                    .find(|(store, _)| *store == retailer)
                    .map(|(_, error)| short_error(error))
                    .or_else(|| {
                        fresh
                            .and_then(|(_, _, catalog)| catalog.warning.as_deref())
                            .map(short_error)
                    }),
                cached_at: cached.and_then(|_| saved.checked.get(&retailer).copied()),
            }
        })
        .collect();
    listings.sort_by_key(|listing| {
        (
            listing.cached_at.is_some(),
            listing.stock,
            listing.cents.unwrap_or(u64::MAX),
            listing.retailer,
        )
    });
    listings
}

fn observe(offer: &Offer, rate: Option<&fx::Rate>) -> Observation {
    match offer.availability() {
        Availability::Unavailable | Availability::Incoming => {
            return Observation::AboveOrUnavailable;
        }
        Availability::Unknown => return Observation::Unknown,
        Availability::InStock => {}
    }
    let delivered = offer.delivered();
    let Some(price) = delivered.or(offer.price) else {
        return Observation::Unknown;
    };
    let cents = if offer.retailer.currency() == '£' {
        let Some(converted) = rate.and_then(|rate| rate.to_eur(price)) else {
            return Observation::Unknown;
        };
        converted
    } else {
        price
    };
    Observation::Priced {
        cents,
        delivered: delivered.is_some(),
    }
}

type RankedListings<'a> = BTreeMap<Option<u16>, (Deal<'a>, Option<u64>)>;

struct BestListings<'a> {
    all: RankedListings<'a>,
    amazon: RankedListings<'a>,
    ram_watches: BTreeSet<u16>,
}

impl<'a> BestListings<'a> {
    fn new(thresholds: &Thresholds) -> Self {
        let ram_watches = RAM_CAPACITIES
            .into_iter()
            .chain(
                thresholds
                    .ram_under_eur
                    .iter()
                    .filter_map(|(&capacity, &target)| (target > 0).then_some(capacity)),
            )
            .collect();
        Self {
            all: BTreeMap::new(),
            amazon: BTreeMap::new(),
            ram_watches,
        }
    }

    fn watch_labels(&self) -> Vec<String> {
        std::iter::once(None)
            .chain(self.ram_watches.iter().copied().map(Some))
            .map(watch_label)
            .collect()
    }

    fn capacity(&self, category: Category, offer: &Offer) -> Option<Option<u16>> {
        match category {
            Category::Gpu => Some(None),
            Category::Ram => offer
                .ram_gb
                .filter(|capacity| self.ram_watches.contains(capacity))
                .map(Some),
            Category::Ps5Pro => None,
        }
    }

    fn add_amazon_fallbacks(
        &mut self,
        prices: &'a state::State,
        failed: &[(Category, Retailer)],
        rate: Option<&fx::Rate>,
    ) {
        let mut cached = RankedListings::new();
        for &(category, retailer) in failed {
            let snapshot = &prices[category.index()];
            let Some(&cached_at) = snapshot.checked.get(&retailer) else {
                continue;
            };
            for offer in snapshot.offers_from(retailer) {
                let Some(capacity) = self.capacity(category, offer) else {
                    continue;
                };
                if self.amazon.contains_key(&capacity) {
                    continue;
                }
                if let Observation::Priced { cents, delivered } = observe(offer, rate) {
                    rank_listing(
                        &mut cached,
                        capacity,
                        offer,
                        cents,
                        delivered,
                        None,
                        Some(cached_at),
                    );
                }
            }
        }
        self.amazon.extend(cached);
    }
}

fn watch_label(capacity: Option<u16>) -> String {
    match capacity {
        Some(capacity) => format!("{capacity} GB DDR5"),
        None => Category::Gpu.label().into(),
    }
}

fn rank_listing<'a>(
    ranking: &mut RankedListings<'a>,
    capacity: Option<u16>,
    offer: &'a Offer,
    cents: u64,
    delivered: bool,
    target: Option<u64>,
    cached_at: Option<u64>,
) {
    if ranking
        .get(&capacity)
        .is_none_or(|(old, _)| (cents, !delivered) < (old.cents, !old.delivered))
    {
        ranking.insert(
            capacity,
            (
                Deal {
                    watch: watch_label(capacity),
                    title: &offer.title,
                    url: &offer.url,
                    retailer: offer.retailer.label(),
                    cents,
                    delivered,
                    estimated: offer.retailer.currency() == '£',
                    cached_at,
                },
                target,
            ),
        );
    }
}

fn consider_listing<'a>(
    best: &mut BestListings<'a>,
    category: Category,
    offer: &'a Offer,
    target: Option<u64>,
    rate: Option<&fx::Rate>,
) -> Observation {
    let observation = observe(offer, rate);
    if let Observation::Priced { cents, delivered } = observation
        && category != Category::Ps5Pro
    {
        let Some(capacity) = best.capacity(category, offer) else {
            return Observation::AboveOrUnavailable;
        };
        for ranking in std::iter::once(&mut best.all)
            .chain(offer.retailer.is_amazon().then_some(&mut best.amazon))
        {
            rank_listing(ranking, capacity, offer, cents, delivered, target, None);
        }
    }
    target.map_or(Observation::AboveOrUnavailable, |target| {
        observation.under(target)
    })
}

pub fn run(price_path: &Path, pages: u8, interval: Option<Duration>) -> Result<()> {
    let bot = Bot::from_env()?;
    let dir = price_path
        .parent()
        .context("missing alert state directory")?;
    fs::create_dir_all(dir)?;
    let Some(interval) = interval else {
        return check(price_path, pages, &bot).map(|_| ());
    };
    let watcher = lock_file(&dir.join(format!("discord-{}.watcher.lock", bot.channel_id())))?;
    watcher
        .try_lock()
        .context("an alert watcher may already be running")?;
    Thresholds::load()?;
    eprintln!(
        "Watching for deals every {} minutes.",
        interval.as_secs() / 60
    );
    loop {
        let start = Instant::now();
        if let Err(error) = check(price_path, pages, &bot) {
            eprintln!("Alert check failed: {error:#}");
        }
        thread::sleep(interval.saturating_sub(start.elapsed()));
    }
}

fn check(price_path: &Path, pages: u8, bot: &Bot) -> Result<usize> {
    let thresholds = Thresholds::load()?;
    let lock =
        lock_file(&price_path.with_file_name(format!("discord-{}.check.lock", bot.channel_id())))?;
    lock.lock()?;
    let alert_path = price_path.with_file_name(format!("discord-{}.json", bot.channel_id()));
    let mut active: BTreeSet<String> = read_json(&alert_path)?.unwrap_or_default();
    let rate_path = price_path.with_file_name("eur-gbp.xml");
    let mut rate = fx::load(&rate_path);
    let mut prices = state::load(price_path)?;
    let (sender, receiver) = mpsc::channel();
    start_refresh(&sender, pages);
    drop(sender);

    let mut catalogs = Vec::new();
    let mut failed = 0;
    let mut amazon_failed = Vec::new();
    let mut console_errors = Vec::new();
    for refresh in receiver {
        match refresh {
            Refresh::Catalog(category, retailer, Ok(catalog)) => {
                if let Some(warning) = &catalog.warning {
                    eprintln!("{} {}: {warning}", retailer.label(), category.label());
                }
                catalogs.push((category, retailer, catalog));
            }
            Refresh::Catalog(category, retailer, Err(error)) => {
                failed += 1;
                if category == Category::Ps5Pro {
                    console_errors.push((retailer, format!("{error:#}")));
                } else if retailer.is_amazon() {
                    amazon_failed.push((category, retailer));
                }
                eprintln!("{} {}: {error:#}", retailer.label(), category.label());
            }
            Refresh::ExchangeRate(Ok((new_rate, xml))) => {
                if let Err(error) = fx::save(&rate_path, &xml) {
                    eprintln!("Could not save ECB rate: {error:#}");
                }
                rate = Some(new_rate);
            }
            Refresh::ExchangeRate(Err(error)) if rate.is_none() => {
                eprintln!("GBP alerts need an ECB exchange rate: {error:#}");
            }
            Refresh::ExchangeRate(Err(_)) => {}
        }
    }
    let mut sent = 0;
    let mut notification_error = None;
    let mut best = BestListings::new(&thresholds);
    for (category, _, catalog) in &catalogs {
        for offer in &catalog.offers {
            let key = format!("{}:{}", category.label(), offer.history_key());
            let observation = consider_listing(
                &mut best,
                *category,
                offer,
                thresholds.target(*category, offer),
                rate.as_ref(),
            );
            match record(&mut active, key, observation, |cents, delivered| {
                if notification_error.is_some() {
                    anyhow::bail!("Discord delivery paused until the next check");
                }
                bot.notify(offer, cents, delivered)
            }) {
                Ok(changed) => {
                    if let Some(notified) = changed {
                        save_json(&alert_path, &active)?;
                        sent += usize::from(notified);
                    }
                }
                Err(error) => {
                    notification_error.get_or_insert(error);
                }
            }
        }
    }
    let partial = catalogs
        .iter()
        .filter(|(_, _, catalog)| catalog.warning.is_some())
        .count();
    amazon_failed.sort_by_key(|(category, retailer)| (category.index(), *retailer));
    best.add_amazon_fallbacks(&prices, &amazon_failed, rate.as_ref());
    let report = ScanReport {
        checked_at: state::now(),
        complete: catalogs.len() - partial,
        partial,
        failed,
        sent,
        notification_failed: notification_error.is_some(),
        targets: &thresholds,
        deals: best
            .all
            .values()
            .filter_map(|(deal, target)| target.filter(|limit| deal.cents < *limit).map(|_| deal))
            .collect(),
        current_best: best.all.values().map(|(deal, _)| deal).collect(),
        amazon_best: best.amazon.values().map(|(deal, _)| deal).collect(),
        amazon_failed: amazon_failed
            .iter()
            .map(|(category, retailer)| format!("{} {}", retailer.label(), category.label()))
            .collect(),
        amazon_uk_rate_missing: rate.is_none()
            && catalogs.iter().any(|(_, retailer, catalog)| {
                *retailer == Retailer::AmazonUk
                    && catalog.offers.iter().any(|offer| {
                        offer.availability() == Availability::InStock && offer.price.is_some()
                    })
            }),
        comparison_watches: best.watch_labels(),
        ps5_pro: console_listings(
            &catalogs,
            &prices[Category::Ps5Pro.index()],
            &console_errors,
        ),
    };
    let report_path = price_path.with_file_name(format!("discord-{}.scan.json", bot.channel_id()));
    if let Err(error) = save_json(&report_path, &report) {
        eprintln!("Could not save Discord scan summary: {error:#}");
    }
    ensure!(
        !catalogs.is_empty(),
        "none of the stores could be refreshed"
    );
    for (category, retailer, catalog) in catalogs {
        if let Err(error) = state::update(
            price_path,
            category,
            retailer,
            catalog.offers,
            catalog.warning.is_none(),
            &mut prices,
        ) {
            eprintln!(
                "Could not save {} {} prices: {error:#}",
                retailer.label(),
                category.label()
            );
        }
    }
    println!("Alert check finished. {sent} notifications sent.");
    if let Some(error) = notification_error {
        return Err(error);
    }
    Ok(sent)
}

// Some(true) means a notification was sent and Some(false) means the watch was rearmed.
fn record(
    active: &mut BTreeSet<String>,
    key: String,
    observation: Observation,
    notify: impl FnOnce(u64, bool) -> Result<()>,
) -> Result<Option<bool>> {
    match observation {
        Observation::Priced { cents, delivered } if !active.contains(&key) => {
            notify(cents, delivered)?;
            active.insert(key);
            Ok(Some(true))
        }
        Observation::AboveOrUnavailable if active.remove(&key) => Ok(Some(false)),
        _ => Ok(None),
    }
}

fn lock_file(path: &Path) -> Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match File::open(path) {
        Ok(file) => serde_json::from_reader(io::BufReader::new(file))
            .map(Some)
            .with_context(|| format!("reading {}", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("opening {}", path.display())),
    }
}

fn save_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let dir = path.parent().context("missing alert state directory")?;
    let mut file = NamedTempFile::new_in(dir)?;
    serde_json::to_writer(file.as_file_mut(), value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Retailer;

    fn offer(retailer: Retailer, price: u64) -> Offer {
        Offer {
            id: "1".into(),
            title: "Test part".into(),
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
        let rate = fx::parse(r#"<Cube time="2026-12-09"><Cube currency="GBP" rate="0.8"/></Cube>"#)
            .unwrap();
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
        let rate = fx::parse(r#"<Cube time="2026-12-09"><Cube currency="GBP" rate="0.8"/></Cube>"#)
            .unwrap();
        let other = offer(Retailer::Paradigit, 84_105);
        let mut best = BestListings::new(&Thresholds::default());
        for listing in [&unavailable, &other, &uk, &amazon] {
            assert_eq!(
                consider_listing(&mut best, Category::Gpu, listing, Some(target), Some(&rate)),
                Observation::AboveOrUnavailable,
            );
        }
        assert_eq!(best.all[&None].0.retailer, "Paradigit");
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
        let mut best = BestListings::new(&thresholds);
        let target = thresholds.target(Category::Ram, &listing);
        assert_eq!(
            consider_listing(&mut best, Category::Ram, &listing, target, None),
            Observation::AboveOrUnavailable
        );
        assert_eq!(best.all[&Some(8)].0.watch, "8 GB DDR5");
        assert_eq!(best.amazon[&Some(8)].0.cents, 12_000);
        assert_eq!(
            best.watch_labels(),
            [
                "RX 9070 XT",
                "8 GB DDR5",
                "16 GB DDR5",
                "32 GB DDR5",
                "64 GB DDR5"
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
        let mut best = BestListings::new(&thresholds);
        consider_listing(&mut best, Category::Ram, &fresh, Some(15_000), None);
        best.add_amazon_fallbacks(&prices, &[(Category::Ram, Retailer::AmazonDe)], None);

        assert_eq!(best.amazon[&Some(16)].0.cents, 13_000);
        assert_eq!(best.amazon[&Some(16)].0.cached_at, None);
        assert_eq!(best.amazon[&Some(32)].0.cents, 20_000);
        assert_eq!(best.amazon[&Some(32)].0.cached_at, Some(100));
        assert!(!best.amazon.contains_key(&Some(64)));
        assert!(!best.all.contains_key(&Some(32)));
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
    fn ps5_pro_target_is_configurable_and_can_be_disabled() {
        let console = offer(Retailer::Smyths, 74_999);
        let limits = Thresholds::default();
        assert_eq!(limits.target(Category::Ps5Pro, &console), Some(75_000));
        assert_eq!(
            observe(&console, None).under(75_000),
            Observation::Priced {
                cents: 74_999,
                delivered: false
            }
        );
        let custom: Thresholds = serde_json::from_str(r#"{"ps5_pro_under_eur": 700}"#).unwrap();
        assert_eq!(custom.target(Category::Ps5Pro, &console), Some(70_000));
        assert_eq!(custom.target(Category::Gpu, &console), Some(85_000));
        let off: Thresholds = serde_json::from_str(r#"{"ps5_pro_under_eur": null}"#).unwrap();
        assert_eq!(off.target(Category::Ps5Pro, &console), None);
        // Config files written before the PS5 Pro section keep their RAM and GPU targets.
        let old: Thresholds =
            serde_json::from_str(r#"{"gpu_under_eur": 800, "ram_under_eur": {"16": 100}}"#)
                .unwrap();
        assert_eq!(old.target(Category::Gpu, &console), Some(80_000));
        assert_eq!(old.target(Category::Ps5Pro, &console), Some(75_000));
    }

    #[test]
    fn ps5_pro_listings_do_not_enter_gpu_or_ram_comparisons() {
        let thresholds = Thresholds::default();
        let mut best = BestListings::new(&thresholds);
        let console = offer(Retailer::Currys, 70_000);
        let seen = consider_listing(&mut best, Category::Ps5Pro, &console, Some(75_000), None);
        assert_eq!(
            seen,
            Observation::Priced {
                cents: 70_000,
                delivered: false
            }
        );
        assert!(best.all.is_empty() && best.amazon.is_empty());
    }

    #[test]
    fn console_panel_lists_every_irish_retailer_with_cached_rows_marked() {
        let mut saved = state::Snapshot::default();
        let mut cached = offer(Retailer::Did, 80_000);
        cached.title = "Sony PlayStation 5 Pro Console".into();
        saved.checked.insert(Retailer::Did, 42);
        saved.offers.push(cached);
        let fresh = crate::catalog::Catalog {
            offers: vec![offer(Retailer::Smyths, 79_900)],
            warning: None,
        };
        let catalogs = vec![(Category::Ps5Pro, Retailer::Smyths, fresh)];
        let errors = vec![(
            Retailer::Currys,
            "requesting the PS5 Pro listing: http status: 403".to_owned(),
        )];
        let listings = console_listings(&catalogs, &saved, &errors);
        assert_eq!(listings.len(), 6);
        assert_eq!(listings[0].retailer, "Smyths");
        assert_eq!(listings[0].cents, Some(79_900));
        assert!(!listings[0].check_failed && listings[0].cached_at.is_none());
        let did = listings
            .iter()
            .find(|l| l.retailer == "DID Electrical")
            .unwrap();
        assert!(did.check_failed);
        assert_eq!((did.cents, did.cached_at), (Some(80_000), Some(42)));
        let currys = listings.iter().find(|l| l.retailer == "Currys").unwrap();
        assert!(currys.check_failed && currys.url.is_none());
        assert_eq!(
            currys.error.as_deref(),
            Some("requesting the PS5 Pro listing: http status: 403")
        );
        assert!(listings[0].error.is_none());
    }
    #[test]
    fn scan_report_matches_the_shape_the_discord_launcher_reads() {
        let thresholds = Thresholds {
            gpu_under_eur: Some(850),
            ram_under_eur: BTreeMap::from([(16, 150), (32, 300)]),
            ps5_pro_under_eur: Some(750),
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
        let console =
            |retailer, url: Option<&'static str>, cents, stock, failed, cached_at| ConsoleListing {
                retailer,
                title: url.map(|_| "Sony PlayStation 5 Pro Console"),
                url,
                cents,
                stock,
                check_failed: failed,
                error: failed
                    .then(|| "requesting the PS5 Pro listing: http status: 403".to_owned()),
                cached_at,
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
            amazon_failed: vec![],
            amazon_uk_rate_missing: false,
            comparison_watches: vec!["RX 9070 XT".into()],
            ps5_pro: vec![
                console(
                    "Smyths",
                    Some("https://www.smythstoys.com/ps5-pro"),
                    Some(74_999),
                    Availability::InStock,
                    false,
                    None,
                ),
                console(
                    "DID Electrical",
                    Some("https://www.did.ie/ps5-pro"),
                    Some(79_999),
                    Availability::Unavailable,
                    true,
                    Some(1_796_799_000),
                ),
                console("Very", None, None, Availability::Unknown, true, None),
            ],
        };
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/scan_report.json")).unwrap();
        assert_eq!(serde_json::to_value(&report).unwrap(), expected);
    }
    #[test]
    fn long_errors_are_shortened_to_one_line() {
        assert_eq!(short_error("a\n  b\tc"), "a b c");
        let long = short_error(&"x".repeat(500));
        assert_eq!(long.chars().count(), 201);
        assert!(long.ends_with('…'));
    }
}
