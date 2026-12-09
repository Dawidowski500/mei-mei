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

fn start_refresh(sender: &Sender<Refresh>, pages: u8) {
    let fx_sender = sender.clone();
    thread::spawn(move || {
        let _ = fx_sender.send(Refresh::ExchangeRate(fx::fetch()));
    });
    for (retailer, categories) in Retailer::ALL
        .into_iter()
        .map(|retailer| (retailer, Category::ALL.as_slice()))
        .chain(
            Retailer::PS5_PRO
                .into_iter()
                .map(|retailer| (retailer, [Category::Ps5Pro].as_slice())),
        )
    {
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
