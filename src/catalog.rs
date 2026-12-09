use std::{collections::BTreeMap, sync::LazyLock, time::Duration};

use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};

mod amazon;
mod cex;
mod ps5;
mod retailers;

const PARADIGIT_DELIVERY: u64 = 995;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Retailer {
    #[default]
    Paradigit,
    MemoryC,
    Caseking,
    AmazonIe,
    AmazonDe,
    AmazonUk,
    Elara,
    Overclockers,
    Scan,
    CexIe,
    Smyths,
    Currys,
    Did,
    HarveyNorman,
    Very,
}

impl Retailer {
    pub const ALL: [Self; 10] = [
        Self::Paradigit,
        Self::MemoryC,
        Self::Caseking,
        Self::AmazonIe,
        Self::AmazonDe,
        Self::AmazonUk,
        Self::Elara,
        Self::Overclockers,
        Self::Scan,
        Self::CexIe,
    ];

    pub const PS5_PRO: [Self; 6] = [
        Self::Smyths,
        Self::Currys,
        Self::Did,
        Self::HarveyNorman,
        Self::Very,
        Self::AmazonIe,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Paradigit => "Paradigit",
            Self::MemoryC => "MemoryC",
            Self::Caseking => "Caseking",
            Self::AmazonIe => "Amazon IE",
            Self::AmazonDe => "Amazon DE",
            Self::AmazonUk => "Amazon UK",
            Self::Elara => "Elara",
            Self::Overclockers => "Overclockers",
            Self::Scan => "Scan UK",
            Self::CexIe => "CeX IE (used)",
            Self::Smyths => "Smyths",
            Self::Currys => "Currys",
            Self::Did => "DID Electrical",
            Self::HarveyNorman => "Harvey Norman",
            Self::Very => "Very",
        }
    }

    fn base(self) -> &'static str {
        match self {
            Self::Paradigit => "https://www.paradigit.ie",
            Self::MemoryC => "https://www.memoryc.ie",
            Self::Caseking => "https://www.caseking.de",
            Self::AmazonIe => "https://www.amazon.ie",
            Self::AmazonDe => "https://www.amazon.de",
            Self::AmazonUk => "https://www.amazon.co.uk",
            Self::Elara => "https://www.elara.ie",
            Self::Overclockers => "https://www.overclockers.co.uk",
            Self::Scan => "https://www.scan.co.uk",
            Self::CexIe => "https://ie.webuy.com",
            Self::Smyths => "https://www.smythstoys.com",
            Self::Currys => "https://www.currys.ie",
            Self::Did => "https://www.did.ie",
            Self::HarveyNorman => "https://www.harveynorman.ie",
            Self::Very => "https://www.very.ie",
        }
    }

    pub fn currency(self) -> char {
        match self {
            Self::AmazonUk | Self::Overclockers | Self::Scan => '£',
            _ => '€',
        }
    }

    /// The catalog page for a RAM or GPU search, or `None` when the store has no such catalog.
    pub fn url(self, category: Category, page: u8) -> Option<String> {
        let path = match self {
            Self::Paradigit => format!("/components/{}/page/{page}", category.path()?),
            Self::MemoryC => {
                let category = match category {
                    Category::Ram => "/computer-memory/ddr5/c-251",
                    Category::Gpu => "/computer-components/gpu-graphics-cards/c-158",
                    Category::Ps5Pro => return None,
                };
                if page == 1 {
                    format!("{category}?fc=IE")
                } else {
                    format!("{category}/p-{page}?fc=IE")
                }
            }
            Self::Caseking => {
                let category = match category {
                    Category::Ram => "memory/ddr5",
                    Category::Gpu => "graphics-cards/amd/rx-9000/radeon-rx-9070-xt",
                    Category::Ps5Pro => return None,
                };
                format!("/en/pc-components/{category}?page={page}")
            }
            Self::Elara | Self::Overclockers => {
                let catalog = match (self, category) {
                    (Self::Elara, Category::Ram) => {
                        "/computer-parts/memory-and-ram/desktop-ram/ddr5"
                    }
                    (Self::Elara, Category::Gpu) => {
                        "/computer-parts/graphics-and-media-cards/graphics-cards/f/amd-radeon-rx-9070-xt"
                    }
                    (Self::Overclockers, Category::Ram) => {
                        "/pc-components/ram-computer-memory/ddr5-ram"
                    }
                    (Self::Overclockers, Category::Gpu) => {
                        "/pc-components/graphics-cards/amd-graphics-cards/amd-radeon-rx-9070-xt-graphics-cards"
                    }
                    _ => return None,
                };
                if page == 1 {
                    catalog.to_owned()
                } else {
                    format!("{catalog}?page={page}")
                }
            }
            Self::Scan => match category {
                Category::Ram => {
                    "/shop/computer-hardware/memory-ram/ddr5-single-dual-channel-ram-memory-kits"
                }
                Category::Gpu => {
                    "/shop/computer-hardware/gpu-amd-gaming/amd-radeon-rx-9070-xt-graphics-cards"
                }
                Category::Ps5Pro => return None,
            }
            .to_owned(),
            Self::AmazonIe | Self::AmazonDe | Self::AmazonUk => {
                let query = match category {
                    Category::Ram => "DDR5+RAM",
                    Category::Gpu => "Radeon+RX+9070+XT",
                    Category::Ps5Pro => return None,
                };
                format!("/s?k={query}&i=computers")
            }
            Self::CexIe if category != Category::Ps5Pro => return Some(cex::SEARCH_URL.to_owned()),
            _ => return None,
        };
        Some(format!("{}{path}", self.base()))
    }

    pub fn is_amazon(self) -> bool {
        matches!(self, Self::AmazonIe | Self::AmazonDe | Self::AmazonUk)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Ram,
    Gpu,
    Ps5Pro,
}

