mod alerts;
mod catalog;
mod discord;
mod fx;
mod state;

use std::{
    collections::BTreeMap,
    io,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc::{self, Sender},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use catalog::{Availability, Catalog, Category, Offer, Retailer, fetch};
use clap::Parser;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Layout},
    style::{Color, Modifier, Style},
    widgets::{Block, Cell, Paragraph, Row, Table, TableState, Tabs, Wrap},
};
use state::{State, load, now, state_path, update};

#[derive(Parser)]
#[command(
    version,
    about = "Watch DDR5 and RX 9070 XT prices for shoppers in the Republic of Ireland"
)]
struct Args {
    /// Minutes between refreshes
    #[arg(long, default_value_t = 15, value_parser = clap::value_parser!(u64).range(1..=1440))]
    interval: u64,
    /// Maximum catalog pages per category per retailer (Amazon and Scan check one page)
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u8).range(1..=12))]
    pages: u8,
    /// Check once for deals and post alerts to Discord
    #[arg(long, conflicts_with = "watch_alerts")]
    check: bool,
    /// Post Discord alerts periodically without opening the TUI
    #[arg(long)]
    watch_alerts: bool,
}

enum Refresh {
    Catalog(Category, Retailer, Result<Catalog>),
    ExchangeRate(Result<(fx::Rate, String)>),
}

const RAM_CAPACITIES: [(Option<u16>, &str); 5] = [
    (None, "All RAM"),
    (Some(8), "8 GB"),
    (Some(16), "16 GB"),
    (Some(32), "32 GB"),
    (Some(64), "64 GB"),
];

struct App {
    state: State,
    path: PathBuf,
    exchange_rate: Option<fx::Rate>,
    category: Category,
    table: TableState,
    retailer: Option<Retailer>,
    ram_capacity: usize,
    pending: usize,
    errors: [BTreeMap<Retailer, String>; 2],
    notice: Option<String>,
    next_refresh: Instant,
    interval: Duration,
    pages: u8,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let path = state_path()?;
    if args.check || args.watch_alerts {
        let interval = args
            .watch_alerts
            .then(|| Duration::from_secs(args.interval * 60));
        return alerts::run(&path, args.pages, interval);
    }
    let (mut state, notice) = match load(&path) {
        Ok(state) => (state, None),
        Err(error) => (State::default(), Some(format!("{error:#}"))),
    };
    let exchange_rate = fx::load(&path.with_file_name("eur-gbp.xml"));
    for snapshot in &mut state {
        snapshot.sort_offers(exchange_rate.as_ref());
    }
    let app = App {
        state,
        path,
        exchange_rate,
        category: Category::Ram,
        table: TableState::default().with_selected(Some(0)),
        pending: 0,
        errors: Default::default(),
        retailer: None,
        ram_capacity: 0,
        notice,
        next_refresh: Instant::now(),
        interval: Duration::from_secs(args.interval * 60),
        pages: args.pages,
    };

    let terminal = ratatui::try_init().context("opening the terminal")?;
    let result = run(terminal, app);
    let restored = ratatui::try_restore().context("restoring the terminal");
    result.and(restored)
}

fn run(mut terminal: DefaultTerminal, mut app: App) -> Result<()> {
    let (sender, receiver) = mpsc::channel();
    loop {
        while let Ok(refresh) = receiver.try_recv() {
            app.pending -= 1;
            match refresh {
                Refresh::Catalog(category, retailer, result) => {
                    app.receive(category, retailer, result)
                }
                Refresh::ExchangeRate(result) => app.receive_rate(result),
            }
        }
        if app.pending == 0 && Instant::now() >= app.next_refresh {
            app.refresh(&sender);
        }
        terminal.draw(|frame| app.draw(frame))?;
        if !event::poll(Duration::from_millis(250))? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return Ok(()),
            KeyCode::Char('c') if app.category == Category::Ram => {
                app.ram_capacity = (app.ram_capacity + 1) % RAM_CAPACITIES.len();
                app.table = TableState::default().with_selected(Some(0));
                app.notice = None;
            }
            KeyCode::Tab | KeyCode::Left | KeyCode::Right => {
                app.category = Category::ALL[1 - app.category.index()];
                app.table = TableState::default().with_selected(Some(0));
            }
            KeyCode::Down | KeyCode::Char('j') => app.move_selection(1),
            KeyCode::Up | KeyCode::Char('k') => app.move_selection(-1),
            KeyCode::Char('r') if app.pending == 0 => app.refresh(&sender),
            KeyCode::Char('s') => app.cycle_store(),
            KeyCode::Char('b') => app.open_store(),
            KeyCode::Enter => app.open_selection(),
            _ => {}
        }
    }
}

