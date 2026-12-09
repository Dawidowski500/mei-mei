use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use super::{Availability, Category, Offer, Retailer};

const PAGE_SIZE: usize = 50;

pub(super) fn search_url(category: Category, page: u8) -> String {
    let query = match category {
        Category::Ram => "DDR5",
        Category::Gpu => "9070%20XT",
    };
    let first = first_record(page);
    format!(
        "https://wss2.cex.ie.webuy.io/v3/boxes?q={query}&firstRecord={first}&count={PAGE_SIZE}&sortBy=relevance&sortOrder=desc"
    )
}

fn first_record(page: u8) -> usize {
    1 + usize::from(page.saturating_sub(1)) * PAGE_SIZE
}

#[derive(Deserialize)]
struct Envelope {
    response: Response,
}

#[derive(Deserialize)]
struct Response {
    ack: String,
    data: Option<SearchResults>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchResults {
    boxes: Option<Vec<Listing>>,
    total_records: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listing {
    box_id: String,
    box_name: String,
    category_name: String,
    sell_price: Option<f64>,
    out_of_stock: Option<u8>,
    out_of_ecom_stock: Option<u8>,
    ecom_quantity_on_hand: Option<u32>,
    web_sell_allowed: Option<u8>,
}

pub(super) fn parse_page(body: &str, category: Category, page: u8) -> Result<(Vec<Offer>, bool)> {
    let response: Envelope = serde_json::from_str(body).context("reading CeX search JSON")?;
    let response = response.response;
    ensure!(
        response.ack == "Success",
        "CeX search failed: {}",
        response.ack
    );
    let results = response.data.context("missing CeX search data")?;
    ensure!(
        results.boxes.is_some() || results.total_records == Some(0),
        "missing CeX product listings"
    );
    let listings = results.boxes.unwrap_or_default();
    let last_page = listings.is_empty()
        || results
            .total_records
            .map_or(listings.len() < PAGE_SIZE, |total| {
                first_record(page) - 1 + listings.len() >= total
            });
    let offers = listings
        .into_iter()
        .filter_map(|listing| listing.into_offer(category))
        .collect();
    Ok((offers, last_page))
}

impl Listing {
    fn into_offer(self, category: Category) -> Option<Offer> {
        let department = self.category_name.to_ascii_lowercase().replace('-', " ");
        let matches_department = match category {
            Category::Ram => department.contains("memory"),
            Category::Gpu => department.contains("graphics card"),
        };
        if !matches_department
            || !category.matches(&self.box_name, &self.category_name)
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
        let stock = if self.out_of_stock == Some(1)
            || self.out_of_ecom_stock == Some(1)
            || self.ecom_quantity_on_hand == Some(0)
            || self.web_sell_allowed == Some(0)
        {
            Availability::Unavailable
        } else if self.out_of_ecom_stock == Some(0)
            || self
                .ecom_quantity_on_hand
                .is_some_and(|quantity| quantity > 0)
        {
            Availability::InStock
        } else {
            Availability::Unknown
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
mod tests {
    use super::*;

    #[test]
    fn desktop_ram_uses_retail_price_and_online_stock() {
        let body = r#"{"response":{"ack":"Success","data":{"totalRecords":4,"boxes":[
            {"boxId":"DESKTOP","boxName":"32 GB PC44800 5600MHz Memory",
             "categoryName":"Memory - Desktop DDR5","sellPrice":99.95,"cashPrice":40,
             "outOfEcomStock":0,"ecomQuantityOnHand":2},
            {"boxId":"LAPTOP","boxName":"32 GB PC44800 5600MHz Memory",
             "categoryName":"Memory - Laptop DDR5","sellPrice":35,"outOfEcomStock":0},
            {"boxId":"SODIMM","boxName":"32GB DDR5 SO–DIMM",
             "categoryName":"Memory - DDR5","sellPrice":40,"outOfEcomStock":0},
            {"boxId":"STOREONLY","boxName":"16GB DDR5 DIMM",
             "categoryName":"Memory - DDR5","sellPrice":100,"outOfStock":0,"outOfEcomStock":1}
        ]}}}"#;
        let (offers, last_page) = parse_page(body, Category::Ram, 1).unwrap();
        assert!(last_page);
        assert_eq!(offers.len(), 2);
        assert_eq!(offers[0].ram_gb, Some(32));
        assert_eq!(offers[0].price, Some(9_995));
        assert_eq!(offers[0].delivered(), Some(10_490));
        assert_eq!(offers[0].availability(), Availability::InStock);
        assert_eq!(offers[1].shipping_cost(), Some(0));
        assert_eq!(offers[1].availability(), Availability::Unavailable);
    }

    #[test]
    fn gpu_results_require_a_matching_graphics_card_and_use_raw_pagination() {
        let body = r#"{"response":{"ack":"Success","data":{"totalRecords":51,"boxes":[
            {"boxId":"XT","boxName":"Sapphire Pulse Radeon RX 9070 XT 16GB",
             "categoryName":"GRAPHICS-CARDS-PCI-E","sellPrice":750,"ecomQuantityOnHand":1},
            {"boxId":"NONXT","boxName":"Sapphire Pulse Radeon RX 9070 16GB",
             "categoryName":"Graphics Cards","sellPrice":600,"ecomQuantityOnHand":1},
            {"boxId":"PC","boxName":"Gaming PC Radeon RX 9070 XT",
             "categoryName":"Desktop PCs","sellPrice":1000,"ecomQuantityOnHand":1}
        ]}}}"#;
        let (offers, last_page) = parse_page(body, Category::Gpu, 1).unwrap();
        assert!(!last_page);
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].url, "https://ie.webuy.com/product-detail?id=XT");
        assert_eq!(offers[0].delivered(), Some(75_000));
        assert!(search_url(Category::Gpu, 2).contains("firstRecord=51"));
        assert!(parse_page(body, Category::Gpu, 2).unwrap().1);
    }
}
