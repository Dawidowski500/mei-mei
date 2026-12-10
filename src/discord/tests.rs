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
    let checkout = payload(&offer, 23499, false);
    let text = checkout["content"].as_str().unwrap();
    assert!(text.contains("Check checkout · Amazon UK · ≈€234.99 item price"));
    assert!(text.ends_with("<https://www.amazon.co.uk/dp/B0DSWJL78F>"));
    assert_eq!(checkout["allowed_mentions"]["parse"], json!([]));
    assert!(
        payload(
            &Offer {
                retailer: Retailer::Elara,
                ..offer
            },
            23499,
            true
        )["content"]
            .as_str()
            .unwrap()
            .contains("Deal · Elara · €234.99 delivered")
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
