# RAM, GPU & PS5 Pro Watch

A Discord bot for DDR5 RAM and Radeon RX 9070 XT listings from Paradigit, MemoryC, Caseking, Amazon Ireland, Amazon Germany, Amazon UK, Elara, Overclockers UK, and Scan UK, plus PS5 Pro price and stock alerts from Smyths Toys Ireland and Currys Ireland.

## Run the Discord bot

1. Create a Discord application with a bot user and install it in your server with the `bot` scope. Allow **View Channel**, **Send Messages**, and **Embed Links** in the alerts channel. [Discord bot setup](https://docs.discord.com/developers/quick-start/getting-started)
2. Turn on Discord Developer Mode, right-click your alert channel, and choose **Copy Channel ID**. Put the channel ID and bot token in a local `.env` file as `DISCORD_CHANNEL_ID` and `DISCORD_BOT_TOKEN`. [Discord channel ID guide](https://support.discord.com/hc/en-us/articles/206346498-Where-can-I-find-my-User-Server-Message-ID)

```sh
cargo build --release --locked
python3 -m venv .venv
.venv/bin/pip install -r requirements-gateway.txt
(set -a; . ./.env && .venv/bin/python discord_gateway.py)
```

The launcher runs the watcher and connects to Discord for presence, slash commands, and embeds. It scans at startup and every 15 minutes by default. It checks up to three catalog pages per category, with one page per category at Scan, Smyths, Currys, and each Amazon storefront. Elara's RAM catalog covers desktop DDR5. Pass `--interval 10` or `--pages 5` to change the polling interval or catalog depth. Run `cargo run --release -- --check` with the same environment variables for a single alert check.

## Prices and Irish delivery

- Paradigit delivered prices add €9.95 per single-item order. [Paradigit shipping policy](https://www.paradigit.ie/customer-service/order-delivery/shipping-methods/)
- MemoryC delivered prices use the Irish shipping charge shown on each listing, including free shipping when explicitly shown. [MemoryC Irish catalog](https://www.memoryc.ie/computer-memory/ddr5/c-251?fc=IE)
- Elara delivered prices include €5.95 shipping below €250 and free shipping above €250. A listing at exactly €250 shows **Checkout**. [Elara delivery policy](https://www.elara.ie/delivery.aspx)
- Amazon, Caseking, Overclockers UK, and Scan UK show **Checkout** for the Irish delivered total. Set your Republic of Ireland address in the browser to verify eligibility, shipping, VAT and any import charges. Amazon UK, Overclockers UK, and Scan UK list prices in GBP. The Scan catalog excludes refurbished listings and bundles. [Amazon UK import charges](https://digprjsurvey.amazon.co.uk/csad/help/node/G8VRJ7Y8Z3T5WPV3) · [Caseking delivery costs](https://www.caseking.de/en/cp/shipping_costs/cp_000014.html) · [Overclockers UK delivery](https://help.overclockers.co.uk/hc/en-gb/articles/25405437428125-Do-you-deliver-to-Ireland) · [Scan UK delivery](https://www.scan.co.uk/help/orders/delivery/delivery-europe)

Priced Amazon listings count as in stock unless Amazon explicitly marks them unavailable. The watcher converts GBP item prices to estimated euros using the latest available ECB reference rate and caches the rate alongside price history. RAM capacities refer to the full kit. [ECB reference rates](https://www.ecb.europa.eu/stats/policy_and_exchange_rates/euro_reference_exchange_rates/html/index.en.html)

## Discord price alerts

Default targets are strictly below €850 for an RX 9070 XT, €900 for a PS5 Pro, €150 for a 16 GB kit, €300 for a 32 GB kit, and €600 for a 64 GB kit. Edit `${XDG_CONFIG_HOME:-$HOME/.config}/ram-gpu-watch/alerts.json` to override them. RAM keys are total kit capacities in GB and values are whole euro amounts. Omit a RAM size from the map to disable its price alerts, set `gpu_under_eur` to `null` to disable GPU alerts, or set `ps5_pro_under_eur` to `null` to disable PS5 Pro price alerts. Smyths and Currys restock alerts remain active when the PS5 Pro price target is disabled.

```json
{
  "gpu_under_eur": 850,
  "ps5_pro_under_eur": 900,
  "ram_under_eur": { "16": 150, "32": 300, "64": 600 }
}
```

**Deal** uses the delivered price where available. **Check checkout** uses the item price when Irish shipping or charges are unknown. The bot alerts on in-stock listings and follows the watcher's existing stock assumption for priced Amazon listings. A listing alerts again after a later check puts it at or above the target or reports it as out of stock. Failed Discord posts are retried on subsequent checks. A failed storefront check preserves the existing alert history. The bot keeps its alert history per channel.

PS5 Pro alerts also watch availability at Smyths and Currys. When either site reports a listing in stock, the bot posts once for that stock period; it posts a deal alert when the price is under €900 and an **In stock** alert when the price is higher. An out-of-stock result rearms the alert for the next restock.

## Slash commands and channel panels

- `/status` shows the last scan time, check results, and alert thresholds.
- `/deals` shows the lowest qualifying price found for each target in the last scan, including listings already posted as alerts.
- `/current-best` and the **Current Best** panel compare the cheapest in-stock listing from all stores with the cheapest across Amazon Ireland, Germany, and the UK. The comparison covers RX 9070 XT, PS5 Pro, 8 GB, 16 GB, 32 GB, 64 GB, and any extra RAM sizes with active targets. It includes prices above alert thresholds and uses delivered prices where available. Item prices with unknown Irish fees are marked **check checkout**. Priced Amazon listings use the same stock rules as alerts.

The comparison lists failed Amazon checks. When a watch has no fresh Amazon result, a saved listing from a failed storefront can appear with its last-check time. Cached prices stay outside the all-store comparison and alert decisions.

The commands reply privately in the alerts channel. If Discord blocks command registration, check that the app is installed in your server with the `applications.commands` scope. [Discord application commands](https://docs.discord.com/developers/interactions/application-commands#authorizing-your-application)

The Gateway launcher also creates two embed messages in the alerts channel. **Current Best** lists in-stock prices and links. **Bot Status** shows the last scan time, check results, alert count, and targets. The bot edits the same messages after each scan, every 15 minutes by default. It remembers their IDs across restarts and replaces a deleted message after the next scan. Give the bot **Embed Links** in the alerts channel. [Discord permissions](https://docs.discord.com/developers/topics/permissions)
