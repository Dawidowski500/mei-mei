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
    static CURRYS_PATH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^/products/.+-(\d+)\.html$").unwrap());
    static SMYTHS_PATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^/p/(\d+)$").unwrap());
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

    static IRISH_EURO_PRICE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\x{20AC}\s*([0-9,]+)\s*\.\s*(\d{2})\b").unwrap());

    let (path_pattern, price_pattern) = match retailer {
        Retailer::MemoryC => (&*MEMORYC_PATH, &*MEMORYC_PRICE),
        Retailer::Caseking => (&*CASEKING_PATH, &*CASEKING_PRICE),
        Retailer::Elara => (&*ELARA_PATH, &*ELARA_PRICE),
        Retailer::Overclockers => (&*OVERCLOCKERS_PATH, &*OVERCLOCKERS_PRICE),
        Retailer::Scan => (&*SCAN_PATH, &*SCAN_PRICE),
        Retailer::Currys => (&*CURRYS_PATH, &*IRISH_EURO_PRICE),
        Retailer::Smyths => (&*SMYTHS_PATH, &*IRISH_EURO_PRICE),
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
        let markup = &html[link.end()..end];
        let text = plain_text(markup);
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
        let details = if matches!(
            retailer,
            Retailer::Elara | Retailer::Scan | Retailer::Currys | Retailer::Smyths
        ) {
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
            Retailer::Currys | Retailer::Smyths => store_stock(stated_stock, markup),
            _ => stated_stock,
        };
        if price.is_none()
            && !(matches!(
                retailer,
                Retailer::Scan | Retailer::Currys | Retailer::Smyths
            ) && stock == Availability::Unavailable)
        {
            continue;
        }
        recognized += 1;
        if !category.matches(&title, "")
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
        let specs = amount.as_ref().map_or(text.as_str(), |amount| {
            &text[..amount.get(0).unwrap().start()]
        });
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

fn store_stock(stated: Availability, markup: &str) -> Availability {
    if stated != Availability::Unknown {
        return stated;
    }
    let markup = markup.to_ascii_lowercase();
    if [
        "outofstock",
        "out_of_stock",
        "out-of-stock",
        "notify me when available",
    ]
    .iter()
    .any(|phrase| markup.contains(phrase))
    {
        return Availability::Unavailable;
    }
    if [
        "instock",
        "in_stock",
        "in-stock",
        "add to basket",
        "addtobasket",
        "add-to-basket",
        "add to bag",
        "addtobag",
        "buy now",
        "in stock online",
        "available to collect",
        "available for delivery",
        "lowstock",
    ]
    .iter()
    .any(|phrase| markup.contains(phrase))
    {
        Availability::InStock
    } else {
        Availability::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elara_reads_current_prices_and_applies_published_irish_delivery() {
        let html = r#"
          <a href="/productdetail.aspx?mancode=RAM123&amp;manufacturer=Kingston">Free Delivery</a>
          <a href="/productdetail.aspx?mancode=RAM123&amp;manufacturer=Kingston">Kingston DDR5 kit 32GB (2x16GB)</a>
          <span>3 Available to Ship</span><span>RRP <s>€475.99</s></span><strong>€ 199.95</strong>
          <a href="/productdetail.aspx?mancode=RAM123&amp;manufacturer=Kingston">Kingston DDR5 32GB product specifications</a>
          <a href="/productdetail.aspx?productcode=RAM456">Crucial DDR5 64GB kit 2 x 32 GB</a>
          <span>2 Available to Ship</span><strong>€ 399.95</strong>
          <a href="productdetail.aspx?productcode=RAM789">ADATA DDR5 16GB memory module</a>
          <span>0 Available to Ship</span><strong>€250.00</strong>
        "#;
        let offers = parse_page(html, Retailer::Elara, Category::Ram).unwrap();
        assert_eq!(offers.len(), 3);
        assert_eq!(offers[0].delivered(), Some(20590));
        assert_eq!(offers[0].ram_gb, Some(32));
        assert_eq!(offers[0].stock, Availability::InStock);
        assert_eq!(
            offers[0].url,
            "https://www.elara.ie/productdetail.aspx?mancode=RAM123&manufacturer=Kingston"
        );
        assert_eq!(offers[1].delivered(), Some(39995));
        assert_eq!(offers[2].delivered(), None);
        assert_eq!(offers[2].stock, Availability::Unavailable);
        assert!(
            parse_page("<p>0 Results Found</p>", Retailer::Elara, Category::Gpu)
                .unwrap()
                .is_empty()
        );
        assert!(parse_page("<h1>Access denied</h1>", Retailer::Elara, Category::Gpu).is_err());
    }

    #[test]
    fn overclockers_tracks_current_gbp_price_and_stock() {
        let html = r#"
          <a href="/radeon/GRA-XFX-05454.html">XFX Radeon RX 9070 XT Gaming Edition</a>
          <s>Price reduced from £929.99 to</s><strong>£899.99</strong><small>Incl. VAT</small>
          <span>In Stock</span>
        "#;
        let offers = parse_page(html, Retailer::Overclockers, Category::Gpu).unwrap();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].id, "GRA-XFX-05454");
        assert_eq!(offers[0].price, Some(89999));
        assert_eq!(offers[0].delivered(), None);
        assert_eq!(offers[0].retailer.currency(), '£');
        assert_eq!(offers[0].stock, Availability::InStock);
        let ram = r#"
          <a href="/ddr5-kit/MEM-KNG-09506.html">Kingston DDR5 64GB (2x32GB) Kit</a>
          £399.99 Incl. VAT In Stock
          <a href="/ddr5-filler/MEM-VCR-09635.html">V-Color DDR5 RGB Filler Kit</a>
          £35.99 Incl. VAT In Stock
        "#;
        let offers = parse_page(ram, Retailer::Overclockers, Category::Ram).unwrap();
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].ram_gb, Some(64));
    }

    #[test]
    fn scan_excludes_refurbished_and_handles_unpriced_stock_status() {
        let html = r#"
          <a href="/products/xfx-radeon-card">XFX Radeon RX 9070 XT Gaming Edition</a>
          LN156797 <strong>£899.99</strong> From £22.45 per month <span>In stock</span>
          <a href="/products/refurbished-asus-card">Refurbished ASUS RX 9070 XT Graphics Card</a>
          LN156798 <strong>£619.99</strong> <span>In stock</span>
          <a href="/products/asrock-radeon-card">ASRock RX 9070 XT Graphics Card</a>
          LN156799 From £19.99 per month <button>Notify me when available</button>
          <a href="/products/asus-board-bundle">ASUS RX 9070 XT and motherboard bundle</a>
          LN156800 <strong>£1,099.99</strong> <span>In stock</span>
        "#;
        let offers = parse_page(html, Retailer::Scan, Category::Gpu).unwrap();
        assert_eq!(offers.len(), 2);
        assert_eq!(offers[0].price, Some(89999));
        assert_eq!(offers[0].delivered(), None);
        assert_eq!(offers[0].retailer.currency(), '£');
        assert_eq!(offers[0].stock, Availability::InStock);
        assert_eq!(offers[1].price, None);
        assert_eq!(offers[1].stock, Availability::Unavailable);
    }

    #[test]
    fn memoryc_uses_explicit_irish_delivery_charges() {
        let html = r#"
          <a href="/17029-ddr5.html"><img src="photo.jpg"></a>
          <a href="/17029-ddr5.html">G.Skill DDR5 32GB Memory</a>
          €199<sup>95</sup> incl. VAT <span>1 IN STOCK</span>
          Free shipping within <a href="/country">Ireland</a>!
          <a href="/17100-ddr5.html">Kingston DDR5 8GB RAM</a>
          €90<sup>99</sup> incl. VAT <span>1 IN STOCK</span>
          Shipping within Ireland only €&nbsp;7.99 -or spend €100 to get free shipping
          <a href="/17110-ddr5.html">Kingston DDR5 16GB RAM</a>
          €209<sup>90</sup> incl. VAT <span>1 IN STOCK</span>
          <footer>Free Shipping When You Spend €100</footer>"#;
        let offers = parse_page(html, Retailer::MemoryC, Category::Ram).unwrap();
        assert_eq!(offers.len(), 3);
        assert_eq!(offers[0].delivered(), Some(19995));
        assert_eq!(offers[1].delivered(), Some(9898));
        assert_eq!(offers[2].delivered(), None);
        assert_eq!(offers[0].stock, Availability::InStock);
    }

    #[test]
    fn caseking_reads_discounted_price_and_leaves_shipping_to_checkout() {
        let html = r#"
          <a href="/en/radeon/GCAR-029.html">ASRock Radeon RX 9070 XT Taichi OC</a>
          <a href="/en/radeon/GCAR-029.html#reviews">(5)</a>
          <del>Price reduced from 1.099,00 € to</del> 999,00 €
          Incl. VAT, add. delivery costs <div>Out of Stock</div>
          <a href="/en/radeon/GCAR-029.html">See Details</a>"#;
        let offers = parse_page(html, Retailer::Caseking, Category::Gpu).unwrap();
        assert_eq!(offers[0].price, Some(99900));
        assert_eq!(offers[0].delivered(), None);
        assert_eq!(offers[0].stock, Availability::Unavailable);
    }
}
