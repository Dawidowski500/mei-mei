use std::sync::LazyLock;

use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::Value;

use super::Offer;
use super::{Availability, Catalog, Retailer, money_parts, plain_text, stock_status};

/// Sent on PS5 Pro requests, chosen by the repo owner for their own watcher.
const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

fn get(agent: &ureq::Agent, url: &str) -> Result<String> {
    agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .context("requesting the PS5 Pro listing")?
        .body_mut()
        .read_to_string()
        .context("reading the PS5 Pro listing")
}

const HARVEY_SEARCH: &str = "/search/suggest.json?q=playstation%205%20pro&resources%5Btype%5D=product&resources%5Boptions%5D%5Bunavailable_products%5D=show";

fn products(retailer: Retailer) -> &'static [(&'static str, &'static str)] {
    match retailer {
        Retailer::Smyths => &[(
            "244166",
            "/ie/en-ie/gaming-and-tech/playstation-5/playstation-5-consoles/playstation-5-pro-console-2tb-digital-edition-slim/p/244166",
        )],
        Retailer::Currys => &[("10272138", "/products/sony-playstation-5-pro-10272138.html")],
        Retailer::Did => &[(
            "9024408",
            "/products/sony-playstation-5-pro-gaming-console-white-black-9024408",
        )],
        Retailer::Very => &[(
            "1601230869",
            "/playstation-playstationreg5-pro-console-2tb/1601230869.prd",
        )],
        Retailer::AmazonIe => &[
            ("B0FRYBZR91", "/dp/B0FRYBZR91"),
            ("B0DJH2NS6R", "/dp/B0DJH2NS6R"),
        ],
        _ => &[],
    }
}

pub(super) fn fetch(agent: &ureq::Agent, retailer: Retailer) -> Result<Catalog> {
    let read = |path: &str| get(agent, &format!("{}{path}", retailer.base()));
    if retailer == Retailer::HarveyNorman {
        return Ok(Catalog {
            offers: parse_harvey_search(&read(HARVEY_SEARCH)?)?,
            warning: None,
        });
    }
    let mut offers = Vec::new();
    let mut warning = None;
    for &(id, path) in products(retailer) {
        match read(path).and_then(|html| parse_product(&html, retailer, id, path)) {
            Ok(offer) => offers.push(offer),
            Err(error) => warning = Some(format!("PS5 Pro product {id}: {error:#}")),
        }
    }
    ensure!(
        !offers.is_empty(),
        "{}",
        warning.as_deref().unwrap_or("no PS5 Pro product listings")
    );
    Ok(Catalog { offers, warning })
}

pub(super) fn is_console(title: &str) -> bool {
    static MODEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:play\s*station|ps)\s*[®™]?\s*5\s*[®™]?\s*pro\b").unwrap()
    });
    static CONNECTOR: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(?:for|compatible with|fits|designed for)\b").unwrap());
    static ACCESSORY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:covers?|controllers?|dualsense|dual\s*sense|stands?|skins?|cases?|headsets?|chargers?|charging|docks?|portal|plates?|fans?|cables?|drives?|ssd|faceplates?|accessor(?:y|ies)|mounts?|repairs?|replacement|stickers?|gift\s*cards?|subscription|vouchers?)\b").unwrap()
    });
    // Anything after these separators is a bundled extra, not the product itself.
    static BUNDLED_EXTRAS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\s(?:with|incl\.?|includes?|including|and|bundle)\s|\s[+&]\s|[,;(]")
            .unwrap()
    });
    let Some(model) = MODEL.find(title) else {
        return false;
    };
    let before = &title[..model.start()];
    let after = &title[model.end()..];
    let after = BUNDLED_EXTRAS
        .find(after)
        .map_or(after, |end| &after[..end.start()]);
    !CONNECTOR.is_match(before) && !ACCESSORY.is_match(before) && !ACCESSORY.is_match(after)
}

fn euro_cents(text: &str) -> Option<u64> {
    let text = text
        .trim()
        .trim_start_matches('€')
        .trim()
        .replace([',', ' '], "");
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, "00"));
    match fraction.len() {
        1 => money_parts(whole, &format!("{fraction}0")),
        2 => money_parts(whole, fraction),
        _ => None,
    }
}

