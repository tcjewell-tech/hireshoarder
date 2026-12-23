//! All HTTP access goes through here: http(s) only, size-capped downloads,
//! and no reaching into this PC or the local network on behalf of a public web page (ADR-009).

use std::error::Error as StdError;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use reqwest::Url;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::redirect::Policy;

pub const MAX_PAGE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: usize = 100 * 1024 * 1024;
/// Upper bound on pre-allocation from an untrusted `Content-Length` header.
const MAX_PREALLOC_BYTES: usize = 4 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;

pub struct Fetched {
    /// Final URL after redirects.
    pub url: Url,
    /// Whether the server that answered sits on this PC or the local network, judged by the
    /// address the connection was actually made to (not by a lookup done beforehand).
    pub from_local_network: bool,
    pub content_type: Option<String>,
    pub bytes: Vec<u8>,
}

/// Two HTTP clients with different reach.
pub struct Http {
    /// For addresses the user typed that are local (a NAS, a dev server), and what those pages link to.
    open: reqwest::Client,
    /// For everything that starts on the public internet. It cannot connect to a local address:
    /// not directly, not after a redirect, and not through a host name that resolves to one.
    public_only: reqwest::Client,
}

#[derive(Debug)]
struct BlockedLocalHost;

impl fmt::Display for BlockedLocalHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("host is not on the public internet")
    }
}

impl StdError for BlockedLocalHost {}

fn is_blocked_local(mut err: &(dyn StdError + 'static)) -> bool {
    loop {
        if err.is::<BlockedLocalHost>() {
            return true;
        }
        let Some(next) = err.source() else {
            return false;
        };
        err = next;
    }
}

/// DNS for the public-only client: local addresses are removed from every answer.
/// The connection uses exactly the addresses returned here, so the check cannot be
/// sidestepped by a DNS answer that changes between "check" and "connect".
struct PublicOnlyResolver;

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let lookup = move || (host.as_str(), 0).to_socket_addrs().map(Vec::from_iter);
            let found: Vec<SocketAddr> = tauri::async_runtime::spawn_blocking(lookup).await??;
            let public: Vec<SocketAddr> = found
                .into_iter()
                .filter(|addr| !is_private_ip(addr.ip()))
                .collect();
            if public.is_empty() {
                return Err(BlockedLocalHost.into());
            }
            Ok(Box::new(public.into_iter()) as Addrs)
        })
    }
}

impl Http {
    pub fn new() -> reqwest::Result<Self> {
        let base = || {
            reqwest::Client::builder()
                .user_agent(concat!("HiResHoarder/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(15))
                .read_timeout(Duration::from_secs(30))
                // A proxy would do the DNS lookup instead of the resolver above, so proxies are not used.
                .no_proxy()
        };
        Ok(Self {
            open: base().redirect(Policy::limited(MAX_REDIRECTS)).build()?,
            public_only: base()
                .dns_resolver(Arc::new(PublicOnlyResolver))
                // The resolver is not asked about IP literals, so those are checked on every hop here.
                .redirect(Policy::custom(|attempt| {
                    if attempt.previous().len() >= MAX_REDIRECTS {
                        attempt.error("too many redirects")
                    } else if is_local_literal(attempt.url()) {
                        attempt.error("redirect to a local address")
                    } else {
                        attempt.follow()
                    }
                }))
                .build()?,
        })
    }

    /// Downloads `url`, refusing anything larger than `max_bytes`.
    /// With `allow_private` false the public-only client is used.
    pub async fn fetch(
        &self,
        url: Url,
        max_bytes: usize,
        allow_private: bool,
    ) -> Result<Fetched, String> {
        self.fetch_with_limit(url, |_| max_bytes, allow_private)
            .await
    }

    /// Downloads a user-entered page or direct image URL: uses `MAX_IMAGE_BYTES` when the server
    /// reports an `image/*` content type and `MAX_PAGE_BYTES` otherwise.
    pub async fn fetch_page(&self, url: Url, allow_private: bool) -> Result<Fetched, String> {
        self.fetch_with_limit(
            url,
            |content_type| {
                if content_type.is_some_and(|kind| kind.starts_with("image/")) {
                    MAX_IMAGE_BYTES
                } else {
                    MAX_PAGE_BYTES
                }
            },
            allow_private,
        )
        .await
    }

    async fn fetch_with_limit(
        &self,
        url: Url,
        limit_for_type: impl FnOnce(Option<&str>) -> usize,
        allow_private: bool,
    ) -> Result<Fetched, String> {
        // Reject obvious local literals immediately without a network call; hostnames that
        // resolve to local addresses are enforced (with no redundant DNS lookup) by
        // `PublicOnlyResolver` below.
        if !allow_private && is_local_literal(&url) {
            return Err(format!(
                "Blocked: {url} points at this PC or the local network."
            ));
        }
        let client = if allow_private {
            &self.open
        } else {
            &self.public_only
        };
        let mut response = client
            .get(url.clone())
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|err| {
                if !allow_private && is_blocked_local(&err) {
                    format!("Blocked: {url} points at this PC or the local network.")
                } else {
                    format!("Could not load {url}: {}", describe(&err))
                }
            })?;
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_ascii_lowercase);
        let max_bytes = limit_for_type(content_type.as_deref());
        let too_large = || {
            format!(
                "Larger than the {} MB limit: {url}",
                max_bytes / (1024 * 1024)
            )
        };
        let declared_len = response.content_length();
        if declared_len.is_some_and(|len| len > max_bytes as u64) {
            return Err(too_large());
        }
        let final_url = response.url().clone();
        let from_local_network = response
            .remote_addr()
            .is_some_and(|addr| is_private_ip(addr.ip()));

        // The declared length can be missing or wrong, so the cap is enforced while reading.
        let initial_cap = declared_len.map_or(0, |len| (len as usize).min(MAX_PREALLOC_BYTES));
        let mut bytes = Vec::with_capacity(initial_cap);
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
            from_local_network,
            content_type,
            bytes,
        })
    }
}

