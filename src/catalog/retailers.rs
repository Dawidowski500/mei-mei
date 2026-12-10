use std::{collections::HashSet, sync::LazyLock};

use anyhow::{Result, ensure};
use regex::Regex;

use super::{Availability, Category, Offer, Retailer, money_parts, plain_text, stock_status};

pub fn parse_page(html: &str, retailer: Retailer, category: Category) -> Result<Vec<Offer>> {
    static ANCHOR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<a\b[^>]*?\bhref\s*=\s*["']([^"']+)["'][^>]*>(.*?)</a\s*>"#).unwrap()
    });
    static MEMORYC_PATH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^/(?P<id>\d+)-[^/]+\.html$").unwrap());
    static CASEKING_PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^/en/[^/]+/(?P<id>[A-Z][A-Z0-9]+-[A-Z0-9]+)\.html$").unwrap()
    });
    static ELARA_PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)^/?productdetail\.aspx\?(?:[^#]*&)?(?:productcode|mancode)=([a-z0-9_%+.\-]+)",
        )
        .unwrap()
    });
    static OVERCLOCKERS_PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^/[^/]+/([a-z][a-z0-9]+-[a-z0-9]+-[a-z0-9]+)\.html$").unwrap()
    });
    static SCAN_PATH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^/products/([a-z0-9._%+-]+)$").unwrap());
    static MEMORYC_PRICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)€\s*(\d{1,3}(?:,\d{3})+|\d+)(?:\s*\.\s*|\s+)(\d{2})\s*\(?incl\.?\s+vat")
            .unwrap()
    });
    static MEMORYC_POST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)shipping within ireland\s+only\s+€\s*(\d+)\.(\d{2})").unwrap()
    });
    static CASEKING_PRICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(\d{1,3}(?:\.\d{3})+|\d+),\s*(\d{2})\s*€\s*incl\.?\s+vat").unwrap()
    });
    static ELARA_PRICE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"€\s*([0-9,]+)\s*\.\s*(\d{2})\b").unwrap());
    static OVERCLOCKERS_PRICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)£\s*([0-9,]+)\s*\.\s*(\d{2})\s*incl\.?\s+vat\b").unwrap()
    });
    static SCAN_PRICE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"£\s*([0-9,]+)\s*\.\s*(\d{2})\b").unwrap());
    static NON_NEW_SCAN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:refurbished|open[ -]box|b[ -]stock|ex[ -]demo|bundle)\b").unwrap()
    });
    static RAM_FILLER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(?:filler kit|dummy modules?)\b").unwrap());
    static AVAILABLE_COUNT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b([\d,]+)\+?\s+available to ship\b").unwrap());
    static FINANCE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(?:from\s+£|paypal credit|scan finance)").unwrap());

    let (path_pattern, price_pattern) = match retailer {
        Retailer::MemoryC => (&*MEMORYC_PATH, &*MEMORYC_PRICE),
        Retailer::Caseking => (&*CASEKING_PATH, &*CASEKING_PRICE),
        Retailer::Elara => (&*ELARA_PATH, &*ELARA_PRICE),
        Retailer::Overclockers => (&*OVERCLOCKERS_PATH, &*OVERCLOCKERS_PRICE),
        Retailer::Scan => (&*SCAN_PATH, &*SCAN_PRICE),
        _ => unreachable!("retailer uses a separate parser"),
    };
    let mut seen_elara = HashSet::new();
    let mut titles = ANCHOR
        .captures_iter(html)
        .filter_map(|anchor| {
            let title = plain_text(&anchor[2]);
            if title.len() < 12 || !title.chars().any(char::is_alphabetic) {
                return None;
            }
            let href = &anchor.get(1)?.as_str();
            let path = href.strip_prefix(retailer.base()).unwrap_or(href);
            let path = if retailer == Retailer::Elara {
                path.split('#').next()?.replace("&amp;", "&")
            } else {
                path.split(['?', '#']).next()?.to_owned()
            };
            let id = path_pattern.captures(&path)?.get(1)?.as_str().to_owned();
            if retailer == Retailer::Elara
                && (!category.matches(&title, "") || !seen_elara.insert(id.clone()))
            {
                return None;
            }
            Some((anchor.get(0)?, path, id, title))
        })
        .peekable();

    let mut offers = Vec::new();
    let mut recognized = 0;
    while let Some((link, path, id, title)) = titles.next() {
        let end = titles.peek().map_or(html.len(), |next| next.0.start());
        let text = plain_text(&html[link.end()..end]);
        let price_area = if retailer == Retailer::Scan {
            FINANCE
                .find(&text)
                .map_or(text.as_str(), |finance| &text[..finance.start()])
        } else {
            &text
        };
        let amount = price_pattern.captures_iter(price_area).find(|amount| {
            retailer != Retailer::Elara
                || !text[..amount.get(0).unwrap().start()]
                    .trim_end()
                    .to_ascii_lowercase()
                    .ends_with("rrp")
        });
        let price = amount
            .as_ref()
            .and_then(|amount| money_parts(&amount[1], &amount[2]));
        let details = if retailer == Retailer::Elara || retailer == Retailer::Scan {
            text.to_ascii_lowercase()
        } else {
            amount.as_ref().map_or_else(String::new, |amount| {
                text[amount.get(0).unwrap().end()..].to_ascii_lowercase()
            })
        };
        let stated_stock = stock_status(&details);
        let stock = match retailer {
            Retailer::Elara => match AVAILABLE_COUNT.captures(&details) {
                Some(count)
                    if count[1]
                        .chars()
                        .any(|digit| digit.is_ascii_digit() && digit != '0') =>
                {
                    Availability::InStock
                }
                Some(_) => Availability::Unavailable,
                None => stated_stock,
            },
            Retailer::Scan
                if stated_stock == Availability::Unknown
                    && details.contains("notify me when available") =>
            {
                Availability::Unavailable
            }
            Retailer::MemoryC
                if stated_stock == Availability::Unknown && details.contains("ready to ship") =>
            {
                Availability::InStock
            }
            _ => stated_stock,
        };
        if price.is_none() && !(retailer == Retailer::Scan && stock == Availability::Unavailable) {
            continue;
        }
        recognized += 1;
        let specs = amount.as_ref().map_or(text.as_str(), |amount| {
            &text[..amount.get(0).unwrap().start()]
        });
        if !category.matches(&title, "")
            || (category == Category::Ram && super::is_laptop_ram(specs))
            || (category == Category::Ram
                && retailer == Retailer::Overclockers
                && RAM_FILLER.is_match(&title))
            || (retailer == Retailer::Scan
                && (NON_NEW_SCAN.is_match(&title) || NON_NEW_SCAN.is_match(&path)))
        {
            continue;
        }
        let shipping = match retailer {
            Retailer::MemoryC if details.contains("free shipping within ireland") => Some(0),
            Retailer::MemoryC => MEMORYC_POST
                .captures(&details)
                .and_then(|parts| money_parts(&parts[1], &parts[2])),
            Retailer::Elara => match price {
                Some(price) if price < 25_000 => Some(595),
                Some(price) if price > 25_000 => Some(0),
                _ => None,
            },
            _ => None,
        };
        offers.push(Offer {
            id,
            url: format!("{}/{}", retailer.base(), path.trim_start_matches('/')),
            ram_gb: category.ram_capacity(&title, specs),
            title,
            price,
            stock,
            retailer,
            shipping,
        });
    }
    if recognized == 0 && retailer == Retailer::Elara {
        static EMPTY: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)\b0\s+results\s+found\b").unwrap());
        if EMPTY.is_match(&plain_text(html)) {
            return Ok(offers);
        }
    }
    ensure!(
        recognized > 0,
        "no product listings found in the store response"
    );
    Ok(offers)
}

#[cfg(test)]
mod tests;
