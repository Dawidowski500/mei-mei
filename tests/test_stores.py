"""Store page parsing and listing classification."""

import json
import unittest

from meimei import fx
from meimei.fetch import page_url
from meimei.models import Availability, Category, RamTier, Retailer
from meimei.stores import amazon, cex, paradigit, retailers

RAM, GPU = Category.RAM, Category.GPU


class ModelTests(unittest.TestCase):
    def test_ram_capacity_uses_kit_totals_and_leaves_ambiguous_sizes_unclassified(self):
        for title, specs, size in [
            ("DDR5 8GB module", "", 8),
            ("DDR5 16 GB DIMM", "", 16),
            ("DDR5 2×16 GB kit", "", 32),
            ("DDR5 DIMM 32GB", "2 x 32 GB", 64),
            ("DDR5 16 GB / 32 GB", "", None),
            ("DDR5 6000 MT/s", "", None),
        ]:
            self.assertEqual(RAM.ram_capacity(title, specs), size, title)

    def test_ram_tiers_come_from_speed_and_latency_in_the_title(self):
        expected = {
            RamTier.GOOD: [
                "DDR5 64GB 6000MHz CL30",
                "Vengeance DDR5 6000MHz C30-36-36-76",
                "FURY Beast 6400MT/s DDR5 CL32",
                "DDR5-6000 CL36 kit",
                "DDR5 64GB PC 6000 CL30",
                "DDR5 (PC5-48000) CL30",
            ],
            RamTier.MID: ["DDR5 6000MHz CL40", "DDR5 5600MHz CL36", "DDR5 5600 MHz C40"],
            None: [
                "DDR5 4800MHz CL40",
                "DDR5 5200MHz CL40",
                "DDR5 5600MHz CL46",
                "DDR5 6000MHz",
                "DDR5 CL30",
            ],
        }
        for tier, titles in expected.items():
            for title in titles:
                self.assertEqual(RamTier.from_title(title), tier, title)

    def test_amazon_searches_ram_generally_and_by_capacity(self):
        queries = ["DDR5+RAM", "8GB+DDR5+RAM", "16GB+DDR5+RAM", "32GB+DDR5+RAM", "64GB+DDR5+RAM"]
        self.assertEqual(
            [page_url(Retailer.AMAZON_DE, RAM, page) for page in range(1, 6)],
            [f"https://www.amazon.de/s?k={query}&i=computers" for query in queries],
        )

    def test_exchange_rate_converts_in_the_correct_direction_and_rounds(self):
        xml = (
            "<Cube><Cube time='2026-12-09'><Cube currency='USD' rate='1.125'/>"
            "<Cube currency='GBP' rate='0.8'/></Cube></Cube>"
        )
        rate = fx.parse(xml)
        self.assertEqual(rate.to_eur(10000), 12500)
        self.assertEqual(rate.to_eur(9999), 12499)
        self.assertEqual(rate.to_eur(2), 3)
        with self.assertRaises(ValueError):
            fx.parse(xml.replace("0.8", "0.00000"))


class ParadigitTests(unittest.TestCase):
    def test_reads_gross_prices_and_filters_products(self):
        html = """
          <h3><a href="/radeon/80068211/product">Gigabyte Radeon RX 9070 XT GAMING OC</a></h3>
          <div>Expected delivery: 4 - 5 working days</div>
          <div>1,070.<sup>99</sup></div><small>870.72 excl. VAT</small>
          <a href="/patriot/80068223/product"><h3>Patriot Viper &amp; Venom 32GB</h3></a>
          <div>Expected in 1 day</div><li>DDR5</li>
          <s>599.-</s><strong>556.<sup>-</sup></strong><small>452.03 excl. VAT</small>
          <h3><a href="/gre/21973836/product">RX 9070 GRE</a></h3>
          <div>730.99</div><small>594.30 excl. VAT</small>
          <h3><a href="/aegis/21063539/product">G.Skill Aegis DDR4</a></h3>
          <div>385.-</div><small>313.01 excl. VAT</small>"""
        (gpu,) = paradigit.parse_page(html, GPU)
        self.assertEqual(gpu.delivered, 108_094)
        self.assertEqual(gpu.stock, Availability.IN_STOCK)
        self.assertIsNone(gpu.ram_gb)
        (ram,) = paradigit.parse_page(html, RAM)
        self.assertEqual(ram.title, "Patriot Viper & Venom 32GB")
        self.assertEqual(ram.delivered, 56_595)
        self.assertEqual(ram.stock, Availability.INCOMING)
        self.assertEqual(ram.ram_gb, 32)

    def test_rejects_a_blocked_page(self):
        with self.assertRaises(ValueError):
            paradigit.parse_page("<h1>Access denied</h1>", GPU)


