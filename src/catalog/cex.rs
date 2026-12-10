use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Deserializer};
use serde_json::json;

use super::{Availability, Category, Offer, Retailer};

pub(super) const SEARCH_URL: &str = "https://search.webuy.io/1/indexes/*/queries";
const DESKTOP_DDR5_ID: u16 = 1086;
const DESKTOP_DDR5_NAME: &str = "Memory - Desktop DDR5";

pub(super) fn search_body(category: Category, page: u8) -> String {
    let (index, query) = match category {
        Category::Ram => (
            "prod_cex_ie_price_asc",
            format!("query=&filters=categoryId%3D{DESKTOP_DDR5_ID}"),
        ),
        Category::Gpu => ("prod_cex_ie", "query=9070xt".to_owned()),
    };
    let page = page - 1;
    json!({
        "requests": [{
            "indexName": index,
            "params": format!("{query}&hitsPerPage=50&page={page}"),
        }],
    })
    .to_string()
}

#[derive(Deserialize)]
struct Envelope {
    results: [SearchResults; 1],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchResults {
    hits: Vec<Listing>,
    page: u8,
    nb_pages: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listing {
    box_id: String,
    box_name: String,
    category_name: String,
    #[serde(default, deserialize_with = "deserialize_category_id")]
    category_id: Option<u16>,
    sell_price: Option<f64>,
    ecom_quantity: Option<i64>,
    origin: Option<String>,
}

fn deserialize_category_id<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u16>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum CategoryId {
        Number(u16),
        Text(String),
    }

    Ok(
        Option::<CategoryId>::deserialize(deserializer)?.and_then(|id| match id {
            CategoryId::Number(number) => Some(number),
            CategoryId::Text(text) => text.parse().ok(),
        }),
    )
}

pub(super) fn parse_page(body: &str, category: Category, page: u8) -> Result<(Vec<Offer>, bool)> {
    let Envelope { results: [result] } =
        serde_json::from_str(body).context("reading CeX search JSON")?;
    ensure!(
        result.page == page - 1,
        "CeX returned the wrong search page"
    );
    let last_page = usize::from(page) >= result.nb_pages;
    let offers = result
        .hits
        .into_iter()
        .filter_map(|listing| listing.into_offer(category))
        .collect();
    Ok((offers, last_page))
}

impl Listing {
    fn into_offer(self, category: Category) -> Option<Offer> {
        let specs = match category {
            Category::Ram
                if self.category_id == Some(DESKTOP_DDR5_ID)
                    || self.category_name.eq_ignore_ascii_case(DESKTOP_DDR5_NAME) =>
            {
                DESKTOP_DDR5_NAME
            }
            Category::Gpu
                if self
                    .category_name
                    .to_ascii_lowercase()
                    .replace('-', " ")
                    .contains("graphics card") =>
            {
                &self.category_name
            }
            _ => return None,
        };
        if self
            .origin
            .as_deref()
            .is_some_and(|origin| !origin.eq_ignore_ascii_case("IE"))
            || !category.matches(&self.box_name, specs)
            || self.box_id.is_empty()
            || !self
                .box_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return None;
        }

        let cents = (self.sell_price? * 100.0).round();
        if !(1.0..=100_000_000.0).contains(&cents) {
            return None;
        }
        let price = cents as u64;
        let stock = match self.ecom_quantity {
            Some(quantity) if quantity > 0 => Availability::InStock,
            Some(_) => Availability::Unavailable,
            None => Availability::Unknown,
        };
        let retailer = Retailer::CexIe;
        Some(Offer {
            url: format!("{}/product-detail?id={}", retailer.base(), self.box_id),
            id: self.box_id,
            ram_gb: category.ram_capacity(&self.box_name, ""),
            title: self.box_name,
            price: Some(price),
            stock,
            retailer,
            shipping: Some(if price < 10_000 { 495 } else { 0 }),
        })
    }
}

#[cfg(test)]
mod tests;
