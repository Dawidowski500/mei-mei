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