class AmazonTests(unittest.TestCase):
    def test_prices_use_the_store_currency_and_skip_reference_prices(self):
        for shop, price, old_price in [
            (Retailer.AMAZON_IE, "€1,079.99", "€1,200.99"),
            (Retailer.AMAZON_DE, "1.079,99 €", "1.200,99 €"),
            (Retailer.AMAZON_UK, "£1,079.99", "£1,200.99"),
        ]:
            html = f"""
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
                </div>"""
            (offer,) = amazon.parse_page(html, shop, GPU)
            self.assertEqual(offer.price, 107999)
            self.assertEqual(offer.stock, Availability.IN_STOCK)
            self.assertIsNone(offer.delivered)
            self.assertEqual(offer.url, f"{shop.base}/dp/B0DSWJL78F")

    def test_laptop_memory_is_excluded_and_blocked_pages_are_errors(self):
        html = """<div data-asin="B0FFGAM1NG" data-component-type="s-search-result">
             <h2>Crucial DDR5 32GB Laptop Memory</h2>
             <span class="a-price"><span class="a-offscreen">&euro;239.95</span></span>
        </div>"""
        self.assertEqual(amazon.parse_page(html, Retailer.AMAZON_IE, RAM), [])
        with self.assertRaises(ValueError):
            amazon.parse_page("<title>Robot Check</title>", Retailer.AMAZON_IE, GPU)

    def test_unavailable_listings_are_kept_without_a_price(self):
        for shop, message in [
            (Retailer.AMAZON_IE, "Currently unavailable."),
            (Retailer.AMAZON_UK, "Temporarily out of stock."),
            (Retailer.AMAZON_DE, "Derzeit nicht auf Lager."),
        ]:
            html = f"""
                <div data-asin="B0DSWJL78F" data-component-type="s-search-result">
                    <h2>Radeon RX 9070 XT Gaming OC</h2><span>{message}</span>
                </div>
                <div data-asin="B0FFGAM1NG" data-component-type="s-search-result">
                    <h2>Radeon RX 9070 XT Gaming OC</h2><span>See buying options</span>
                </div>"""
            (offer,) = amazon.parse_page(html, shop, GPU)
            self.assertEqual(offer.stock, Availability.UNAVAILABLE)
            self.assertIsNone(offer.price)


