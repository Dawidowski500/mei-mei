use std::{thread, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    catalog::{Offer, RamTier},
    money,
};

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

    pub fn notify(
        &self,
        offer: &Offer,
        cents: u64,
        delivered: bool,
        target: Option<u64>,
    ) -> Result<()> {
        let endpoint = format!(
            "https://discord.com/api/v10/channels/{}/messages",
            self.channel_id
        );
        let auth = format!("Bot {}", self.token);
        let body = payload(offer, cents, delivered, target).to_string();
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
            403 => bail!(
                "Discord bot needs View Channel, Send Messages and Embed Links permissions (HTTP 403)"
            ),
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

fn payload(offer: &Offer, cents: u64, delivered: bool, target: Option<u64>) -> Value {
    let estimated = if offer.retailer.currency() == '£' {
        "≈"
    } else {
        ""
    };
    let price = format!("{estimated}{}", money('€', cents));
    let basis = if delivered {
        "delivered"
    } else {
        "check delivery at checkout"
    };
    let tier = offer
        .ram_gb
        .and_then(|gb| Some((gb, RamTier::from_title(&offer.title)?)));
    let (name, color) = match tier {
        Some((gb, RamTier::Good)) => (format!("🟢 {gb} GB Good RAM"), 0x2ECC71),
        Some((gb, RamTier::Mid)) => (format!("🟡 {gb} GB Mid RAM"), 0xF1C40F),
        None => ("🎮 RX 9070 XT".to_owned(), 0x3273D5),
    };
    let title: String = offer
        .title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(120)
        .collect();
    let mut description = format!("{title}\n**{}** · {basis}", offer.retailer.label());
    if let Some(target) = target.filter(|target| *target > cents) {
        description.push_str(&format!(
            "\n{} under your {} target",
            money('€', target - cents),
            money('€', target)
        ));
    }
    let mut buttons = Vec::new();
    // Discord rejects link buttons with longer URLs. The card title still links.
    if offer.url.len() <= 512 {
        buttons.push(json!({ "type": 2, "style": 5, "label": "Open listing", "url": &offer.url }));
    }
    // The Gateway launcher handles clicks on this button.
    buttons.push(json!({ "type": 2, "style": 4, "label": "Fake", "custom_id": "fake" }));
    json!({
        "embeds": [{
            "title": format!("{name} · {price}"),
            "url": &offer.url,
            "description": description,
            "color": color,
        }],
        "components": [{ "type": 1, "components": buttons }],
        "allowed_mentions": { "parse": [] },
    })
}

#[cfg(test)]
mod tests;
