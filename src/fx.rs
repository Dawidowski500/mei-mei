use std::{fs, io::Write, path::Path, sync::LazyLock, time::Duration};

use anyhow::{Context, Result, ensure};
use regex::Regex;
use tempfile::NamedTempFile;

const ECB_DAILY: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
const SCALE: u128 = 1_000_000;

#[derive(Debug)]
pub struct Rate {
    pub date: String,
    pounds_per_euro: u64,
}

impl Rate {
    pub fn to_eur(&self, pence: u64) -> Option<u64> {
        let divisor = u128::from(self.pounds_per_euro);
        // Multiply before dividing and round to the nearest euro cent.
        u64::try_from((u128::from(pence) * SCALE + divisor / 2) / divisor).ok()
    }
}

pub fn load(path: &Path) -> Option<Rate> {
    parse(&fs::read_to_string(path).ok()?).ok()
}

pub fn fetch() -> Result<(Rate, String)> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .user_agent("ram-gpu-watch/0.1")
        .build()
        .into();
    let xml = agent
        .get(ECB_DAILY)
        .call()
        .context("fetching ECB exchange rate")?
        .body_mut()
        .read_to_string()
        .context("reading ECB exchange rate")?;
    let rate = parse(&xml)?;
    Ok((rate, xml))
}

pub fn save(path: &Path, xml: &str) -> Result<()> {
    let dir = path
        .parent()
        .context("missing exchange rate cache directory")?;
    fs::create_dir_all(dir)?;
    let mut file = NamedTempFile::new_in(dir)?;
    file.write_all(xml.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub(super) fn parse(xml: &str) -> Result<Rate> {
    static DATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<Cube\s+time\s*=\s*["'](\d{4}-\d{2}-\d{2})["']"#).unwrap());
    static GBP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<Cube\b[^>]*\bcurrency\s*=\s*["']GBP["'][^>]*>"#).unwrap());
    static RATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\brate\s*=\s*["'](\d{1,2})\.(\d{1,6})["']"#).unwrap());
    let date = DATE.captures(xml).context("ECB rate date missing")?[1].to_owned();
    let gbp = GBP.find(xml).context("ECB GBP rate missing")?;
    let value = RATE
        .captures(gbp.as_str())
        .context("invalid ECB GBP rate")?;
    let fraction = &value[2];
    let pounds_per_euro = value[1].parse::<u64>()? * SCALE as u64
        + fraction.parse::<u64>()? * 10_u64.pow(6 - fraction.len() as u32);
    ensure!(pounds_per_euro > 0, "ECB GBP rate must be positive");
    Ok(Rate {
        date,
        pounds_per_euro,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_ecb_quote_in_the_correct_direction_and_rounds() {
        let xml = r#"<Cube><Cube time='2026-12-09'><Cube currency='USD' rate='1.125'/><Cube currency='GBP' rate='0.8'/></Cube></Cube>"#;
        let rate = parse(xml).unwrap();
        assert_eq!(rate.date, "2026-12-09");
        assert_eq!(rate.to_eur(10000), Some(12500));
        assert_eq!(rate.to_eur(9999), Some(12499));
        assert_eq!(rate.to_eur(2), Some(3));
        assert!(parse(&xml.replace("0.8", "0.00000")).is_err());
    }
}
