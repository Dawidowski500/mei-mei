use std::{thread, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{catalog::Offer, money};

pub struct Bot {
    channel_id: u64,
    token: String,
    agent: ureq::Agent,
}

impl Bot {
    pub fn from_env() -> Result<Self> {
        let token = std::env::var("DISCORD_BOT_TOKEN")
            .context("set DISCORD_BOT_TOKEN to your Discord application's bot token")?;
        ensure!(
            !token.is_empty()
                && token
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte)),
            "DISCORD_BOT_TOKEN contains invalid characters"
        );
        let channel = std::env::var("DISCORD_CHANNEL_ID")
            .context("set DISCORD_CHANNEL_ID to the alert channel's ID")?;
        ensure!(
            channel.bytes().all(|byte| byte.is_ascii_digit()),
            "DISCORD_CHANNEL_ID must be a numeric channel ID"
        );
        let channel_id = channel
            .parse::<u64>()
            .context("invalid DISCORD_CHANNEL_ID")?;
        ensure!(channel_id > 0, "DISCORD_CHANNEL_ID must be positive");
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(
                "DiscordBot (https://github.com/discord/discord-api-docs, ram-gpu-watch/0.1)",
            )
            .build()
            .into();
        Ok(Self {
            channel_id,
            token,
            agent,
        })
    }

    pub fn channel_id(&self) -> u64 {
        self.channel_id
    }

    pub fn notify(&self, offer: &Offer, cents: u64, delivered: bool) -> Result<()> {
        self.post(payload(offer, cents, delivered))
    }

    pub fn notify_stock(&self, offer: &Offer, cents: u64) -> Result<()> {
        self.post(stock_payload(offer, cents))
    }

    fn post(&self, body: Value) -> Result<()> {
        let endpoint = format!(
            "https://discord.com/api/v10/channels/{}/messages",
            self.channel_id
        );
        let auth = format!("Bot {}", self.token);
        let body = body.to_string();
        let post = || {
            self.agent
                .post(&endpoint)
                .header("Authorization", &auth)
                .header("Content-Type", "application/json")
                .send(&body)
                .map_err(|_| anyhow::anyhow!("could not reach the Discord API"))
        };
        let mut response = post()?;
        if response.status().as_u16() == 429 {
            let wait = retry_delay(response.body_mut().read_to_string().ok().as_deref()).context(
                "Discord rate limit reached. Remaining alerts will retry on the next check",
            )?;
            thread::sleep(wait);
            response = post()?;
        }
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        match status.as_u16() {
            401 => bail!("Discord rejected the bot token (HTTP 401)"),
            403 => bail!("Discord bot needs View Channel and Send Messages permissions (HTTP 403)"),
            404 => {
                bail!("Discord alert channel was not found or the bot cannot view it (HTTP 404)")
            }
            429 => {
                bail!("Discord rate limit reached. Remaining alerts will retry on the next check")
            }
            _ => bail!(
                "Discord create-message request failed (HTTP {})",
                status.as_u16()
            ),
        }
    }
}

fn retry_delay(body: Option<&str>) -> Option<Duration> {
    #[derive(Deserialize)]
    struct RateLimit {
        retry_after: f64,
    }
    let rate_limit: RateLimit = serde_json::from_str(body?).ok()?;
    (0.0..=15.0)
        .contains(&rate_limit.retry_after)
        .then(|| Duration::from_secs_f64(rate_limit.retry_after))
}

fn payload(offer: &Offer, cents: u64, delivered: bool) -> Value {
    alert_payload(offer, cents, delivered, false)
}

fn stock_payload(offer: &Offer, cents: u64) -> Value {
    alert_payload(offer, cents, false, true)
}

fn alert_payload(offer: &Offer, cents: u64, delivered: bool, stock_alert: bool) -> Value {
    let estimated = if offer.retailer.currency() == '£' {
        "≈"
    } else {
        ""
    };
    let price = format!("{estimated}{}", money('€', cents));
    let (kind, basis) = if stock_alert {
        ("In stock", "item price")
    } else if delivered {
        ("Deal", "delivered")
    } else {
        ("Check checkout", "item price")
    };
    let title: String = offer
        .title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(400)
        .collect();
    let url = offer.url.replace('<', "%3C").replace('>', "%3E");
    json!({
        "content": format!("**{kind} · {} · {price} {basis}**\n{title}\n<{url}>", offer.retailer.label()),
        "allowed_mentions": { "parse": [] },
        "flags": 4,
    })
}

#[cfg(test)]
mod tests {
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
}
