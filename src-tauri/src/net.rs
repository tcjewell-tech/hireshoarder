//! All HTTP access goes through here: http(s) only, size-capped downloads.

use std::time::Duration;

use reqwest::Url;

pub const MAX_PAGE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: usize = 100 * 1024 * 1024;

pub struct Fetched {
    /// Final URL after redirects.
    pub url: Url,
    pub content_type: Option<String>,
    pub bytes: Vec<u8>,
}

pub fn build_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("HiResHoard/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
}

/// Parses what the user typed into an http(s) URL. A missing scheme means https.
pub fn parse_http_url(input: &str) -> Result<Url, String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("Enter a web address.".into());
    }
    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let url = Url::parse(&with_scheme).map_err(|_| format!("Not a valid web address: {input}"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(format!(
            "Only http and https addresses are supported: {input}"
        ));
    }
    Ok(url)
}

/// Downloads `url`, refusing anything larger than `max_bytes`.
pub async fn fetch(
    client: &reqwest::Client,
    url: Url,
    max_bytes: usize,
) -> Result<Fetched, String> {
    let too_large = || {
        format!(
            "Larger than the {} MB limit: {url}",
            max_bytes / (1024 * 1024)
        )
    };
    let mut response = client
        .get(url.clone())
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|err| format!("Could not load {url}: {}", describe(&err)))?;
    if response
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(too_large());
    }
    let final_url = response.url().clone();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_ascii_lowercase);

    // The declared length can be missing or wrong, so the cap is enforced while reading.
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| format!("Download of {url} was interrupted: {}", describe(&err)))?
    {
        if bytes.len() + chunk.len() > max_bytes {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Fetched {
        url: final_url,
        content_type,
        bytes,
    })
}

fn describe(err: &reqwest::Error) -> String {
    if let Some(status) = err.status() {
        format!("the site answered {status}")
    } else if err.is_timeout() {
        "the site took too long to answer".into()
    } else if err.is_connect() {
        "could not connect".into()
    } else {
        "network error".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_https_when_scheme_is_missing() {
        assert_eq!(
            parse_http_url(" example.com/a b ").unwrap().as_str(),
            "https://example.com/a%20b"
        );
        assert_eq!(
            parse_http_url("http://example.com").unwrap().as_str(),
            "http://example.com/"
        );
    }

    #[test]
    fn rejects_empty_and_non_http_input() {
        assert!(parse_http_url("   ").is_err());
        assert!(parse_http_url("file:///c:/secret.txt").is_err());
        assert!(parse_http_url("ftp://example.com/a.jpg").is_err());
        assert!(parse_http_url("mailto:someone").is_err());
        assert!(parse_http_url("https://").is_err());
    }
}
