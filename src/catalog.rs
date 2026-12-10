use std::{collections::BTreeMap, sync::LazyLock, thread, time::Duration};

use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::RAM_CAPACITIES;

mod amazon;
mod cex;
mod retailers;

const PARADIGIT_DELIVERY: u64 = 995;
const AMAZON_SEARCH_DELAY: Duration = Duration::from_secs(2);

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
        }
    }

    pub fn currency(self) -> char {
        match self {
            Self::AmazonUk | Self::Overclockers | Self::Scan => '£',
            _ => '€',
        }
    }

    pub fn url(self, category: Category, page: u8) -> String {
        let path = match self {
            Self::Paradigit => format!("/components/{}/page/{page}", category.path()),
            Self::MemoryC => {
                let category = match category {
                    Category::Ram => "/computer-memory/ddr5/c-251",
                    Category::Gpu => "/computer-components/gpu-graphics-cards/c-158",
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
                    _ => unreachable!(),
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
            }
            .to_owned(),
            Self::AmazonIe | Self::AmazonDe | Self::AmazonUk => {
                let query = match category {
                    // Page 1 is the general search, followed by one search per capacity.
                    Category::Ram => usize::from(page)
                        .checked_sub(2)
                        .and_then(|index| RAM_CAPACITIES.get(index))
                        .map_or_else(|| "DDR5+RAM".to_owned(), |gb| format!("{gb}GB+DDR5+RAM")),
                    Category::Gpu => "Radeon+RX+9070+XT".to_owned(),
                };
                format!("/s?k={query}&i=computers")
            }
            Self::CexIe => return cex::SEARCH_URL.to_owned(),
        };
        format!("{}{path}", self.base())
    }

    pub fn is_amazon(self) -> bool {
        matches!(self, Self::AmazonIe | Self::AmazonDe | Self::AmazonUk)
    }
}

/// How good a DDR5 kit is for a Ryzen build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RamTier {
    Good,
    Mid,
}

impl RamTier {
    pub const ALL: [Self; 2] = [Self::Good, Self::Mid];

    pub fn label(self) -> &'static str {
        match self {
            Self::Good => "Good",
            Self::Mid => "Mid",
        }
    }

    /// Reads speed and CAS latency from a listing title. Kits that are slower
    /// than mid, or whose title leaves either one out, have no tier.
    pub fn from_title(title: &str) -> Option<Self> {
        static SPEED: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\b([4-9]\d{3})\s*(?:mhz|mt/s|mts|cl\s*\d{2})|\bddr5[\s-]+([4-9]\d{3})\b|\bpc5[\s-]*(\d{5})\b").unwrap()
        });
        static LATENCY: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\b(?:cas(?:\s*latency)?|cl|c)[\s-]?(\d{2})\b").unwrap()
        });
        let speed = SPEED.captures(title)?;
        let mts = match speed.get(1).or_else(|| speed.get(2)) {
            Some(mts) => mts.as_str().parse::<u32>().ok()?,
            // PC5 ratings are in MB/s, eight times the transfer rate.
            None => speed[3].parse::<u32>().ok()? / 8,
        };
        let latency = LATENCY.captures(title)?[1].parse::<u32>().ok()?;
        if mts >= 6000 && latency <= 36 {
            Some(Self::Good)
        } else if mts >= 5600 && latency <= 40 {
            Some(Self::Mid)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Ram,
    Gpu,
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
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Ram => "ram",
            Self::Gpu => "graphics-cards",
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
        if self.retailer.is_amazon() && self.price.is_some() && self.stock == Availability::Unknown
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
    let mut offers = BTreeMap::new();
    let mut warning = None;
    let pages = if retailer.is_amazon() {
        match category {
            Category::Ram => 1 + RAM_CAPACITIES.len() as u8,
            Category::Gpu => 1,
        }
    } else if retailer == Retailer::Scan {
        1
    } else {
        pages
    };
    for page in 1..=pages {
        if retailer.is_amazon() && page > 1 {
            thread::sleep(AMAZON_SEARCH_DELAY);
        }
        let url = retailer.url(category, page);
        let batch = (|| {
            let response = if retailer == Retailer::CexIe {
                agent
                    .post(&url)
                    .header("Content-Type", "application/json")
                    .send(cex::search_body(category, page))
            } else if retailer == Retailer::AmazonUk {
                // Amazon UK shows euro prices to Irish visitors unless GBP is requested.
                agent.get(&url).header("Cookie", "i18n-prefs=GBP").call()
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
mod tests;
