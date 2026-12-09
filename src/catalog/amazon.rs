use std::sync::LazyLock;

use anyhow::{Result, ensure};
use regex::Regex;

use super::{Availability, Category, Offer, Retailer, money_parts, plain_text};

pub fn parse_page(html: &str, retailer: Retailer, category: Category) -> Result<Vec<Offer>> {
    static CARDS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<div\b[^>]*\bdata-component-type\s*=\s*["']s-search-result["'][^>]*>"#)
            .unwrap()
    });
    static ASIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)\bdata-asin\s*=\s*["']([a-z0-9]{10})["']"#).unwrap());
    static TITLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<h2\b[^>]*>(.*?)</h2\s*>").unwrap());
    static PRICES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<span\b[^>]*\bclass\s*=\s*["']([^"']+)["'][^>]*>\s*<span\b[^>]*\bclass\s*=\s*["']a-offscreen["'][^>]*>([^<]+)</span>"#).unwrap()
    });
    static GBP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^£\s*(\d{1,3}(?:,\d{3})+|\d+)\.(\d{2})$").unwrap());
    static EUR_IE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^€\s*(\d{1,3}(?:,\d{3})+|\d+)\.(\d{2})$").unwrap());
    static EUR_DE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\d{1,3}(?:\.\d{3})+|\d+),(\d{2})\s*€$").unwrap());
    let amount = match retailer {
        Retailer::AmazonDe => &*EUR_DE,
        Retailer::AmazonUk => &*GBP,
        _ => &*EUR_IE,
    };

    let mut cards = CARDS.find_iter(html).peekable();
    let mut offers = Vec::new();
    let mut recognized_cards = 0;
    while let Some(card) = cards.next() {
        let Some(asin) = ASIN.captures(card.as_str()) else {
            continue;
        };
        let end = cards.peek().map_or(html.len(), |next| next.start());
        let body = &html[card.end()..end];
        let Some(title) = TITLE.captures(body).map(|title| plain_text(&title[1])) else {
            continue;
        };
        recognized_cards += 1;
        if !category.matches(&title, "") || is_other_product(&title, category) {
            continue;
        }
        let price = PRICES.captures_iter(body).find_map(|price| {
            let classes = price[1].split_whitespace();
            if !classes.clone().any(|class| class == "a-price")
                || classes.clone().any(|class| class == "a-text-price")
            {
                return None;
            }
            let text = plain_text(&price[2]);
            let parts = amount.captures(&text)?;
            money_parts(&parts[1], &parts[2])
        });
        let unavailable = is_unavailable(body);
        if price.is_none() && !unavailable {
            continue;
        }
        let id = asin[1].to_ascii_uppercase();
        offers.push(Offer {
            url: format!("{}/dp/{id}", retailer.base()),
            id,
            ram_gb: category.ram_capacity(&title, ""),
            title,
            price,
            stock: if unavailable {
                Availability::Unavailable
            } else {
                Availability::InStock
            },
            retailer,
            shipping: None,
        });
    }

    ensure!(
        recognized_cards > 0 || html.contains("s-no-results"),
        "Amazon search results unavailable (blocked or storefront layout changed)"
    );
    Ok(offers)
}

fn is_unavailable(html: &str) -> bool {
    static UNAVAILABLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:out of stock|(?:currently|temporarily) (?:unavailable|not available)|sold out|nicht auf lager|(?:derzeit|momentan|zurzeit|vorübergehend) nicht (?:verfügbar|lieferbar)|nicht mehr verfügbar|ausverkauft)\b").unwrap()
    });
    UNAVAILABLE.is_match(&plain_text(html))
}

fn is_other_product(title: &str, category: Category) -> bool {
    static NON_COMPONENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:motherboard|mainboard|desktop pc|gaming pc|gaming-pc|bundle|water block|waterblock|kühlblock|gaming computer|gaming desktop|prebuilt|fertig-pc|komplett-pc|mini-pc)\b").unwrap()
    });
    static RAM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:ram|sodimm|dimm|memory|arbeitsspeicher|speichermodul|speicherkit)\b")
            .unwrap()
    });
    NON_COMPONENT.is_match(title) || (category == Category::Ram && !RAM.is_match(title))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_prices_use_the_expected_currency_and_exclude_reference_prices() {
        for (shop, price, old_price) in [
            (Retailer::AmazonIe, "€1,079.99", "€1,200.99"),
            (Retailer::AmazonDe, "1.079,99 €", "1.200,99 €"),
            (Retailer::AmazonUk, "£1,079.99", "£1,200.99"),
        ] {
            let html = format!(
                r#"
                <div data-asin="B0DSWJL78F" data-component-type="s-search-result">
                    <a href="/dp/B0DSWJL78F"><h2><span>Gigabyte Radeon RX9070 XT Gaming OC 16G</span></h2></a>
                    <span class="a-price a-text-price"><span class="a-offscreen">{old_price}</span></span>
                    <span class="a-price"><span class="a-offscreen">{price}</span></span>
                </div>
                <div data-component-type="s-search-result" data-asin="B0FFGAM1NG">
                    <h2>Gaming PC with Radeon RX 9070 XT</h2>
                    <span class="a-price"><span class="a-offscreen">{price}</span></span>
                </div>
                <div data-component-type="s-search-result" data-asin="B0NOXT9070">
                    <h2>Radeon RX 9070 16G</h2>
                    <span class="a-price"><span class="a-offscreen">{price}</span></span>
                </div>"#
            );
            let offers = parse_page(&html, shop, Category::Gpu).unwrap();
            assert_eq!(offers.len(), 1);
            assert_eq!(offers[0].price, Some(107999));
            assert_eq!(offers[0].stock, Availability::InStock);
            assert_eq!(offers[0].delivered(), None);
            assert_eq!(offers[0].url, format!("{}/dp/B0DSWJL78F", shop.base()));
        }
    }

    #[test]
    fn laptop_memory_is_excluded_and_blocked_pages_report_an_error() {
        let html = r#"<div data-asin="B0FFGAM1NG" data-component-type="s-search-result">
             <h2>Crucial DDR5 32GB Laptop Memory</h2>
             <span class="a-price"><span class="a-offscreen">&euro;239.95</span></span>
        </div>"#;
        assert!(
            parse_page(html, Retailer::AmazonIe, Category::Ram)
                .unwrap()
                .is_empty()
        );
        assert!(
            parse_page(
                "<title>Robot Check</title>",
                Retailer::AmazonIe,
                Category::Gpu
            )
            .is_err()
        );
    }

    #[test]
    fn explicit_unavailability_is_shown_even_without_a_price() {
        for (shop, message) in [
            (Retailer::AmazonIe, "Currently unavailable."),
            (Retailer::AmazonUk, "Temporarily out of stock."),
            (Retailer::AmazonDe, "Derzeit nicht auf Lager."),
        ] {
            let html = format!(
                r#"
                <div data-asin="B0DSWJL78F" data-component-type="s-search-result">
                    <h2>Radeon RX 9070 XT Gaming OC</h2><span>{message}</span>
                </div>
                <div data-asin="B0FFGAM1NG" data-component-type="s-search-result">
                    <h2>Radeon RX 9070 XT Gaming OC</h2><span>See buying options</span>
                </div>"#
            );
            let offers = parse_page(&html, shop, Category::Gpu).unwrap();
            assert_eq!(offers.len(), 1);
            assert_eq!(offers[0].stock, Availability::Unavailable);
            assert_eq!(offers[0].price, None);
        }
    }
}
