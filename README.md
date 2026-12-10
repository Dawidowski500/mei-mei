# Mei Mei · RAM & GPU Watch

A Discord bot that watches Irish prices for **desktop DDR5 RAM** and the **Radeon RX 9070 XT**, and tells you when something drops below your target.

- **Price dashboard:** one message that stays up to date, with Amazon and other stores listed separately
- **Deal alerts:** a card in your channel when a price beats your target
- **Only decent RAM:** kits are rated Good or Mid for Ryzen, and slower ones are hidden
- **Fake button:** hide a bad listing so you don't see it again

## Quick start

You need Linux (including Raspberry Pi OS) or macOS, and [uv](https://docs.astral.sh/uv/), which installs the right Python and libraries for you.

### 1. Create the Discord bot

1. Create an application with a bot user and invite it to your server with the `bot` and `applications.commands` scopes. ([Discord guide](https://docs.discord.com/developers/quick-start/getting-started))
2. In your alerts channel, give it **View Channel**, **Send Messages** and **Embed Links**.
3. Turn on Developer Mode in Discord, then right-click the channel and choose **Copy Channel ID**. ([How to find IDs](https://support.discord.com/hc/en-us/articles/206346498-Where-can-I-find-my-User-Server-Message-ID))

### 2. Add your settings

Create a `.env` file in the project folder. It is ignored by Git, so keep your token there.

```sh
DISCORD_BOT_TOKEN=your-bot-token
DISCORD_CHANNEL_ID=your-channel-id
```

### 3. Run it

```sh
curl -LsSf https://astral.sh/uv/install.sh | sh   # skip if you already have uv
git clone https://github.com/Kappa56799/mei-mei.git
cd mei-mei
# create your .env file here
uv run --no-dev --env-file .env meimei
```

The bot scans straight away, then every 15 minutes. The dashboard appears after the first scan.

### Updating

Stop the bot, then:

```sh
git pull
uv run --no-dev --env-file .env meimei
```

## Running on a Raspberry Pi

To keep the bot running after you log out, and start it when the Pi boots, create `~/.config/systemd/user/meimei.service`. This assumes the project is in `~/mei-mei`.

```ini
[Unit]
Description=Mei Mei price bot

[Service]
WorkingDirectory=%h/mei-mei
EnvironmentFile=%h/mei-mei/.env
ExecStart=%h/.local/bin/uv run --locked --no-dev meimei
Restart=on-failure
RestartSec=30

[Install]
WantedBy=default.target
```

Then turn it on:

```sh
systemctl --user daemon-reload
systemctl --user enable --now meimei
sudo loginctl enable-linger "$USER"
```

| To | Run |
|---|---|
| See the log | `journalctl --user -u meimei -f` |
| Restart after updating | `systemctl --user restart meimei` |
| Stop it | `systemctl --user stop meimei` |

### Moving from another computer

Stop the bot there first, or you'll get every alert twice. To keep your price history, hidden listings and targets, run this on the old computer:

```sh
ssh pi@raspberrypi 'mkdir -p ~/.local/state ~/.config'
scp -r ~/.local/state/ram-gpu-watch pi@raspberrypi:.local/state/
scp -r ~/.config/ram-gpu-watch pi@raspberrypi:.config/   # only if you changed your targets
```

Replace `pi@raspberrypi` with your Pi's username and hostname.

## Using it in Discord

### Dashboard

The bot keeps one **Price Dashboard** message in your channel and edits it after each scan. It shows the cheapest in-stock listing in each group:

| Section | What's in it |
|---|---|
| 📦 Amazon | RAM from Amazon Ireland, Germany and the UK |
| 🏬 Other stores | RAM from every other store |
| 🎮 GPU | RX 9070 XT, Amazon next to other stores |

| Symbol | Meaning |
|---|---|
| 🟢 | Good RAM |
| 🟡 | Mid RAM |
| ✅ | Under your target |
| ≈ | Converted from pounds |

If an Amazon check fails, the dashboard says so, and may show an earlier price with the time it was seen.

### Alerts

When an in-stock listing is below your target, the bot posts a card with the price, the store and how far under target it is.

- **Open listing** takes you to the product.
- **Fake** hides that listing from alerts, `/deals` and the dashboard from the next scan. Press **Undo** on the same card to bring it back.

A listing alerts once. It can alert again after its price goes back up to the target or it goes out of stock.

### Commands

Replies are only visible to you, and the commands work in the alerts channel.

| Command | Shows |
|---|---|
| `/current-best` | The dashboard |
| `/deals` | The cheapest listing under each of your targets |
| `/status` | When the last scan ran, whether it worked, and your targets |

## RAM tiers

| Tier | Speed | CAS latency | Example |
|---|---|---|---|
| 🟢 Good | 6000 MT/s or faster | CL36 or lower | 6000 CL30 |
| 🟡 Mid | 5600 MT/s or faster | CL40 or lower | 5600 CL40 |

Everything else is hidden, **including listings whose title doesn't state both speed and CL**. Laptop (SO-DIMM) memory is always excluded. Sizes are for the whole kit, so 2×16 GB counts as 32 GB.

## Price targets

An alert fires when a price is **below** the target. The defaults are:

| Item | Target |
|---|---|
| RX 9070 XT | €850 |
| 16 GB RAM | €150 |
| 32 GB RAM | €300 |
| 64 GB RAM | €600 |

To change them, create `~/.config/ram-gpu-watch/alerts.json` (or under `$XDG_CONFIG_HOME` if you set it):

```json
{
  "gpu_under_eur": 850,
  "ram_under_eur": { "16": 150, "32": 300, "64": 600 }
}
```

- Use whole euros. Good and Mid RAM share the target for their size.
- Leave a RAM size out to turn off its alerts.
- Set `gpu_under_eur` to `null` to turn off GPU alerts.

## Stores and delivery

Where the delivery cost to Ireland is known, it's included in the price. Otherwise the alert says **check delivery at checkout**.

| Store | Delivery in price? | Details |
|---|---|---|
| Paradigit | Yes, €9.95 | [Shipping policy](https://www.paradigit.ie/customer-service/order-delivery/shipping-methods/) |
| MemoryC | Yes, as shown on the listing | [Irish catalog](https://www.memoryc.ie/computer-memory/ddr5/c-251?fc=IE) |
| Elara | Yes, €5.95 under €250 and free over (unknown at exactly €250) | [Delivery policy](https://www.elara.ie/delivery.aspx) |
| CeX Ireland (used) | Yes, €4.95 under €100 and free from €100 | [Delivery fees](https://ie.support.webuy.com/support/solutions/articles/80000944225-what-are-your-delivery-fees) |
| Amazon IE, DE, UK | No | [Amazon UK import charges](https://digprjsurvey.amazon.co.uk/csad/help/node/G8VRJ7Y8Z3T5WPV3) |
| Caseking | No | [Delivery costs](https://www.caseking.de/en/cp/shipping_costs/cp_000014.html) |
| Overclockers UK | No | [Delivery to Ireland](https://help.overclockers.co.uk/hc/en-gb/articles/25405437428125-Do-you-deliver-to-Ireland) |
| Scan UK | No | [Delivery to Europe](https://www.scan.co.uk/help/orders/delivery/delivery-europe) |

For stores marked **No**, enter your Irish address at checkout to confirm they deliver and to see shipping, VAT and any import charges.

UK prices are converted to euros with the latest [ECB reference rate](https://www.ecb.europa.eu/stats/policy_and_exchange_rates/euro_reference_exchange_rates/html/index.en.html), so treat them as estimates.

## Options

Add these to the end of the run command, for example `uv run --no-dev --env-file .env meimei --interval 10`.

| Option | Default | What it does |
|---|---|---|
| `--interval <minutes>` | 15 | Time between scans |
| `--pages <number>` | 3 | Most catalog pages to read per category at each store |

Scan UK always reads one page. Amazon runs fixed searches: one for the GPU and five for RAM (general, 8, 16, 32 and 64 GB).

To scan once, post any alerts and exit:

```sh
uv run --no-dev --env-file .env meimei --check
```

## Troubleshooting

| Message or problem | What to do |
|---|---|
| `Amazon search results unavailable` | Amazon probably blocked that request. It's retried on the next scan. If it keeps happening, the page layout may have changed. |
| `Partial refresh` | The first page loaded but a later one didn't. The results that did load are still used. |
| Slash commands don't appear | Check the bot was invited with the `applications.commands` scope. |
| No dashboard or alerts | Check the bot has **View Channel**, **Send Messages** and **Embed Links**. |
| Buttons don't respond | Make sure the bot is running. |

## Where data is saved

Price history, alert history and hidden listings are kept in `~/.local/state/ram-gpu-watch/` (or under `$XDG_STATE_HOME`). Alert history and hidden listings are separate for each channel.

## Development

| Path | What it does |
|---|---|
| `meimei/stores/` | Reads each store's pages |
| `meimei/fetch.py` | Downloads them |
| `meimei/alerts.py` | Runs a scan, ranks listings and decides what to alert on |
| `meimei/notify.py` | Posts alert cards |
| `meimei/bot.py`, `dashboard.py`, `buttons.py` | Commands, the dashboard and the Fake button |

```sh
uv run ruff format .
uv run ruff check .
uv run python -m unittest discover -s tests
```

GitHub Actions runs these checks on every pull request. It also formats the code and applies safe lint fixes, committing them to the PR branch, so pull before pushing more work. It fails any pull request that adds or changes a `.env` file, and warns when `.gitignore` changes. None of the checks need a bot token or contact live stores.
