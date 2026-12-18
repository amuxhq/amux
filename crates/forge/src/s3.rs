//! S3-compatible object storage backend (Hetzner Object Storage) with AWS SigV4
//! signing, zstd compression, bounded concurrency, and generous timeouts.

use std::collections::HashSet;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use aws_lc_rs::hmac;
use bytes::Bytes;
use reqwest::{Method, StatusCode, Url};
use sha2::{Digest as _, Sha256};
use tokio::sync::Semaphore;

use crate::cas::LocalCas;
use crate::digest::{DigestKey, EMPTY_SHA256, hex_lower};

const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const ZSTD_LEVEL: i32 = 3;
const MAX_RETRIES: usize = 8;

/// Configuration for connecting to an S3-compatible bucket.
#[derive(Clone, Debug)]
pub struct S3Config {
    /// Base endpoint URL, e.g. `https://fsn1.your-objectstorage.com`.
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
    /// Optional key prefix (without leading/trailing slash).
    pub prefix: String,
    /// Per-request HTTP timeout (default generous, e.g. 300s).
    pub timeout: Duration,
    /// Maximum concurrent HTTP requests.
    pub max_concurrency: usize,
}

/// Pipelined async S3 client for content-addressed `cas/<sha256>` and `ac/<sha256>` objects.
pub struct S3Store {
    client: reqwest::Client,
    base_url: Url,
    bucket: String,
    region: String,
    access_key: String,
    secret_key: String,
    prefix: String,
    sem: Arc<Semaphore>,
    /// Keys already confirmed present in S3 during this process lifetime
    /// (via `HEAD 200`, `GET 200`, or `PUT 2xx`) to avoid redundant `HEAD` storms.
    known_present: RwLock<HashSet<String>>,
}

impl S3Store {
    pub fn new(config: S3Config) -> Result<Arc<Self>> {
        let endpoint = config.endpoint.trim_end_matches('/');
        let base_url = Url::parse(endpoint)
            .with_context(|| format!("invalid S3 endpoint URL: {}", config.endpoint))?;
        let client = tls::https()
            .connect_timeout(Duration::from_secs(15))
            .timeout(config.timeout)
            .pool_max_idle_per_host(config.max_concurrency.max(16))
            .build()
            .context("building S3 HTTPS client")?;
        Ok(Arc::new(Self {
            client,
            base_url,
            bucket: config.bucket,
            region: config.region,
            access_key: config.access_key,
            secret_key: config.secret_key,
            prefix: config.prefix.trim_matches('/').to_owned(),
            sem: Arc::new(Semaphore::new(config.max_concurrency.max(1))),
            known_present: RwLock::new(HashSet::new()),
        }))
    }

    pub fn cas_key(&self, hash: &str) -> String {
        self.key("cas", hash)
    }

    pub fn ac_key(&self, hash: &str) -> String {
        self.key("ac", hash)
    }

    fn key(&self, kind: &str, hash: &str) -> String {
        if self.prefix.is_empty() {
            format!("{kind}/{hash}")
        } else {
            format!("{}/{kind}/{hash}", self.prefix)
        }
    }

    fn object_url(&self, key: &str) -> (Url, String) {
        let mut url = self.base_url.clone();
        let path = format!("/{}/{}", self.bucket, key.trim_start_matches('/'));
        url.set_path(&path);
        (url, path)
    }

    fn is_known_present(&self, key: &str) -> bool {
        self.known_present
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(key)
    }

