use super::*;
use crate::catalog::{Availability, Retailer};

#[test]
fn alerts_include_price_basis_original_link_and_disable_mentions() {
    let offer = Offer {
        id: "1".into(),
        title: "Test DDR5 @everyone".into(),
        url: "https://www.amazon.co.uk/dp/B0DSWJL78F".into(),
        price: Some(19999),
        stock: Availability::InStock,
        retailer: Retailer::AmazonUk,
        shipping: None,
        ram_gb: Some(16),
    };
    let checkout = payload(&offer, 23499, false, Some(30000));
    let card = &checkout["embeds"][0];
    assert_eq!(card["title"], "🎮 RX 9070 XT · ≈€234.99");
    assert_eq!(card["url"], offer.url);
    let text = card["description"].as_str().unwrap();
    assert!(text.contains("**Amazon UK** · check delivery at checkout"));
    assert!(text.ends_with("€65.01 under your €300.00 target"));
    assert_eq!(checkout["allowed_mentions"]["parse"], json!([]));
    let buttons = &checkout["components"][0]["components"];
    assert_eq!(buttons[0]["url"], offer.url);
    assert_eq!(buttons[1]["custom_id"], "fake");

    let ram = Offer {
        title: "Test DDR5 6000MHz CL30".into(),
        retailer: Retailer::Elara,
        ..offer
    };
    let card = &payload(&ram, 23499, true, None)["embeds"][0];
    assert_eq!(card["title"], "🟢 16 GB Good RAM · €234.99");
    assert!(
        card["description"]
            .as_str()
            .unwrap()
            .ends_with("**Elara** · delivered")
    );
}

#[test]
fn short_discord_rate_limits_retry_and_long_limits_defer() {
    assert_eq!(
        retry_delay(Some(r#"{"retry_after":0.5}"#)),
        Some(Duration::from_millis(500))
    );
    assert_eq!(retry_delay(Some(r#"{"retry_after":120}"#)), None);
    assert_eq!(retry_delay(Some(r#"{"retry_after":-1}"#)), None);
}