impl Category {
    pub const ALL: [Self; 2] = [Self::Ram, Self::Gpu];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ram => "DDR5 RAM",
            Self::Gpu => "RX 9070 XT",
            Self::Ps5Pro => "PS5 Pro",
        }
    }

    fn path(self) -> Option<&'static str> {
        match self {
            Self::Ram => Some("ram"),
            Self::Gpu => Some("graphics-cards"),
            Self::Ps5Pro => None,
        }
    }

    fn matches(self, title: &str, description: &str) -> bool {
        static DDR5: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bddr\s*5\b").unwrap());
        static GPU: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\b(?:rx[\s-]*)?9070[\s-]*xt\b").unwrap());
        match self {
            Self::Ram => {
                (DDR5.is_match(title) || DDR5.is_match(description))
                    && !is_laptop_ram(title)
                    && !is_laptop_ram(description)
            }
            Self::Gpu => GPU.is_match(title),
            Self::Ps5Pro => ps5::is_console(title),
        }
    }

    pub fn ram_capacity(self, title: &str, specs: &str) -> Option<u16> {
        if self != Self::Ram {
            return None;
        }

        static KIT: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\b(\d{1,2})\s*[x×*]\s*(\d{1,4})\s*gb\b").unwrap());
        static CAPACITY: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\b(\d{1,4})\s*gb\b").unwrap());
        for text in [title, specs] {
            if let Some(kit) = KIT.captures(text) {
                let sticks = kit[1].parse::<u16>().ok()?;
                let capacity = kit[2].parse::<u16>().ok()?;
                return sticks.checked_mul(capacity).filter(|total| *total > 0);
            }
        }
        for text in [title, specs] {
            let mut capacities = CAPACITY
                .captures_iter(text)
                .filter_map(|capacity| capacity[1].parse::<u16>().ok())
                .filter(|capacity| *capacity > 0);
            if let Some(capacity) = capacities.next() {
                return capacities
                    .all(|other| other == capacity)
                    .then_some(capacity);
            }
        }
        None
    }
}

