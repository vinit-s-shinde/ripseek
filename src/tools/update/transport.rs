use std::io::Read;
use std::sync::Arc;
use std::time::Duration;
use ureq::http::{Response, Uri};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body};

const ASSET_HOSTS: &[&str] = &[
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

pub(super) struct Transport(Agent);

impl Transport {
    pub(super) fn new() -> Self {
        // Use rustls with its conventional TLS provider so cargo installation
        // still needs only the C toolchain already used for Tree-sitter.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let config = Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(90)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_per_read(Some(Duration::from_secs(15)))
            .user_agent(concat!("ripseek-update/", env!("CARGO_PKG_VERSION")))
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::PlatformVerifier)
                    .unversioned_rustls_crypto_provider(Arc::new(provider))
                    .build(),
            )
            .build();
        Self(config.into())
    }

    pub(super) fn metadata(&self, url: &str, max: usize, asset: bool) -> Result<Vec<u8>, String> {
        let response = self.get(url, asset)?;
        let mut bytes = Vec::new();
        response
            .into_body()
            .into_reader()
            .take(max as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "update metadata download was interrupted")?;
        if bytes.len() > max {
            return Err("update metadata exceeds the allowed size".into());
        }
        Ok(bytes)
    }

    pub(super) fn asset(&self, url: &str, size: u64) -> Result<Response<Body>, String> {
        let response = self.get(url, true)?;
        if let Some(length) = response.headers().get("content-length") {
            if length
                .to_str()
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                != Some(size)
            {
                return Err("GitHub binary size does not match the signed manifest".into());
            }
        }
        if let Some(kind) = response.headers().get("content-type") {
            let mime = kind
                .to_str()
                .unwrap_or_default()
                .split(';')
                .next()
                .unwrap_or_default()
                .trim();
            if !matches!(
                mime,
                "application/octet-stream"
                    | "application/x-msdownload"
                    | "application/x-executable"
                    | "application/x-mach-binary"
                    | "application/vnd.microsoft.portable-executable"
            ) {
                return Err("GitHub returned an unexpected binary content type".into());
            }
        }
        Ok(response)
    }

    fn get(&self, url: &str, asset: bool) -> Result<Response<Body>, String> {
        let mut uri = allowed_uri(
            url,
            if asset {
                &["github.com"]
            } else {
                &["api.github.com"]
            },
        )?;
        for attempt in 0..=2 {
            let mut request = self
                .0
                .get(uri.clone())
                .header("Accept-Encoding", "identity");
            if !asset {
                request = request.header("Accept", "application/vnd.github+json");
            }
            // Suppress underlying messages that may include signed redirect URLs
            // or credentials embedded in proxy configuration.
            let response = request.call().map_err(|_| {
                "could not download from GitHub; check connectivity, TLS certificates and proxy settings"
            })?;
            match response.status().as_u16() {
                200 => return Ok(response),
                301 | 302 | 303 | 307 | 308 if asset && attempt < 2 => {
                    let location = response
                        .headers()
                        .get("location")
                        .and_then(|h| h.to_str().ok())
                        .ok_or("GitHub returned an invalid download redirect")?;
                    uri = allowed_uri(location, ASSET_HOSTS)?;
                }
                429 => return Err("GitHub update rate limit reached; try again later".into()),
                403 if response
                    .headers()
                    .get("x-ratelimit-remaining")
                    .is_some_and(|h| h == "0") =>
                {
                    return Err("GitHub update rate limit reached; try again later".into());
                }
                404 if asset => {
                    return Err("required signed release asset is missing on GitHub".into())
                }
                300..=399 => {
                    return Err(
                        "GitHub update redirect was unexpected or exceeded the limit".into(),
                    )
                }
                status => return Err(format!("GitHub update request returned HTTP {status}")),
            }
        }
        unreachable!("the last request cannot redirect")
    }
}

fn allowed_uri(url: &str, hosts: &[&str]) -> Result<Uri, String> {
    let uri: Uri = url.parse().map_err(|_| "invalid GitHub update URL")?;
    // Compare the full authority to reject userinfo, non-default ports and
    // suffix tricks. Only GitHub's explicit HTTPS asset hosts are permitted.
    if uri.scheme_str() != Some("https")
        || !uri.authority().is_some_and(|a| hosts.contains(&a.as_str()))
    {
        return Err("update URL is outside the allowed GitHub HTTPS endpoints".into());
    }
    Ok(uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_official_https_authorities_can_receive_redirects() {
        assert!(allowed_uri(
            "https://release-assets.githubusercontent.com/a?token=test",
            ASSET_HOSTS
        )
        .is_ok());
        for url in [
            "http://release-assets.githubusercontent.com/a",
            "https://release-assets.githubusercontent.com.evil.invalid/a",
            "https://release-assets.githubusercontent.com:444/a",
            "https://user@release-assets.githubusercontent.com/a",
            "//release-assets.githubusercontent.com/a",
            "https://github.com/unrelated/a",
        ] {
            assert!(allowed_uri(url, ASSET_HOSTS).is_err(), "{url}");
        }
    }
}