fn is_private_v4(v4: Ipv4Addr) -> bool {
    let [a, b, ..] = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_multicast()
        || a == 0 // "this network", 0.0.0.0/8
        || (a == 100 && (b & 0xc0) == 64) // carrier-grade NAT, 100.64.0.0/10
}

/// Loopback, private-range, link-local and similar addresses that are not on the public internet.
/// IPv6 forms that carry an IPv4 address inside are judged by that IPv4 address.
pub fn is_private_ip(ip: IpAddr) -> bool {
    let v6 = match ip {
        IpAddr::V4(v4) => return is_private_v4(v4),
        IpAddr::V6(v6) => v6,
    };
    let seg = v6.segments();
    let embedded_v4 = |high: u16, low: u16| {
        let [a, b] = high.to_be_bytes();
        let [c, d] = low.to_be_bytes();
        Ipv4Addr::new(a, b, c, d)
    };
    // ::a.b.c.d and ::ffff:a.b.c.d (this also covers ::1 and ::, which map to 0.0.0.x)
    if seg[..5] == [0; 5] && (seg[5] == 0 || seg[5] == 0xffff) {
        return is_private_v4(embedded_v4(seg[6], seg[7]));
    }
    // NAT64, 64:ff9b::/96
    if seg[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return is_private_v4(embedded_v4(seg[6], seg[7]));
    }
    // 6to4, 2002::/16
    if seg[0] == 0x2002 {
        return is_private_v4(embedded_v4(seg[1], seg[2]));
    }
    (seg[0] & 0xfe00) == 0xfc00 // unique local, fc00::/7
        || (seg[0] & 0xffc0) == 0xfe80 // link-local, fe80::/10
        || (seg[0] & 0xffc0) == 0xfec0 // old site-local, fec0::/10
        || (seg[0] & 0xff00) == 0xff00 // multicast, ff00::/8
}

/// True when the host is plainly local without asking DNS: an IP literal in a private range, or localhost.
pub fn is_local_literal(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return true;
    };
    let host = host
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    match host.parse::<IpAddr>() {
        Ok(ip) => is_private_ip(ip),
        Err(_) => host == "localhost" || host.ends_with(".localhost"),
    }
}

fn all_private_addrs(addrs: impl IntoIterator<Item = SocketAddr>) -> bool {
    let mut saw_any = false;
    for addr in addrs {
        saw_any = true;
        if !is_private_ip(addr.ip()) {
            return false;
        }
    }
    saw_any
}