fn json_price(price: &Value) -> Option<u64> {
    if let Some(text) = price.as_str() {
        euro_cents(text)
    } else {
        euro_cents(&price.as_number()?.to_string())
    }
}

fn schema_stock(value: &str) -> Availability {
    match value.rsplit(['/', '#', ':']).next().unwrap_or(value) {
        "InStock" | "LimitedAvailability" | "OnlineOnly" => Availability::InStock,
        "PreOrder" | "PreSale" | "BackOrder" => Availability::Incoming,
        "OutOfStock" | "SoldOut" | "Discontinued" | "InStoreOnly" => Availability::Unavailable,
        _ => Availability::Unknown,
    }
}

fn parse_harvey_search(body: &str) -> Result<Vec<Offer>> {
    let json: Value = serde_json::from_str(body).context("reading Harvey Norman search JSON")?;
    let rows = json
        .pointer("/resources/results/products")
        .and_then(Value::as_array)
        .context("missing Harvey Norman product results")?;
    let mut offers = Vec::new();
    for row in rows {
        let title = plain_text(row["title"].as_str().unwrap_or_default());
        let handle = row["handle"].as_str().unwrap_or_default();
        if !is_console(&title)
            || handle.is_empty()
            || !handle
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            continue;
        }
        let stock = match row["available"].as_bool() {
            Some(true) => Availability::InStock,
            Some(false) => Availability::Unavailable,
            None => Availability::Unknown,
        };
        let path = format!("/products/{handle}");
        offers.push(make_offer(
            Retailer::HarveyNorman,
            handle,
            &path,
            title,
            json_price(&row["price"]),
            stock,
        ));
    }
    Ok(offers)
}

#[derive(Default)]
struct ProductDetails {
    title: Option<String>,
    price: Option<u64>,
    stock: Availability,
}

fn structured_details(html: &str) -> Option<ProductDetails> {
    static SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<script\b[^>]*\btype\s*=\s*["']application/ld\+json["'][^>]*>(.*?)</script\s*>"#).unwrap()
    });
    fn product(value: &Value) -> Option<&Value> {
        if let Some(values) = value.as_array() {
            return values.iter().find_map(product);
        }
        if let Some(graph) = value.get("@graph")
            && let Some(found) = product(graph)
        {
            return Some(found);
        }
        let kind = &value["@type"];
        let is_product = kind == "Product"
            || kind
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind == "Product"));
        (is_product
            && value["name"]
                .as_str()
                .is_some_and(|name| is_console(&plain_text(name))))
        .then_some(value)
    }
    for script in SCRIPT.captures_iter(html) {
        let Ok(value) = serde_json::from_str::<Value>(script[1].trim()) else {
            continue;
        };
        let Some(product) = product(&value) else {
            continue;
        };
        let offers = &product["offers"];
        let rows = offers
            .as_array()
            .map_or_else(|| std::slice::from_ref(offers), Vec::as_slice);
        let offer = rows
            .iter()
            .filter(|offer| offer["priceCurrency"] == "EUR")
            .min_by_key(|offer| {
                (
                    schema_stock(offer["availability"].as_str().unwrap_or_default()),
                    json_price(&offer["price"]).unwrap_or(u64::MAX),
                )
            });
        return Some(ProductDetails {
            title: product["name"].as_str().map(plain_text),
            price: offer.and_then(|offer| json_price(&offer["price"])),
            stock: offer.map_or(Availability::Unknown, |offer| {
                schema_stock(offer["availability"].as_str().unwrap_or_default())
            }),
        });
    }
    None
}

