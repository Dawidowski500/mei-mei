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
