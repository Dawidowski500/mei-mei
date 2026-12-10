use super::*;

#[test]
fn catalog_reads_gross_prices_and_filters_products() {
    let html = r#"
      <h3><a href="/radeon/80068211/product">Gigabyte Radeon RX 9070 XT GAMING OC</a></h3>
      <div>Expected delivery: 4 - 5 working days</div>
      <div>1,070.<sup>99</sup></div><small>870.72 excl. VAT</small>
      <a href="/patriot/80068223/product"><h3>Patriot Viper &amp; Venom 32GB</h3></a>
      <div>Expected in 1 day</div><li>DDR5</li>
      <s>599.-</s><strong>556.<sup>-</sup></strong><small>452.03 excl. VAT</small>
      <h3><a href="/gre/21973836/product">RX 9070 GRE</a></h3>
      <div>730.99</div><small>594.30 excl. VAT</small>
      <h3><a href="/aegis/21063539/product">G.Skill Aegis DDR4</a></h3>
      <div>385.-</div><small>313.01 excl. VAT</small>"#;
    let gpu = parse_page(html, Category::Gpu).unwrap();
    assert_eq!(gpu.len(), 1);
    assert_eq!(gpu[0].delivered(), Some(108_094));
    assert_eq!(gpu[0].stock, Availability::InStock);
    let ram = parse_page(html, Category::Ram).unwrap();
    assert_eq!(ram.len(), 1);
    assert_eq!(ram[0].title, "Patriot Viper & Venom 32GB");
    assert_eq!(ram[0].delivered(), Some(56_595));
    assert_eq!(ram[0].stock, Availability::Incoming);
    assert_eq!(ram[0].ram_gb, Some(32));
    assert_eq!(gpu[0].ram_gb, None);
}

#[test]
fn ram_capacity_uses_kit_totals_and_keeps_ambiguous_sizes_unclassified() {
    let ram = Category::Ram;
    assert_eq!(ram.ram_capacity("DDR5 8GB module", ""), Some(8));
    assert_eq!(ram.ram_capacity("DDR5 16 GB DIMM", ""), Some(16));
    assert_eq!(ram.ram_capacity("DDR5 2×16 GB kit", ""), Some(32));
    assert_eq!(ram.ram_capacity("DDR5 DIMM 32GB", "2 x 32 GB"), Some(64));
    assert_eq!(ram.ram_capacity("DDR5 16 GB / 32 GB", ""), None);
    assert_eq!(ram.ram_capacity("DDR5 6000 MT/s", ""), None);
}

#[test]
fn rejects_a_blocked_page() {
    assert!(parse_page("<h1>Access denied</h1>", Category::Gpu).is_err());
}

#[test]
fn amazon_searches_ram_generally_and_by_capacity() {
    let queries: Vec<_> = (1..=5)
        .map(|page| Retailer::AmazonDe.url(Category::Ram, page))
        .collect();
    assert_eq!(
        queries,
        [
            "DDR5+RAM",
            "8GB+DDR5+RAM",
            "16GB+DDR5+RAM",
            "32GB+DDR5+RAM",
            "64GB+DDR5+RAM",
        ]
        .map(|query| format!("https://www.amazon.de/s?k={query}&i=computers"))
    );
}

#[test]
fn ram_tiers_come_from_speed_and_latency_in_the_title() {
    let tier = RamTier::from_title;
    for title in [
        "DDR5 64GB 6000MHz CL30",
        "Vengeance DDR5 6000MHz C30-36-36-76",
        "FURY Beast 6400MT/s DDR5 CL32",
        "DDR5-6000 CL36 kit",
        "DDR5 64GB PC 6000 CL30",
        "DDR5 (PC5-48000) CL30",
    ] {
        assert_eq!(tier(title), Some(RamTier::Good), "{title}");
    }
    for title in [
        "DDR5 6000MHz CL40",
        "DDR5 5600MHz CL36",
        "DDR5 5600 MHz C40",
    ] {
        assert_eq!(tier(title), Some(RamTier::Mid), "{title}");
    }
    for title in [
        "DDR5 4800MHz CL40",
        "DDR5 5200MHz CL40",
        "DDR5 5600MHz CL46",
        "DDR5 6000MHz",
        "DDR5 CL30",
    ] {
        assert_eq!(tier(title), None, "{title}");
    }
}