fn parse_product(html: &str, retailer: Retailer, id: &str, path: &str) -> Result<Offer> {
    static H1: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?is)<h1\b[^>]*>(.*?)</h1\s*>").unwrap());
    static BUY_AREA_END: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:product description|product information|product details|specifications|about this item|box contains|product features)\b").unwrap()
    });
    static EURO_PRICE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"€\s*(\d{1,3}(?:,\d{3})+|\d+)(?:\.(\d{2}))?").unwrap());
    static AMAZON_PRICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)class\s*=\s*["'][^"']*\b(?:priceToPay|apexPriceToPay)\b[^"']*["'][^>]*>\s*<span\b[^>]*\ba-offscreen\b[^>]*>([^<]+)"#).unwrap()
    });
    static AMAZON_AVAILABILITY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<div\b[^>]*\bid\s*=\s*["']availability["'][^>]*>(.*?)</div\s*>"#)
            .unwrap()
    });
    static PURCHASE_BUTTON: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?is)<button\b([^>]*)>\s*(?:<[^>]+>\s*)*add to (?:cart|basket)\b").unwrap()
    });
    static DISABLED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)\bdisabled\b|\baria-disabled\s*=\s*["']?true\b"#).unwrap()
    });
    let heading = H1.captures(html);
    let heading_title = heading.as_ref().map(|heading| plain_text(&heading[1]));
    let structured = structured_details(html).unwrap_or_default();
    let title = match heading_title {
        Some(title) if is_console(&title) => title,
        Some(title)
            if id == "B0FRYBZR91" && retailer == Retailer::AmazonIe && title == "1000050720" =>
        {
            "Sony PlayStation 5 Pro (2 TB)".into()
        }
        Some(_) | None => structured.title.context("PS5 Pro console title missing")?,
    };
    let after_heading = heading
        .as_ref()
        .map_or("", |heading| &html[heading.get(0).unwrap().end()..]);
    let end = BUY_AREA_END
        .find(after_heading)
        .map_or(after_heading.len(), |end| end.start());
    let purchase_html = &after_heading[..end];
    let purchase = plain_text(purchase_html).to_ascii_lowercase();

    let (price, live_stock) = if retailer == Retailer::AmazonIe {
        let price = AMAZON_PRICE
            .captures(html)
            .and_then(|price| euro_cents(&plain_text(&price[1])));
        let availability = AMAZON_AVAILABILITY
            .captures(html)
            .map_or_else(String::new, |text| {
                plain_text(&text[1]).to_ascii_lowercase()
            });
        let stock = if purchase.contains("currently unavailable")
            || availability.contains("currently unavailable")
            || availability.contains("cannot be shipped")
        {
            Availability::Unavailable
        } else {
            stock_status(&availability)
        };
        (price, stock)
    } else {
        let price = EURO_PRICE.captures(&purchase).and_then(|price| {
            money_parts(
                &price[1],
                price.get(2).map_or("00", |digits| digits.as_str()),
            )
        });
        let stock = if purchase.contains("notify me when available")
            || purchase.contains("out of stock online")
            || purchase.contains("unavailable for home delivery")
            || purchase.contains("available for collection only")
        {
            Availability::Unavailable
        } else {
            stock_status(&purchase)
        };
        let stock = if stock == Availability::Unknown
            && PURCHASE_BUTTON
                .captures_iter(purchase_html)
                .any(|button| !DISABLED.is_match(&button[1]))
        {
            Availability::InStock
        } else {
            stock
        };
        (price, stock)
    };
    let price = price.or(structured.price);
    let stock = if live_stock == Availability::Unknown {
        structured.stock
    } else {
        live_stock
    };
    ensure!(
        price.is_some() || stock != Availability::Unknown,
        "no PS5 Pro price or availability found"
    );
    Ok(make_offer(retailer, id, path, title, price, stock))
}