/// True when the host is, or resolves solely to, this PC or the local network.
/// Used to decide which client a request gets. A failed lookup or mixed public+private DNS answer
/// returns "no", which is the strict choice: the request then goes through the public-only client.
pub async fn is_private(url: &Url) -> bool {
    if is_local_literal(url) {
        return true;
    }
    let Some(host) = url.host_str().map(str::to_owned) else {
        return true;
    };
    let port = url.port_or_known_default().unwrap_or(443);
    // The lookup blocks, so it runs off the async threads.
    tauri::async_runtime::spawn_blocking(move || {
        (host.as_str(), port)
            .to_socket_addrs()
            .map(all_private_addrs)
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false)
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

fn describe(err: &reqwest::Error) -> String {
    if let Some(status) = err.status() {
        format!("the site answered {status}")
    } else if err.is_timeout() {
        "the site took too long to answer".into()
    } else if err.is_redirect() {
        "the site redirected somewhere it should not".into()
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

    #[test]
    fn recognises_private_addresses() {
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "0.1.2.3",
            "100.64.0.1",
            "224.0.0.1",
            "::1",
            "::",
            "fd00::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "::ffff:192.168.0.1",
            "::127.0.0.1",
            "64:ff9b::a00:1",
            "2002:c0a8:101::1",
        ] {
            assert!(is_private_ip(private.parse().unwrap()), "{private}");
        }
        for public in [
            "8.8.8.8",
            "172.32.0.1",
            "100.128.0.1",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            "2002:808:808::1",
        ] {
            assert!(!is_private_ip(public.parse().unwrap()), "{public}");
        }
    }

    #[test]
    fn recognises_local_hosts_without_dns() {
        let local = |url: &str| is_local_literal(&Url::parse(url).unwrap());
        assert!(local("http://localhost:3000/a.png"));
        assert!(local("http://app.LOCALHOST./a.png"));
        assert!(local("http://192.168.1.1/reboot"));
        assert!(local("http://[::1]/a.png"));
        assert!(local("http://2130706433/a.png")); // 127.0.0.1 written as one number
        assert!(!local("https://example.com/a.png"));
        assert!(!local("https://localhost.example.com/a.png"));
    }

    #[test]
    fn public_only_resolver_drops_local_answers() {
        let resolve = |host: &str| {
            let name: Name = host.parse().unwrap();
            tauri::async_runtime::block_on(PublicOnlyResolver.resolve(name)).map(Vec::from_iter)
        };
        // "localhost" resolves, but only to loopback addresses, so nothing is left.
        let err = resolve("localhost").unwrap_err();
        assert!(is_blocked_local(err.as_ref()));

        // Local literals are blocked directly without touching the network.
        let blocked = tauri::async_runtime::block_on(async {
            let http = Http::new().unwrap();
            let local = parse_http_url("http://127.0.0.1:9/a.png").unwrap();
            http.fetch(local, MAX_IMAGE_BYTES, false).await
        });
        assert!(blocked.is_err_and(|err| err.starts_with("Blocked:")));
    }

    #[test]
    fn all_private_addrs_requires_non_empty_and_all_private() {
        let local = SocketAddr::from(([127, 0, 0, 1], 80));
        let lan = SocketAddr::from(([192, 168, 1, 10], 80));
        let public = SocketAddr::from(([8, 8, 8, 8], 80));

        assert!(!all_private_addrs([]));
        assert!(all_private_addrs([local]));
        assert!(all_private_addrs([local, lan]));
        // Mixed public + private DNS answers must stay on the public-only client.
        assert!(!all_private_addrs([public, local]));
        assert!(!all_private_addrs([public]));
    }

    #[test]
    fn fetch_page_raises_limit_for_images_and_keeps_page_cap_for_html() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let resp = match path {
                    "/big.html" => format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        MAX_PAGE_BYTES + 1
                    ),
                    "/big.png" => format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        MAX_IMAGE_BYTES + 1
                    ),
                    _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .into(),
                };
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let http = Http::new().unwrap();
        let (html_err, img_err) = tauri::async_runtime::block_on(async {
            let html = http
                .fetch_page(
                    parse_http_url(&format!("http://{addr}/big.html")).unwrap(),
                    true,
                )
                .await
                .err()
                .unwrap();
            let img = http
                .fetch_page(
                    parse_http_url(&format!("http://{addr}/big.png")).unwrap(),
                    true,
                )
                .await
                .err()
                .unwrap();
            (html, img)
        });
        server.join().unwrap();

        assert!(html_err.contains("10 MB limit"), "{html_err}");
        assert!(img_err.contains("100 MB limit"), "{img_err}");
    }
}
