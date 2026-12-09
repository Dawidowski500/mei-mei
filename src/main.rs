mod alerts;
mod catalog;
mod discord;
mod fx;
mod state;

use std::{sync::mpsc::Sender, thread, time::Duration};

use anyhow::Result;
use catalog::{Catalog, Category, Retailer, fetch};
use clap::Parser;

#[derive(Parser)]
#[command(
    version,
    about = "Post Irish DDR5, RX 9070 XT and PS5 Pro price alerts to Discord"
)]
struct Args {
    /// Minutes between refreshes
    #[arg(long, default_value_t = 15, value_parser = clap::value_parser!(u64).range(1..=1440))]
    interval: u64,
    /// Maximum RAM and GPU catalog pages per retailer (Amazon and Scan check one page)
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u8).range(1..=12))]
    pages: u8,
    /// Check once for deals and post alerts to Discord
    #[arg(long)]
    check: bool,
    /// Post Discord alerts periodically (the default)
    #[arg(long = "watch-alerts", conflicts_with = "check")]
    _watch_alerts: bool,
}

enum Refresh {
    Catalog(Category, Retailer, Result<Catalog>),
    ExchangeRate(Result<(fx::Rate, String)>),
}

const RAM_CAPACITIES: [u16; 4] = [8, 16, 32, 64];

fn main() -> Result<()> {
    let args = Args::parse();
    let interval = (!args.check).then(|| Duration::from_secs(args.interval * 60));
    alerts::run(&state::state_path()?, args.pages, interval)
}

/// RAM and GPU stores check both of those categories. The PS5 Pro retailers check only PS5 Pro.
fn refresh_jobs() -> Vec<(Retailer, &'static [Category])> {
    let ram_and_gpu = Retailer::ALL
        .into_iter()
        .map(|retailer| (retailer, Category::ALL.as_slice()));
    let ps5_pro = Retailer::PS5_PRO
        .into_iter()
        .map(|retailer| (retailer, [Category::Ps5Pro].as_slice()));
    ram_and_gpu.chain(ps5_pro).collect()
}

fn start_refresh(sender: &Sender<Refresh>, pages: u8) {
    let fx_sender = sender.clone();
    thread::spawn(move || {
        let _ = fx_sender.send(Refresh::ExchangeRate(fx::fetch()));
    });
    for (retailer, categories) in refresh_jobs() {
        let sender = sender.clone();
        thread::spawn(move || {
            for &category in categories {
                let result = fetch(retailer, category, pages);
                if sender
                    .send(Refresh::Catalog(category, retailer, result))
                    .is_err()
                {
                    return;
                }
            }
        });
    }
}

fn money(currency: char, cents: u64) -> String {
    format!("{currency}{}.{:02}", cents / 100, cents % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ps5_pro_retailers_never_check_ram_or_gpu() {
        let jobs = refresh_jobs();
        for retailer in Retailer::PS5_PRO {
            let categories: Vec<_> = jobs
                .iter()
                .filter(|(store, _)| *store == retailer)
                .flat_map(|(_, categories)| categories.iter().copied())
                .collect();
            assert!(
                categories.contains(&Category::Ps5Pro),
                "{}",
                retailer.label()
            );
            if !Retailer::ALL.contains(&retailer) {
                assert_eq!(categories, [Category::Ps5Pro], "{}", retailer.label());
            }
        }
        for retailer in Retailer::ALL {
            for category in Category::ALL {
                assert!(jobs.iter().any(
                    |(store, categories)| *store == retailer && categories.contains(&category)
                ));
            }
        }
    }
}