    fn mark_present(&self, key: &str) {
        self.known_present
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.to_owned());
    }

    /// Checks whether `key` exists in S3 (`HEAD`), memoizing positive hits.
    pub async fn exists(&self, key: &str) -> Result<bool> {
        if self.is_known_present(key) {
            return Ok(true);
        }
        let _permit = self.sem.acquire().await.expect("s3 semaphore");
        let resp = self
            .send_with_retry(Method::HEAD, key, Bytes::new())
            .await?;
        match resp.status() {
            StatusCode::OK => {
                self.mark_present(key);
                Ok(true)
            }
            StatusCode::NOT_FOUND => Ok(false),
            status => bail!("S3 HEAD {key} failed with HTTP {status}"),
        }
    }

    /// Downloads and zstd-decompresses an object, returning `None` on 404.
    pub async fn get_bytes(&self, key: &str) -> Result<Option<Bytes>> {
        let _permit = self.sem.acquire().await.expect("s3 semaphore");
        let resp = self.send_with_retry(Method::GET, key, Bytes::new()).await?;
        match resp.status() {
            StatusCode::OK => {
                let raw = resp
                    .bytes()
                    .await
                    .with_context(|| format!("reading S3 body {key}"))?;
                let decoded = decompress_if_zstd(raw).await?;
                self.mark_present(key);
                Ok(Some(decoded))
            }
            StatusCode::NOT_FOUND => Ok(None),
            status => bail!("S3 GET {key} failed with HTTP {status}"),
        }
    }

    /// Compresses `data` with zstd and uploads it to `key` (`PUT`). Returns compressed byte count.
    pub async fn put_bytes(&self, key: &str, data: Bytes) -> Result<usize> {
        let compressed = compress_zstd(data).await?;
        let compressed_len = compressed.len();
        let _permit = self.sem.acquire().await.expect("s3 semaphore");
        let resp = self.send_with_retry(Method::PUT, key, compressed).await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            bail!("S3 PUT {key} failed with HTTP {status}: {body}");
        }
        self.mark_present(key);
        Ok(compressed_len)
    }

    /// Fetches a CAS blob from S3 into `local_cas`, verifying its SHA-256 digest.
    pub async fn fetch_cas_blob(
        &self,
        digest: &DigestKey,
        local_cas: &Arc<LocalCas>,
    ) -> Result<bool> {
        if digest.is_empty() || local_cas.contains(digest) {
            return Ok(true);
        }
        let key = self.cas_key(&digest.hash);
        let Some(bytes) = self.get_bytes(&key).await? else {
            return Ok(false);
        };
        let cas = Arc::clone(local_cas);
        let d = digest.clone();
        tokio::task::spawn_blocking(move || cas.put_bytes_verified(&d, &bytes))
            .await
            .context("joining CAS write task")?
            .with_context(|| format!("verifying S3 blob {digest}"))?;
        Ok(true)
    }

    /// Uploads a CAS blob from `local_cas` to S3 (zstd-compressed). Returns compressed byte count.
    pub async fn upload_cas_blob(
        &self,
        digest: &DigestKey,
        local_cas: &Arc<LocalCas>,
    ) -> Result<usize> {
        if digest.is_empty() {
            return Ok(0);
        }
        let cas = Arc::clone(local_cas);
        let d = digest.clone();
        let bytes = tokio::task::spawn_blocking(move || cas.get_bytes(&d))
            .await
            .context("joining CAS read task")??
            .ok_or_else(|| anyhow::anyhow!("blob {digest} missing from local CAS"))?;
        self.put_bytes(&self.cas_key(&digest.hash), bytes).await
    }

    async fn send_with_retry(
        &self,
        method: Method,
        key: &str,
        body: Bytes,
    ) -> Result<reqwest::Response> {
        let (url, canonical_uri) = self.object_url(key);
        let payload_hash = if body.is_empty() {
            EMPTY_SHA256.to_owned()
        } else {
            hex_lower(&Sha256::digest(&body))
        };
        let host_header = host_header(&url);

        let mut attempt = 0usize;
        loop {
            let now = jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::UTC);
            let amz_date = now.strftime("%Y%m%dT%H%M%SZ").to_string();
            let date_stamp = now.strftime("%Y%m%d").to_string();
            let auth = sigv4_authorization(
                method.as_str(),
                &canonical_uri,
                &host_header,
                &payload_hash,
                &amz_date,
                &date_stamp,
                &self.region,
                &self.access_key,
                &self.secret_key,
            );

            let mut req = self
                .client
                .request(method.clone(), url.clone())
                .header("host", &host_header)
                .header("x-amz-date", &amz_date)
                .header("x-amz-content-sha256", &payload_hash)
                .header("authorization", auth);
            if method == Method::PUT {
                req = req
                    .header("content-type", "application/octet-stream")
                    .body(body.clone());
            }

            match req.send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if (status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS)
                        && attempt < MAX_RETRIES
                    {
                        attempt += 1;
                        let delay_ms = (200u64 << attempt.min(5)).min(4_000);
                        let delay = Duration::from_millis(delay_ms);
                        tracing::warn!(
                            "S3 {method} {key} got HTTP {status}; retrying in {delay:?}"
                        );
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Ok(resp);
                }
                Err(err) if attempt < MAX_RETRIES => {
                    attempt += 1;
                    let delay_ms = (200u64 << attempt.min(5)).min(4_000);
                    let delay = Duration::from_millis(delay_ms);
                    tracing::warn!(
                        "S3 {method} {key} network error ({err}); retrying in {delay:?}"
                    );
                    tokio::time::sleep(delay).await;
                }
                Err(err) => {
                    return Err(err).with_context(|| format!("S3 {method} {key}"));
                }
            }
        }
    }
}