class RetailerTests(unittest.TestCase):
    def test_elara_reads_current_prices_and_applies_irish_delivery(self):
        html = """
          <a href="/productdetail.aspx?mancode=RAM123&amp;manufacturer=Kingston">Free Delivery</a>
          <a href="/productdetail.aspx?mancode=RAM123&amp;manufacturer=Kingston">Kingston DDR5 kit 32GB (2x16GB)</a>
          <span>3 Available to Ship</span><span>RRP <s>€475.99</s></span><strong>€ 199.95</strong>
          <a href="/productdetail.aspx?mancode=RAM123&amp;manufacturer=Kingston">Kingston DDR5 32GB product specifications</a>
          <a href="/productdetail.aspx?productcode=RAM456">Crucial DDR5 64GB kit 2 x 32 GB</a>
          <span>2 Available to Ship</span><strong>€ 399.95</strong>
          <a href="productdetail.aspx?productcode=RAM789">ADATA DDR5 16GB memory module</a>
          <span>0 Available to Ship</span><strong>€250.00</strong>
        """
        offers = retailers.parse_page(html, Retailer.ELARA, RAM)
        self.assertEqual([offer.delivered for offer in offers], [20590, 39995, None])
        self.assertEqual(offers[0].ram_gb, 32)
        self.assertEqual(offers[0].stock, Availability.IN_STOCK)
        self.assertEqual(offers[2].stock, Availability.UNAVAILABLE)
        self.assertEqual(
            offers[0].url,
            "https://www.elara.ie/productdetail.aspx?mancode=RAM123&manufacturer=Kingston",
        )
        self.assertEqual(retailers.parse_page("<p>0 Results Found</p>", Retailer.ELARA, GPU), [])
        with self.assertRaises(ValueError):
            retailers.parse_page("<h1>Access denied</h1>", Retailer.ELARA, GPU)

    def test_overclockers_tracks_current_pound_price_and_stock(self):
        html = """
          <a href="/radeon/GRA-XFX-05454.html">XFX Radeon RX 9070 XT Gaming Edition</a>
          <s>Price reduced from £929.99 to</s><strong>£899.99</strong><small>Incl. VAT</small>
          <span>In Stock</span>
        """
        (offer,) = retailers.parse_page(html, Retailer.OVERCLOCKERS, GPU)
        self.assertEqual(offer.id, "GRA-XFX-05454")
        self.assertEqual(offer.price, 89999)
        self.assertIsNone(offer.delivered)
        self.assertEqual(offer.stock, Availability.IN_STOCK)
        ram = """
          <a href="/ddr5-kit/MEM-KNG-09506.html">Kingston DDR5 64GB (2x32GB) Kit</a>
          £399.99 Incl. VAT In Stock
          <a href="/ddr5-filler/MEM-VCR-09635.html">V-Color DDR5 RGB Filler Kit</a>
          £35.99 Incl. VAT In Stock
        """
        (offer,) = retailers.parse_page(ram, Retailer.OVERCLOCKERS, RAM)
        self.assertEqual(offer.ram_gb, 64)

    def test_scan_excludes_refurbished_and_keeps_unpriced_out_of_stock(self):
        html = """
          <a href="/products/xfx-radeon-card">XFX Radeon RX 9070 XT Gaming Edition</a>
          LN156797 <strong>£899.99</strong> From £22.45 per month <span>In stock</span>
          <a href="/products/refurbished-asus-card">Refurbished ASUS RX 9070 XT Graphics Card</a>
          LN156798 <strong>£619.99</strong> <span>In stock</span>
          <a href="/products/asrock-radeon-card">ASRock RX 9070 XT Graphics Card</a>
          LN156799 From £19.99 per month <button>Notify me when available</button>
          <a href="/products/asus-board-bundle">ASUS RX 9070 XT and motherboard bundle</a>
          LN156800 <strong>£1,099.99</strong> <span>In stock</span>
        """
        first, second = retailers.parse_page(html, Retailer.SCAN, GPU)
        self.assertEqual(first.price, 89999)
        self.assertEqual(first.stock, Availability.IN_STOCK)
        self.assertIsNone(second.price)
        self.assertEqual(second.stock, Availability.UNAVAILABLE)

    def test_memoryc_uses_the_stated_irish_delivery_charge(self):
        html = """
          <a href="/17029-ddr5.html"><img src="photo.jpg"></a>
          <a href="/17029-ddr5.html">G.Skill DDR5 32GB Memory</a>
          €199<sup>95</sup> incl. VAT <span>1 IN STOCK</span>
          Free shipping within <a href="/country">Ireland</a>!
          <a href="/17100-ddr5.html">Kingston DDR5 8GB RAM</a>
          €90<sup>99</sup> incl. VAT <span>1 IN STOCK</span>
          Shipping within Ireland only €&nbsp;7.99 -or spend €100 to get free shipping
          <a href="/17110-ddr5.html">Kingston DDR5 16GB RAM</a>
          €209<sup>90</sup> incl. VAT <span>1 IN STOCK</span>
          <footer>Free Shipping When You Spend €100</footer>"""
        offers = retailers.parse_page(html, Retailer.MEMORYC, RAM)
        self.assertEqual([offer.delivered for offer in offers], [19995, 9898, None])
        self.assertEqual(offers[0].stock, Availability.IN_STOCK)

    def test_caseking_reads_the_discounted_price(self):
        html = """
          <a href="/en/radeon/GCAR-029.html">ASRock Radeon RX 9070 XT Taichi OC</a>
          <a href="/en/radeon/GCAR-029.html#reviews">(5)</a>
          <del>Price reduced from 1.099,00 € to</del> 999,00 €
          Incl. VAT, add. delivery costs <div>Out of Stock</div>
          <a href="/en/radeon/GCAR-029.html">See Details</a>"""
        offer = retailers.parse_page(html, Retailer.CASEKING, GPU)[0]
        self.assertEqual(offer.price, 99900)
        self.assertIsNone(offer.delivered)
        self.assertEqual(offer.stock, Availability.UNAVAILABLE)


