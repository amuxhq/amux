//! Fetches the pictures of people's accounts from where they are kept.

use std::time::Duration;

/// Larger than any service serves one at.
const MOST: usize = 8 << 20;

/// What is at this address, asked for again, less and less often, until it
/// is here: the device may be offline as the app starts.
pub async fn fetch(url: &str) -> Vec<u8> {
    let mut wait = Duration::from_secs(30);
    loop {
        if let Some(bytes) = once(url).await {
            return bytes;
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(Duration::from_secs(60 * 60));
    }
}

async fn once(url: &str) -> Option<Vec<u8>> {
    let client = tls::https().https_only(true);
    let client = client.timeout(Duration::from_secs(30)).build().ok()?;
    let answer = client.get(url).send().await.ok()?;
    let mut answer = answer.error_for_status().ok()?;
    let mut bytes = Vec::new();
    while let Some(more) = answer.chunk().await.ok()? {
        if bytes.len() + more.len() > MOST {
            return None;
        }
        bytes.extend_from_slice(&more);
    }
    Some(bytes)
}