fn start_refresh(sender: &Sender<Refresh>, pages: u8) {
    let fx_sender = sender.clone();
    thread::spawn(move || {
        let _ = fx_sender.send(Refresh::ExchangeRate(fx::fetch()));
    });
    for retailer in Retailer::ALL {
        let sender = sender.clone();
        thread::spawn(move || {
            for category in Category::ALL {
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

impl App {
    fn refresh(&mut self, sender: &Sender<Refresh>) {
        self.pending = Category::ALL.len() * Retailer::ALL.len() + 1;
        self.next_refresh = Instant::now() + self.interval;
        start_refresh(sender, self.pages);
    }

    fn receive(&mut self, category: Category, retailer: Retailer, result: Result<Catalog>) {
        let index = category.index();
        let error = match result {
            Ok(catalog) => {
                let key = self.selected_offer().map(Offer::history_key);
                let result = update(
                    &self.path,
                    category,
                    retailer,
                    catalog.offers,
                    catalog.warning.is_none(),
                    &mut self.state,
                );
                self.state[index].sort_offers(self.exchange_rate.as_ref());
                if category == self.category {
                    self.restore_selection(key);
                }
                result
                    .err()
                    .map(|error| format!("{error:#}"))
                    .or(catalog.warning)
            }
            Err(error) => Some(format!("Refresh failed · {error:#}")),
        };
        if let Some(error) = error {
            self.errors[index].insert(retailer, error);
        } else {
            self.errors[index].remove(&retailer);
        }
    }

    fn receive_rate(&mut self, result: Result<(fx::Rate, String)>) {
        let Ok((rate, xml)) = result else {
            return;
        };
        let key = self.selected_offer().map(Offer::history_key);
        if let Err(error) = fx::save(&self.path.with_file_name("eur-gbp.xml"), &xml) {
            self.notice = Some(format!("Could not save the ECB rate · {error:#}"));
        }
        self.exchange_rate = Some(rate);
        for snapshot in &mut self.state {
            snapshot.sort_offers(self.exchange_rate.as_ref());
        }
        self.restore_selection(key);
    }

    fn restore_selection(&mut self, key: Option<String>) {
        let row = key.and_then(|key| {
            self.visible_offers()
                .position(|offer| offer.history_key() == key)
        });
        self.table.select(Some(row.unwrap_or(0)));
    }

    fn visible_offers(&self) -> impl Iterator<Item = &Offer> {
        self.state[self.category.index()].offers_for(self.retailer, self.ram_filter())
    }

    fn ram_filter(&self) -> Option<u16> {
        match self.category {
            Category::Ram => RAM_CAPACITIES[self.ram_capacity].0,
            Category::Gpu => None,
        }
    }

    fn selected_offer(&self) -> Option<&Offer> {
        self.visible_offers().nth(self.table.selected()?)
    }

    fn cycle_store(&mut self) {
        self.retailer = match self.retailer {
            None => Retailer::ALL.first().copied(),
            Some(store) => Retailer::ALL
                .iter()
                .copied()
                .skip_while(|retailer| *retailer != store)
                .nth(1),
        };
        self.table = TableState::default().with_selected(Some(0));
        self.notice = None;
    }

    fn move_selection(&mut self, direction: isize) {
        let count = self.visible_offers().count();
        if count > 0 {
            let current = self.table.selected().unwrap_or(0);
            let next = current.saturating_add_signed(direction).min(count - 1);
            self.table.select(Some(next));
        }
    }

    fn open_store(&mut self) {
        let store = self
            .retailer
            .or_else(|| self.selected_offer().map(|offer| offer.retailer));
        if let Some(store) = store {
            self.open(&store.url(self.category, 1));
        }
    }

    fn open_selection(&mut self) {
        if let Some(url) = self.selected_offer().map(|offer| offer.url.clone()) {
            self.open(&url);
        } else {
            self.open_store();
        }
    }

    fn open(&mut self, url: &str) {
        self.notice = open_browser(url)
            .err()
            .map(|error| format!("Could not open browser · {error}"));
    }

    fn draw(&mut self, frame: &mut Frame) {
        let show_ram_filter = self.category == Category::Ram;
        let [header, capacity, list, status, controls] = Layout::vertical([
            Constraint::Length(3),
            Constraint::Length(u16::from(show_ram_filter)),
            Constraint::Min(2),
            Constraint::Length(5),
            Constraint::Length(1),
        ])
        .areas(frame.area());

        let tabs = Tabs::new(Category::ALL.map(Category::label))
            .select(self.category.index())
            .block(Block::bordered().title(" Price Watch · Republic of Ireland "))
            .highlight_style(Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD));
        frame.render_widget(tabs, header);

        if show_ram_filter {
            let capacities = Tabs::new(RAM_CAPACITIES.map(|(_, label)| label))
                .select(self.ram_capacity)
                .highlight_style(Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD));
            frame.render_widget(capacities, capacity);
        }

        let index = self.category.index();
        let count = self.visible_offers().count();
        let shop_label = self.retailer.map_or("All stores", Retailer::label);
        let rate_label = if self.retailer.is_none_or(|store| store.currency() == '£') {
            self.exchange_rate.as_ref().map_or_else(
                || " · GBP rate unavailable".to_owned(),
                |rate| format!(" · ECB {}", rate.date),
            )
        } else {
            String::new()
        };
        let block =
            Block::bordered().title(format!(" {shop_label} · {count} listings{rate_label} "));
        if count == 0 {
            let message = if self.pending > 0 {
                "Checking prices…"
            } else if self.ram_filter().is_some() {
                "No matching listings. Press c to change capacity or s to switch stores."
            } else {
                "No matching listings. Press s to switch stores or r to retry."
            };
            frame.render_widget(Paragraph::new(message).block(block), list);
        } else {
            let hide_stock = list.width < 65;
            let rows = self.state[index]
                .offers_for(self.retailer, self.ram_filter())
                .map(|offer| {
                    let currency = offer.retailer.currency();
                    let stock = offer.availability();
                    let item = offer.price.map_or_else(
                        || "—".into(),
                        |price| listing_price(currency, price, self.exchange_rate.as_ref()),
                    );
                    let delivered = match (offer.delivered(), offer.price) {
                        (Some(total), _) => {
                            listing_price(currency, total, self.exchange_rate.as_ref())
                        }
                        (None, Some(_)) => "Checkout".into(),
                        (None, None) => "—".into(),
                    };
                    let mut cells = vec![
                        Cell::from(offer.title.as_str()),
                        Cell::from(offer.retailer.label()),
                        Cell::from(item),
                        Cell::from(delivered),
                    ];
                    if !hide_stock {
                        cells.push(
                            Cell::from(stock.label()).style(Style::new().fg(match stock {
                                Availability::InStock => Color::Green,
                                Availability::Incoming => Color::Yellow,
                                _ => Color::DarkGray,
                            })),
                        );
                    }
                    Row::new(cells)
                });
            let mut labels = vec!["Listing", "Store", "Item ↑", "Delivered"];
            let mut widths = vec![
                Constraint::Min(9),
                Constraint::Length(if list.width >= 65 { 12 } else { 10 }),
                Constraint::Length(11),
                Constraint::Length(11),
            ];
            if !hide_stock {
                labels.push("Stock");
                widths.push(Constraint::Length(12));
            }
            let table = Table::new(rows, widths)
                .header(
                    Row::new(labels)
                        .style(Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
                )
                .block(block)
                .row_highlight_style(Style::new().add_modifier(Modifier::REVERSED))
                .highlight_symbol("› ");
            frame.render_stateful_widget(table, list, &mut self.table);
        }

        let snapshot = &self.state[index];
        let selection = self.selected_offer();
        let store = self
            .retailer
            .or_else(|| selection.map(|offer| offer.retailer));
        let refresh = if self.pending > 0 {
            "Refreshing…".into()
        } else {
            format!(
                "Next check in {}m",
                self.next_refresh
                    .saturating_duration_since(Instant::now())
                    .as_secs()
                    .div_ceil(60)
            )
        };
        let problems = self.errors[index].len();
        let freshness = store.map_or_else(
            || "Republic of Ireland".into(),
            |store| {
                snapshot.checked.get(&store).map_or_else(
                    || format!("{} · No complete check yet", store.label()),
                    |timestamp| {
                        format!(
                            "{} · Checked {}m ago",
                            store.label(),
                            now().saturating_sub(*timestamp) / 60
                        )
                    },
                )
            },
        );
        let mut lines = vec![format!("{freshness} · {refresh}")];
        if let Some(error) = self
            .notice
            .as_deref()
            .or_else(|| store.and_then(|store| self.errors[index].get(&store).map(String::as_str)))
        {
            lines.push(error.to_owned());
        } else if problems > 0 {
            lines.push(format!(
                "{problems} stores with refresh issues · s to inspect"
            ));
        }
        if let Some(offer) = selection {
            let currency = offer.retailer.currency();
            let delivery = offer.shipping_cost().map_or_else(
                || "Check Irish delivery, VAT and any fees at checkout".into(),
                |shipping| format!("{} delivery", money(currency, shipping)),
            );
            lines.push(offer.title.clone());
            lines.push(match offer.price {
                Some(price) if currency == '£' && self.exchange_rate.is_some() => {
                    format!("{} item · {delivery}", money(currency, price))
                }
                Some(_) => delivery,
                None => offer.availability().label().into(),
            });
            if let Some(history) = snapshot.history.get(&offer.history_key()) {
                let basis = if offer.retailer == Retailer::Paradigit {
                    "Delivered"
                } else {
                    "Item"
                };
                lines.push(format!(
                    "{basis} low {} · Change {}",
                    money(currency, history.low),
                    change(currency, history.change)
                ));
            }
        }
        frame.render_widget(
            Paragraph::new(lines.join(
                "
",
            ))
            .wrap(Wrap { trim: true }),
            status,
        );
        frame.render_widget(
            Paragraph::new(if show_ram_filter {
                "Tab category   c capacity   s store   ↑↓ select   Enter open   b browse   r refresh   q quit"
            } else {
                "Tab category   s store   ↑↓ select   Enter open   b browse   r refresh   q quit"
            })
            .style(Style::new().fg(Color::Cyan)),
            controls,
        );
    }
}

fn money(currency: char, cents: u64) -> String {
    format!("{currency}{}.{:02}", cents / 100, cents % 100)
}

fn listing_price(currency: char, cents: u64, rate: Option<&fx::Rate>) -> String {
    if currency == '£'
        && let Some(euros) = rate.and_then(|rate| rate.to_eur(cents))
    {
        return format!("≈{}", money('€', euros));
    }
    money(currency, cents)
}

fn change(currency: char, cents: i64) -> String {
    match cents.cmp(&0) {
        std::cmp::Ordering::Less => format!("−{}", money(currency, cents.unsigned_abs())),
        std::cmp::Ordering::Equal => "—".into(),
        std::cmp::Ordering::Greater => format!("+{}", money(currency, cents.unsigned_abs())),
    }
}

fn open_browser(url: &str) -> io::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = Command::new(opener)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