fn make_offer(
    retailer: Retailer,
    id: &str,
    path: &str,
    title: String,
    price: Option<u64>,
    stock: Availability,
) -> Offer {
    Offer {
        retailer,
        id: id.into(),
        url: format!("{}{path}", retailer.base()),
        title,
        price,
        stock,
        shipping: None,
        ram_gb: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(title: &str, ld: &str, body: &str) -> String {
        format!(
            r#"<html><head><script type="application/ld+json">{ld}</script></head><body><h1>{title}</h1>{body}<h2>Product description</h2><p>Only €1,999.00 for a bundle elsewhere. In stock soon.</p></body></html>"#
        )
    }

    fn ld(price: &str, availability: &str) -> String {
        format!(
            r#"{{"@context":"https://schema.org","@type":"Product","name":"Sony PlayStation 5 Pro Console","offers":{{"@type":"Offer","priceCurrency":"EUR","price":"{price}","availability":"https://schema.org/{availability}"}}}}"#
        )
    }

    #[test]
    fn console_filter_keeps_pro_consoles_and_drops_accessories_and_standard_ps5() {
        for title in [
            "Sony PlayStation 5 Pro Console",
            "PlayStation®5 Pro 2TB Digital Edition",
            "PS5 Pro Console - 2TB",
            "Sony PS5™ Pro Digital Edition Console with DualSense Controller",
            "playstation 5 pro",
        ] {
            assert!(is_console(title), "{title}");
        }
        for title in [
            "Sony PlayStation 5 Console",
            "PlayStation 5 Slim Digital Edition",
            "PS5 Slim Console 1TB",
            "DualSense Controller for PS5 Pro",
            "Skin for PlayStation 5 Pro",
            "Protective case compatible with PS5 Pro",
            "PlayStation 5 Pro Vertical Stand",
            "PS5 Pro Disc Drive",
            "PlayStation Portal",
            "Cooling fan for PS5 Pro",
            "Sony PlayStation 5 Pro Charging Station",
            "Gift Card",
        ] {
            assert!(!is_console(title), "{title}");
        }
    }

    #[test]
    fn prices_parse_from_euro_text_and_json() {
        assert_eq!(euro_cents("€799.99"), Some(79_999));
        assert_eq!(euro_cents("1,049.5"), Some(104_950));
        assert_eq!(euro_cents("749"), Some(74_900));
        assert_eq!(euro_cents("abc"), None);
        assert_eq!(json_price(&serde_json::json!(799.0)), Some(79_900));
        assert_eq!(json_price(&serde_json::json!("749.00")), Some(74_900));
    }

    #[test]
    fn structured_data_gives_price_stock_and_a_purchase_link() {
        let html = page(
            "Sony PlayStation 5 Pro Console",
            &ld("799.99", "InStock"),
            "",
        );
        let offer = parse_product(
            &html,
            Retailer::Currys,
            "10272138",
            "/products/ps5-pro.html",
        )
        .unwrap();
        assert_eq!(offer.price, Some(79_999));
        assert_eq!(offer.stock, Availability::InStock);
        assert_eq!(offer.url, "https://www.currys.ie/products/ps5-pro.html");
        assert_eq!(offer.retailer, Retailer::Currys);
        assert!(offer.ram_gb.is_none());
    }

    #[test]
    fn out_of_stock_and_preorder_are_not_treated_as_available() {
        let sold_out = page(
            "Sony PlayStation 5 Pro Console",
            &ld("799.99", "OutOfStock"),
            "",
        );
        let offer = parse_product(&sold_out, Retailer::Did, "1", "/p").unwrap();
        assert_eq!(
            (offer.price, offer.stock),
            (Some(79_999), Availability::Unavailable)
        );
        let pre = page(
            "Sony PlayStation 5 Pro Console",
            &ld("799.99", "PreOrder"),
            "",
        );
        assert_eq!(
            parse_product(&pre, Retailer::Smyths, "1", "/p")
                .unwrap()
                .stock,
            Availability::Incoming
        );
    }

    #[test]
    fn visible_page_text_beats_stale_structured_data() {
        let html = page(
            "Sony PlayStation 5 Pro Console",
            &ld("799.99", "InStock"),
            "<p>€779.00</p><p>Out of stock online</p>",
        );
        let offer = parse_product(&html, Retailer::Smyths, "1", "/p").unwrap();
        assert_eq!(
            (offer.price, offer.stock),
            (Some(77_900), Availability::Unavailable)
        );
    }

    #[test]
    fn add_to_basket_button_means_in_stock_unless_disabled() {
        let live = page(
            "PlayStation 5 Pro Console",
            "{}",
            "<p>€789.00</p><button class=\"b\">Add to basket</button>",
        );
        let offer = parse_product(&live, Retailer::Very, "1", "/p").unwrap();
        assert_eq!(
            (offer.price, offer.stock),
            (Some(78_900), Availability::InStock)
        );
        let off = page(
            "PlayStation 5 Pro Console",
            "{}",
            "<p>€789.00</p><button disabled>Add to basket</button>",
        );
        assert_eq!(
            parse_product(&off, Retailer::Very, "1", "/p")
                .unwrap()
                .stock,
            Availability::Unknown
        );
    }

    #[test]
    fn later_page_text_does_not_leak_into_price_or_stock() {
        let html = page("Sony PlayStation 5 Pro Console", "{}", "<p>€789.00</p>");
        let offer = parse_product(&html, Retailer::Currys, "1", "/p").unwrap();
        assert_eq!(offer.price, Some(78_900));
    }

    #[test]
    fn pages_that_are_not_the_console_are_rejected() {
        let html = page("DualSense Controller for PS5 Pro", "{}", "<p>€69.99</p>");
        assert!(parse_product(&html, Retailer::Currys, "1", "/p").is_err());
        assert!(parse_product("<h1>Access Denied</h1>", Retailer::Currys, "1", "/p").is_err());
    }

    #[test]
    fn amazon_reads_price_and_explicit_unavailability() {
        let live = r#"<h1><span id="productTitle">Sony PlayStation 5 Pro Console</span></h1><div class="priceToPay"><span class="a-offscreen">€799.99</span></div><div id="availability"><span>In stock</span></div>"#;
        let offer =
            parse_product(live, Retailer::AmazonIe, "B0FRYBZR91", "/dp/B0FRYBZR91").unwrap();
        assert_eq!(
            (offer.price, offer.stock),
            (Some(79_999), Availability::InStock)
        );
        assert_eq!(offer.availability(), Availability::InStock);
        let gone = r#"<h1>Sony PlayStation 5 Pro Console</h1><div id="availability"><span>Currently unavailable.</span></div>"#;
        let offer =
            parse_product(gone, Retailer::AmazonIe, "B0FRYBZR91", "/dp/B0FRYBZR91").unwrap();
        assert_eq!(
            (offer.price, offer.stock),
            (None, Availability::Unavailable)
        );
        // A priced Amazon console with unknown stock is not assumed in stock, unlike RAM and GPUs.
        let unknown = r#"<h1>Sony PlayStation 5 Pro Console</h1><div class="priceToPay"><span class="a-offscreen">€799.99</span></div>"#;
        let offer =
            parse_product(unknown, Retailer::AmazonIe, "B0FRYBZR91", "/dp/B0FRYBZR91").unwrap();
        assert_eq!(offer.availability(), Availability::Unknown);
    }

    #[test]
    fn harvey_norman_search_keeps_only_pro_consoles_with_links() {
        let body = r#"{"resources":{"results":{"products":[
          {"title":"Sony PlayStation 5 Pro Console","handle":"sony-ps5-pro","price":"799.00","available":true},
          {"title":"Sony PlayStation 5 Slim Console","handle":"sony-ps5-slim","price":"499.00","available":true},
          {"title":"DualSense Controller for PS5 Pro","handle":"dualsense","price":"69.00","available":true},
          {"title":"PlayStation 5 Pro Digital Console","handle":"sony-ps5-pro-digital","price":799,"available":false},
          {"title":"PS5 Pro Console","handle":"bad/handle?x","price":"1.00","available":true}
        ]}}}"#;
        let offers = parse_harvey_search(body).unwrap();
        assert_eq!(offers.len(), 2);
        assert_eq!(
            offers[0].url,
            "https://www.harveynorman.ie/products/sony-ps5-pro"
        );
        assert_eq!(
            (offers[0].price, offers[0].stock),
            (Some(79_900), Availability::InStock)
        );
        assert_eq!(
            (offers[1].price, offers[1].stock),
            (Some(79_900), Availability::Unavailable)
        );
        assert!(parse_harvey_search("<html>blocked</html>").is_err());
        assert!(parse_harvey_search("{}").is_err());
    }

    #[test]
    fn ps5_requests_send_the_configured_user_agent() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/ps5", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let read = stream.read(&mut request).unwrap();
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
            String::from_utf8_lossy(&request[..read]).into_owned()
        });
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .user_agent("ram-gpu-watch/0.1")
            .build()
            .into();
        assert_eq!(get(&agent, &url).unwrap(), "ok");
        let request = server.join().unwrap().to_ascii_lowercase();
        assert!(request.contains(&format!("user-agent: {}", USER_AGENT.to_ascii_lowercase())));
        assert!(!request.contains("ram-gpu-watch"));
    }
}
