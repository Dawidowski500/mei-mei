use super::*;

#[test]
fn desktop_ram_uses_retail_price_and_online_stock() {
    let body = r#"{"results":[{"page":0,"nbPages":1,"hits":[
        {"boxId":"DESKTOP","boxName":"32 GB PC44800 5600MHz Memory",
         "categoryName":"Memory - Desktop DDR5","categoryId":"1086","sellPrice":99.95,
         "cashPriceCalculated":40,"ecomQuantity":2,"origin":"IE"},
        {"boxId":"LAPTOP","boxName":"32 GB PC44800 5600MHz Memory",
         "categoryName":"Memory - Laptop DDR5","sellPrice":35,"ecomQuantity":1},
        {"boxId":"SODIMM","boxName":"32GB DDR5 SO–DIMM",
         "categoryName":"Memory - Desktop DDR5","sellPrice":40,"ecomQuantity":1},
        {"boxId":"UK","boxName":"32GB DDR5 DIMM",
         "categoryName":"Memory - Desktop DDR5","sellPrice":20,"ecomQuantity":1,"origin":"UK"},
        {"boxId":"STOREONLY","boxName":"16GB DDR5 DIMM",
         "categoryName":"Memory - Desktop DDR5","sellPrice":100,"stores":["Dublin"],"ecomQuantity":0}
    ]}]}"#;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&search_body(Category::Ram, 1)).unwrap(),
        json!({"requests":[{
            "indexName":"prod_cex_ie_price_asc",
            "params":"query=&filters=categoryId%3D1086&hitsPerPage=50&page=0",
        }]}),
    );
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
    let body = r#"{"results":[{"page":0,"nbPages":2,"hits":[
        {"boxId":"XT","boxName":"Sapphire Pulse Radeon RX 9070XT 16GB",
         "categoryName":"GRAPHICS-CARDS-PCI-E","categoryId":"892","sellPrice":750,"ecomQuantity":1},
        {"boxId":"XTSPACED","boxName":"ASUS TUF Radeon RX 9070 XT 16GB",
         "categoryName":"Graphics Cards - PCI-E","categoryId":892,"sellPrice":760,"ecomQuantity":1},
        {"boxId":"NONXT","boxName":"Sapphire Pulse Radeon RX 9070 16GB",
         "categoryName":"Graphics Cards","sellPrice":600,"ecomQuantity":1},
        {"boxId":"PC","boxName":"Gaming PC Radeon RX 9070 XT",
         "categoryName":"Desktop PCs","sellPrice":1000,"ecomQuantity":1}
    ]}]}"#;
    let (offers, last_page) = parse_page(body, Category::Gpu, 1).unwrap();
    assert!(!last_page);
    assert_eq!(offers.len(), 2);
    assert_eq!(offers[0].url, "https://ie.webuy.com/product-detail?id=XT");
    assert_eq!(offers[0].delivered(), Some(75_000));
    assert_eq!(offers[1].id, "XTSPACED");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&search_body(Category::Gpu, 2)).unwrap(),
        json!({"requests":[{
            "indexName":"prod_cex_ie",
            "params":"query=9070xt&hitsPerPage=50&page=1",
        }]}),
    );
    assert!(parse_page(body, Category::Gpu, 2).is_err());
    let last = r#"{"results":[{"page":1,"nbPages":2,"hits":[]}]}"#;
    assert!(parse_page(last, Category::Gpu, 2).unwrap().1);
}