def cex_body(hits, page=0, pages=1):
    return json.dumps({"results": [{"page": page, "nbPages": pages, "hits": hits}]})


def hit(box_id, name, category, price, quantity=1, **extra):
    return {
        "boxId": box_id,
        "boxName": name,
        "categoryName": category,
        "sellPrice": price,
        "ecomQuantity": quantity,
        **extra,
    }


class CexTests(unittest.TestCase):
    def test_desktop_ram_uses_retail_price_and_online_stock(self):
        desktop = "Memory - Desktop DDR5"
        body = cex_body(
            [
                hit(
                    "DESKTOP", "32 GB PC44800 5600MHz Memory", desktop, 99.95, 2, categoryId="1086"
                ),
                hit("LAPTOP", "32 GB PC44800 5600MHz Memory", "Memory - Laptop DDR5", 35),
                hit("SODIMM", "32GB DDR5 SO–DIMM", desktop, 40),
                hit("UK", "32GB DDR5 DIMM", desktop, 20, origin="UK"),
                hit("STOREONLY", "16GB DDR5 DIMM", desktop, 100, 0),
            ]
        )
        self.assertEqual(
            json.loads(cex.search_body(RAM, 1))["requests"][0],
            {
                "indexName": "prod_cex_ie_price_asc",
                "params": "query=&filters=categoryId%3D1086&hitsPerPage=50&page=0",
            },
        )
        offers, last_page = cex.parse_page(body, RAM, 1)
        self.assertTrue(last_page)
        first, second = offers
        self.assertEqual((first.ram_gb, first.price, first.delivered), (32, 9_995, 10_490))
        self.assertEqual(first.availability, Availability.IN_STOCK)
        self.assertEqual(second.shipping_cost, 0)
        self.assertEqual(second.availability, Availability.UNAVAILABLE)

    def test_gpu_results_must_be_matching_graphics_cards(self):
        body = cex_body(
            [
                hit("XT", "Sapphire Pulse Radeon RX 9070XT 16GB", "GRAPHICS-CARDS-PCI-E", 750),
                hit("XTSPACED", "ASUS TUF Radeon RX 9070 XT 16GB", "Graphics Cards - PCI-E", 760),
                hit("NONXT", "Sapphire Pulse Radeon RX 9070 16GB", "Graphics Cards", 600),
                hit("PC", "Gaming PC Radeon RX 9070 XT", "Desktop PCs", 1000),
            ],
            pages=2,
        )
        offers, last_page = cex.parse_page(body, GPU, 1)
        self.assertFalse(last_page)
        self.assertEqual([offer.id for offer in offers], ["XT", "XTSPACED"])
        self.assertEqual(offers[0].url, "https://ie.webuy.com/product-detail?id=XT")
        self.assertEqual(offers[0].delivered, 75_000)
        self.assertEqual(
            json.loads(cex.search_body(GPU, 2))["requests"][0]["params"],
            "query=9070xt&hitsPerPage=50&page=1",
        )
        with self.assertRaises(ValueError):
            cex.parse_page(body, GPU, 2)
        self.assertTrue(cex.parse_page(cex_body([], page=1, pages=2), GPU, 2)[1])

    def test_unexpected_json_is_an_error(self):
        with self.assertRaises(ValueError):
            cex.parse_page('{"results": []}', GPU, 1)


if __name__ == "__main__":
    unittest.main()