pub(crate) fn is_laptop_ram(text: &str) -> bool {
    static LAPTOP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)\b(?:so[\s\p{Pd}]*dimm|laptop|notebook(?:speicher)?|262[\s\p{Pd}]*pins?)\b",
        )
        .unwrap()
    });
    LAPTOP.is_match(text)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Availability {
    InStock,
    Incoming,
    Unavailable,
    #[default]
    Unknown,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Offer {
    pub id: String,
    pub title: String,
    pub url: String,
    pub price: Option<u64>,
    pub stock: Availability,
    #[serde(default)]
    pub retailer: Retailer,
    #[serde(default)]
    pub shipping: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_gb: Option<u16>,
}

impl Offer {
    pub fn availability(&self) -> Availability {
        if self.retailer.is_amazon()
            && self.price.is_some()
            && self.stock == Availability::Unknown
            && !ps5::is_console(&self.title)
        {
            Availability::InStock
        } else {
            self.stock
        }
    }

    pub fn shipping_cost(&self) -> Option<u64> {
        if self.retailer == Retailer::Paradigit {
            Some(PARADIGIT_DELIVERY)
        } else {
            self.shipping
        }
    }

    pub fn delivered(&self) -> Option<u64> {
        self.price?.checked_add(self.shipping_cost()?)
    }

    pub fn history_key(&self) -> String {
        if self.retailer == Retailer::Paradigit {
            self.id.clone()
        } else {
            format!("{}:{}", self.retailer.label(), self.id)
        }
    }

    pub fn tracked_price(&self) -> Option<u64> {
        // Preserve the basis for existing Paradigit history. Other stores track item prices.
        if self.retailer == Retailer::Paradigit {
            self.delivered().or(self.price)
        } else {
            self.price
        }
    }
}

pub struct Catalog {
    pub offers: Vec<Offer>,
    pub warning: Option<String>,
}

pub fn fetch(retailer: Retailer, category: Category, pages: u8) -> Result<Catalog> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .user_agent("ram-gpu-watch/0.1")
        .build()
        .into();
    if category == Category::Ps5Pro {
        return ps5::fetch(&agent, retailer);
    }
    let mut offers = BTreeMap::new();
    let mut warning = None;
    let pages = if retailer.is_amazon() || retailer == Retailer::Scan {
        1
    } else {
        pages
    };
    for page in 1..=pages {
        let url = retailer
            .url(category, page)
            .with_context(|| format!("{} has no {} catalog", retailer.label(), category.label()))?;
        let batch = (|| {
            let response = if retailer == Retailer::CexIe {
                let body =
                    cex::search_body(category, page).context("no CeX search for this category")?;
                agent
                    .post(&url)
                    .header("Content-Type", "application/json")
                    .send(body)
            } else {
                agent.get(&url).call()
            };
            let mut response = match response {
                Err(ureq::Error::StatusCode(404)) if page > 1 && retailer != Retailer::CexIe => {
                    return Ok(None);
                }
                result => result.context("requesting the catalog")?,
            };
            let body = response
                .body_mut()
                .read_to_string()
                .context("reading the catalog")?;
            if retailer == Retailer::CexIe {
                return cex::parse_page(&body, category, page).map(Some);
            }
            let offers = match retailer {
                Retailer::Paradigit => parse_page(&body, category),
                Retailer::AmazonIe | Retailer::AmazonDe | Retailer::AmazonUk => {
                    amazon::parse_page(&body, retailer, category)
                }
                _ => retailers::parse_page(&body, retailer, category),
            }?;
            let last_page = offers.is_empty() && retailer == Retailer::Elara;
            Ok(Some((offers, last_page)))
        })();
        match batch.with_context(|| format!("catalog page {page}")) {
            Ok(Some((batch, last_page))) => {
                for offer in batch {
                    offers.entry(offer.id.clone()).or_insert(offer);
                }
                if last_page {
                    break;
                }
            }
            Ok(None) => break,
            Err(error) if page > 1 => {
                warning = Some(format!("Partial refresh · {error:#}"));
                break;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(Catalog {
        offers: offers.into_values().collect(),
        warning,
    })
}

fn money_parts(whole: &str, fraction: &str) -> Option<u64> {
    let whole = whole.replace([',', '.', ' '], "").parse::<u64>().ok()?;
    let fraction = fraction.parse::<u64>().ok()?;
    let cents = whole.checked_mul(100)?.checked_add(fraction)?;
    (cents > 0 && cents <= 100_000_000).then_some(cents)
}

fn parse_page(html: &str, category: Category) -> Result<Vec<Offer>> {
    static HEADING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)(?:<a\b[^>]*>\s*)?<h3\b[^>]*>(?P<title>.*?)</h3\s*>").unwrap()
    });
    static PRODUCT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)\bhref\s*=\s*["'](?:https://www\.paradigit\.ie)?(?P<path>/[^/"'?#\s]+/(?P<id>\d+)/product)/?(?:[?#][^"']*)?["']"#).unwrap()
    });
    static PRICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix)\b(?P<euros>\d{1,5}(?:,\d{3})*)\s*\.\s*(?P<cents>\d{2}|-)
            \s*(?:incl\.?\s+VAT\s*)?€?\s*\d+(?:,\d{3})*\s*\.\s*\d{2}\s*excl\.?\s*VAT\b",
        )
        .unwrap()
    });

    let mut headings = HEADING.captures_iter(html).peekable();
    let mut product_count = 0;
    let mut price_count = 0;
    let mut offers = Vec::new();
    while let Some(heading) = headings.next() {
        let full = heading.get(0).unwrap();
        let Some(link) = PRODUCT.captures(full.as_str()) else {
            continue;
        };
        product_count += 1;
        let end = headings
            .peek()
            .map_or(html.len(), |next| next.get(0).unwrap().start());
        let description = plain_text(&html[full.end()..end]);
        let Some(price) = PRICE.captures_iter(&description).last() else {
            continue;
        };
        let euros: u64 = price["euros"].replace(',', "").parse()?;
        let cents: u64 = price["cents"].parse().unwrap_or(0);
        price_count += 1;
        let title = plain_text(&heading["title"]);
        let specs = &description[..price.get(0).unwrap().start()];
        if category.matches(&title, specs) {
            offers.push(Offer {
                id: link["id"].into(),
                ram_gb: category.ram_capacity(&title, specs),
                title,
                url: format!("{}{}", Retailer::Paradigit.base(), &link["path"]),
                price: Some(euros * 100 + cents),
                stock: stock_status(&specs.to_ascii_lowercase()),
                retailer: Retailer::Paradigit,
                shipping: None,
            });
        }
    }
    ensure!(
        product_count > 0,
        "no product listings found in the store response"
    );
    ensure!(
        price_count > 0,
        "no VAT-inclusive prices found in the store response"
    );
    Ok(offers)
}

