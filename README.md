# RAM & GPU Watch

A Rust terminal app for DDR5 RAM and Radeon RX 9070 XT listings from Paradigit, MemoryC, Caseking, Amazon Ireland, Amazon Germany, Amazon UK, Elara, Overclockers UK, and Scan UK.

## Run

```sh
cargo run --release
```

The app refreshes at startup and every 15 minutes while open. It checks up to three catalog pages per category, with one page per category at Scan and each Amazon storefront. Elara's RAM catalog covers desktop DDR5. Change the interval in minutes and catalog depth with `cargo run --release -- --interval 10 --pages 5`.

| Key | Action |
| --- | --- |
| Tab or ← / → | Switch between RAM and GPU |
| c | Cycle All RAM, 8 GB, 16 GB, 32 GB, and 64 GB in the RAM tab |
| s | Cycle the store filter, including All stores |
| ↑ / ↓ or k / j | Select a listing |
| Enter | Open the listing in your browser |
| b | Open the store’s catalog or search for the current category |
| r | Refresh |
| q or Esc | Quit |

## Prices and Irish delivery

- Paradigit delivered prices add €9.95 per single-item order. [Paradigit shipping policy](https://www.paradigit.ie/customer-service/order-delivery/shipping-methods/)
- MemoryC delivered prices use the Irish shipping charge shown on each listing, including free shipping when explicitly shown. [MemoryC Irish catalog](https://www.memoryc.ie/computer-memory/ddr5/c-251?fc=IE)
- Elara delivered prices include €5.95 shipping below €250 and free shipping above €250. A listing at exactly €250 shows **Checkout**. [Elara delivery policy](https://www.elara.ie/delivery.aspx)
- Amazon, Caseking, Overclockers UK, and Scan UK show **Checkout** for the Irish delivered total. Set your Republic of Ireland address in the browser to verify eligibility, shipping, VAT and any import charges. Amazon UK, Overclockers UK, and Scan UK list prices in GBP. The Scan catalog excludes refurbished listings and bundles. [Amazon UK import charges](https://digprjsurvey.amazon.co.uk/csad/help/node/G8VRJ7Y8Z3T5WPV3) · [Caseking delivery costs](https://www.caseking.de/en/cp/shipping_costs/cp_000014.html) · [Overclockers UK delivery](https://help.overclockers.co.uk/hc/en-gb/articles/25405437428125-Do-you-deliver-to-Ireland) · [Scan UK delivery](https://www.scan.co.uk/help/orders/delivery/delivery-europe)

Amazon listings with a price display **In stock** by default. Explicit out-of-stock messages display **Unavailable**, including when there is no listed price.

Listings sort by item price from low to high. GBP item prices are converted to euros using the latest available ECB reference rate and marked with `≈`. The table shows the rate's date, and listing details and price history retain the original currency. The app caches the last rate alongside price history. If a rate has never been fetched, GBP prices appear as a separate group after EUR prices. Listings with no price appear at the end. [ECB reference rates](https://www.ecb.europa.eu/stats/policy_and_exchange_rates/euro_reference_exchange_rates/html/index.en.html)
RAM filters use the kit’s total capacity. Other capacities and listings with no clear capacity remain visible under All RAM.

Select a row to see its lowest recorded price and the change since its previous check. Paradigit history tracks the delivered price, and other stores track the item price. If a storefront blocks an automated refresh or its page layout changes, the app keeps its saved listings and shows the error under that store. Press `b` to browse the storefront directly. Prices are stored in `$XDG_STATE_HOME/ram-gpu-watch/prices.json` or `~/.local/state/ram-gpu-watch/prices.json`.

## Discord price alerts

The bot checks immediately and every 15 minutes while running. The terminal UI is optional.

1. Create a Discord application with a bot user, then install it in your server with the `bot` scope. Allow **View Channel** and **Send Messages** in your alert channel. [Discord bot setup](https://docs.discord.com/developers/quick-start/getting-started)
2. Turn on Discord Developer Mode, right-click your alert channel and copy its ID. Set `DISCORD_CHANNEL_ID` and `DISCORD_BOT_TOKEN` in the environment where you run the app. Keep the token out of your shell history and repository. For Bash or Zsh, `read -rs DISCORD_BOT_TOKEN` reads it without echoing, and `export DISCORD_BOT_TOKEN` makes it available to the app.
3. Run `cargo run --release -- --watch-alerts`. For a single check that can post matching deals, run `cargo run --release -- --check`. Set `--interval` to change the polling interval in minutes.

Default targets are strictly below €850 for an RX 9070 XT, €150 for a 16 GB kit, €300 for a 32 GB kit, and €600 for a 64 GB kit. Edit `${XDG_CONFIG_HOME:-$HOME/.config}/ram-gpu-watch/alerts.json` to override them. RAM keys are total kit capacities in GB and values are whole euro amounts. Omit a RAM size from the map to disable its alerts, or set the GPU target to `null` to disable GPU alerts.

```json
{
  "gpu_under_eur": 850,
  "ram_under_eur": { "16": 150, "32": 300, "64": 600 }
}
```

**Deal** uses the delivered price where available. **Check checkout** uses the item price when Irish shipping or charges are unknown. The bot alerts on in-stock listings and follows the watcher's existing stock assumption for priced Amazon listings. A listing alerts again after a later check puts it at or above the target or reports it as out of stock. Failed Discord posts are retried on subsequent checks. A failed storefront check preserves the existing alert history. The bot keeps its alert history per channel.

### Online status and slash commands

On the Pi, use the Gateway launcher to show the bot online and enable slash commands. Stop the previous `--watch-alerts` process first. The launcher starts the Rust watcher and handles Discord presence. It uses the same bot token and channel ID.

```sh
cargo build --release --locked
python3 -m venv .venv
.venv/bin/pip install -r requirements-gateway.txt
(set -a; . ./.env && .venv/bin/python discord_gateway.py)
```

If `python3 -m venv` reports that `ensurepip` is missing on Raspberry Pi OS, install the `python3-venv` package first. The launcher accepts watcher options such as `--interval 10` and `--pages 5`.

- `/status` shows the last scan time, check results, and alert thresholds.
- `/deals` shows the lowest qualifying price found for each target in the last scan, including listings already posted as alerts.
- `/current-best` and the **Current Best** panel compare the cheapest in-stock listing from all stores with the cheapest across Amazon Ireland, Germany, and the UK. The comparison covers RX 9070 XT, 8 GB, 16 GB, 32 GB, 64 GB, and any extra RAM sizes with active targets. It includes prices above alert thresholds and uses delivered prices where available. Item prices with unknown Irish fees are marked **check checkout**. Priced Amazon listings use the same stock rules as alerts.

The comparison lists failed Amazon checks. When a watch has no fresh Amazon result, a saved listing from a failed storefront can appear with its last-check time. Cached prices stay outside the all-store comparison and alert decisions.

The commands reply privately in the alerts channel. If Discord blocks command registration, check that the app is installed in your server with the `applications.commands` scope. [Discord application commands](https://docs.discord.com/developers/interactions/application-commands#authorizing-your-application)

The Gateway launcher also creates two embed messages in the alerts channel. **Current Best** lists in-stock prices and links. **Bot Status** shows the last scan time, check results, alert count, and targets. The bot edits the same messages after each scan, every 15 minutes by default. It remembers their IDs across restarts and replaces a deleted message after the next scan. Give the bot **Embed Links** in the alerts channel. [Discord permissions](https://docs.discord.com/developers/topics/permissions)
