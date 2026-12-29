//! What asking a provider over HTTP has in common, whichever it is.

use std::time::Duration;

use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::{Client, RequestBuilder};
use sandbox_core::device::Ms;
use sandbox_core::provider::ProviderError;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// How long a provider has for an answer that takes it no work.
pub const ANSWERS_WITHIN: Duration = Duration::from_secs(60);
/// A page has a hundred machines or more: more pages is an answer that never
/// ends.
pub const MOST_PAGES: usize = 100;

pub fn client() -> Client {
    tls::https()
        .connect_timeout(Duration::from_secs(15))
        .build()
        .expect("an HTTPS client of these settings")
}

/// An answer that was no success.
pub struct Refused {
    /// 0 where nothing answered, or not as it should.
    pub status: u16,
    pub retry_after: Option<Duration>,
    /// Null where something else on the way answered.
    pub body: Value,
    /// What to say where the provider said nothing.
    pub otherwise: String,
}

impl Refused {
    fn lost(otherwise: String) -> Self {
        Refused {
            status: 0,
            retry_after: None,
            body: Value::Null,
            otherwise,
        }
    }

    /// The provider's word in the field `field`; empty where it has none.
    pub fn text(&self, field: &str) -> &str {
        self.body[field].as_str().unwrap_or_default()
    }

    pub fn busy(&self, said: String) -> ProviderError {
        ProviderError::Busy {
            retry_after: self.retry_after,
            quoted: said != self.otherwise,
            said,
        }
    }
}

/// Sends what is asked of `who`, and answers the headers and body of a
/// success.
pub async fn sent(who: &str, asked: RequestBuilder) -> Result<(HeaderMap, Vec<u8>), Refused> {
    // An error's address holds the machine's id and never the key.
    let lost = |error: reqwest::Error| {
        Refused::lost(format!(
            "{who} could not be reached: {}",
            error.without_url()
        ))
    };
    let answered = asked.send().await.map_err(lost)?;
    let status = answered.status();
    let headers = answered.headers().clone();
    let body = answered.bytes().await.map_err(lost)?;
    if status.is_success() {
        return Ok((headers, body.to_vec()));
    }
    let after = headers.get(RETRY_AFTER);
    let after = after.and_then(|value| value.to_str().ok()?.parse().ok());
    Err(Refused {
        status: status.as_u16(),
        retry_after: after.map(Duration::from_secs),
        body: serde_json::from_slice(&body).unwrap_or_default(),
        otherwise: format!("{who} answered {status}"),
    })
}

pub async fn answer<T: DeserializeOwned>(who: &str, asked: RequestBuilder) -> Result<T, Refused> {
    let (_, body) = sent(who, asked).await?;
    read(who, &body)
}

pub fn read<T: DeserializeOwned>(who: &str, body: &[u8]) -> Result<T, Refused> {
    serde_json::from_slice(body).map_err(|error| {
        Refused::lost(format!(
            "{who} answered something else than it says it does: {error}"
        ))
    })
}

/// A time as a provider writes it, `2026-12-26T05:04:46.097Z`.
pub fn ms(time: Option<&str>) -> Option<Ms> {
    let time: jiff::Timestamp = time?.parse().ok()?;
    time.as_millisecond().try_into().ok()
}

/// `ms` as every provider reads a time.
pub fn time(ms: Ms) -> String {
    let time = i64::try_from(ms).ok();
    let time = time.and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok());
    time.unwrap_or_default().to_string()
}

/// Dollars in the millionths money is kept in.
pub fn micros(dollars: f64) -> u64 {
    (dollars * 1e6).round() as u64
}