fn stock_status(text: &str) -> Availability {
    if [
        "out of stock",
        "not in stock",
        "not available",
        "sold out",
        "no longer available",
        "temporarily unavailable",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
    {
        Availability::Unavailable
    } else if [
        "expected in",
        "expected today",
        "expected tomorrow",
        "expected on",
        "pre-order",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
    {
        Availability::Incoming
    } else if text.contains("expected delivery:") || text.contains("in stock") {
        Availability::InStock
    } else {
        Availability::Unknown
    }
}

fn plain_text(html: &str) -> String {
    static TAGS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?is)<!--.*?-->|<script\b[^>]*>.*?</script\s*>|<style\b[^>]*>.*?</style\s*>|<[^>]+>",
        )
        .unwrap()
    });
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&(#x[0-9a-fA-F]+|#\d+|[a-zA-Z]+);").unwrap());
    let text = TAGS.replace_all(html, " ");
    let text = ENTITY.replace_all(&text, |entity: &regex::Captures<'_>| {
        let decoded = match &entity[1] {
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" | "thinsp" => Some(' '),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "euro" => Some('€'),
            "pound" => Some('£'),
            "ndash" | "mdash" | "minus" => Some('-'),
            value if value.starts_with("#x") => u32::from_str_radix(&value[2..], 16)
                .ok()
                .and_then(char::from_u32),
            value if value.starts_with('#') => value[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        decoded.map_or_else(|| entity[0].to_owned(), |value| value.to_string())
    });
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_reads_gross_prices_and_filters_products() {
        let html = r#"
          <h3><a href="/radeon/80068211/product">Gigabyte Radeon RX 9070 XT GAMING OC</a></h3>
          <div>Expected delivery: 4 - 5 working days</div>
          <div>1,070.<sup>99</sup></div><small>870.72 excl. VAT</small>
          <a href="/patriot/80068223/product"><h3>Patriot Viper &amp; Venom 32GB</h3></a>
          <div>Expected in 1 day</div><li>DDR5</li>
          <s>599.-</s><strong>556.<sup>-</sup></strong><small>452.03 excl. VAT</small>
          <h3><a href="/gre/21973836/product">RX 9070 GRE</a></h3>
          <div>730.99</div><small>594.30 excl. VAT</small>
          <h3><a href="/aegis/21063539/product">G.Skill Aegis DDR4</a></h3>
          <div>385.-</div><small>313.01 excl. VAT</small>"#;
        let gpu = parse_page(html, Category::Gpu).unwrap();
        assert_eq!(gpu.len(), 1);
        assert_eq!(gpu[0].delivered(), Some(108_094));
        assert_eq!(gpu[0].stock, Availability::InStock);
        let ram = parse_page(html, Category::Ram).unwrap();
        assert_eq!(ram.len(), 1);
        assert_eq!(ram[0].title, "Patriot Viper & Venom 32GB");
        assert_eq!(ram[0].delivered(), Some(56_595));
        assert_eq!(ram[0].stock, Availability::Incoming);
        assert_eq!(ram[0].ram_gb, Some(32));
        assert_eq!(gpu[0].ram_gb, None);
    }

    #[test]
    fn ram_capacity_uses_kit_totals_and_keeps_ambiguous_sizes_unclassified() {
        let ram = Category::Ram;
        assert_eq!(ram.ram_capacity("DDR5 8GB module", ""), Some(8));
        assert_eq!(ram.ram_capacity("DDR5 16 GB DIMM", ""), Some(16));
        assert_eq!(ram.ram_capacity("DDR5 2×16 GB kit", ""), Some(32));
        assert_eq!(ram.ram_capacity("DDR5 DIMM 32GB", "2 x 32 GB"), Some(64));
        assert_eq!(ram.ram_capacity("DDR5 16 GB / 32 GB", ""), None);
        assert_eq!(ram.ram_capacity("DDR5 6000 MT/s", ""), None);
    }

    #[test]
    fn rejects_a_blocked_page() {
        assert!(parse_page("<h1>Access denied</h1>", Category::Gpu).is_err());
    }

    #[test]
    fn unsupported_store_and_category_pairs_error_instead_of_panicking() {
        for retailer in Retailer::PS5_PRO {
            if !Retailer::ALL.contains(&retailer) {
                for category in Category::ALL {
                    assert!(retailer.url(category, 1).is_none(), "{}", retailer.label());
                    assert!(fetch(retailer, category, 1).is_err());
                }
            }
        }
        for retailer in Retailer::ALL {
            assert!(
                retailer.url(Category::Ps5Pro, 1).is_none(),
                "{}",
                retailer.label()
            );
            // Stores without a PS5 Pro page fail fast, with no network request.
            if retailer != Retailer::AmazonIe {
                assert!(fetch(retailer, Category::Ps5Pro, 1).is_err());
            }
        }
        for retailer in Retailer::ALL {
            for category in Category::ALL {
                assert!(retailer.url(category, 1).is_some(), "{}", retailer.label());
            }
        }
    }
}