fn host_header(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
fn sigv4_authorization(
    method: &str,
    canonical_uri: &str,
    host: &str,
    payload_hash: &str,
    amz_date: &str,
    date_stamp: &str,
    region: &str,
    access_key: &str,
    secret_key: &str,
) -> String {
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";
    let canonical_headers =
        format!("host:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n");
    let canonical_request = format!(
        "{method}\n{canonical_uri}\n\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let canonical_hash = hex_lower(&Sha256::digest(canonical_request.as_bytes()));
    let scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let string_to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{canonical_hash}");

    let k_date = hmac_sha256(
        format!("AWS4{secret_key}").as_bytes(),
        date_stamp.as_bytes(),
    );
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex_lower(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    )
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let signing_key = hmac::Key::new(hmac::HMAC_SHA256, key);
    hmac::sign(&signing_key, data).as_ref().to_vec()
}

async fn compress_zstd(data: Bytes) -> Result<Bytes> {
    tokio::task::spawn_blocking(move || {
        let out = zstd::bulk::compress(&data, ZSTD_LEVEL).context("zstd compress")?;
        Ok(Bytes::from(out))
    })
    .await
    .context("joining zstd compress task")?
}

async fn decompress_if_zstd(data: Bytes) -> Result<Bytes> {
    if data.len() >= 4 && data[..4] == ZSTD_MAGIC {
        tokio::task::spawn_blocking(move || {
            let out = zstd::stream::decode_all(data.as_ref()).context("zstd decompress")?;
            Ok(Bytes::from(out))
        })
        .await
        .context("joining zstd decompress task")?
    } else {
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigv4_produces_deterministic_signature() {
        let auth = sigv4_authorization(
            "GET",
            "/my-bucket/cas/abc",
            "fsn1.your-objectstorage.com",
            EMPTY_SHA256,
            "20261218T120000Z",
            "20261218",
            "fsn1",
            "AKIAEXAMPLE",
            "SECRETEXAMPLE",
        );
        assert!(auth.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAEXAMPLE/20261218/fsn1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="
        ));
        let sig = auth.rsplit("Signature=").next().unwrap();
        assert_eq!(sig.len(), 64);
    }

    #[tokio::test]
    async fn zstd_round_trip() {
        let orig = Bytes::from_static(b"hello forge zstd round trip payload!");
        let comp = compress_zstd(orig.clone()).await.unwrap();
        assert_eq!(&comp[..4], &ZSTD_MAGIC);
        let decomp = decompress_if_zstd(comp).await.unwrap();
        assert_eq!(decomp, orig);
    }
}
