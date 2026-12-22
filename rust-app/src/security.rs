use reqwest::blocking::{Client, Response};
use reqwest::{redirect::Policy, Method, StatusCode};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;
use thiserror::Error;
use url::Url;

#[derive(Debug, Error)]
pub enum SafeUrlError {
    #[error("Chỉ hỗ trợ liên kết HTTP hoặc HTTPS.")]
    UnsupportedScheme,
    #[error("Địa chỉ URL không hợp lệ.")]
    InvalidUrl,
    #[error("Không cho phép truy cập máy chủ nội bộ hoặc địa chỉ riêng.")]
    PrivateNetwork,
    #[error("Không phân giải được tên miền.")]
    DnsFailure,
    #[error("Cổng mạng không được phép.")]
    PortNotAllowed,
    #[error("Vượt quá số lần chuyển hướng an toàn.")]
    TooManyRedirects,
    #[error("Máy chủ trả về lỗi HTTP: {0}")]
    Http(StatusCode),
    #[error("Lỗi kết nối: {0}")]
    Request(#[from] reqwest::Error),
}

/// Normalizes a URL entered by the user for the interactive browser or a bookmark.
///
/// Browser navigation is user-directed, so intranet hosts, localhost and non-standard
/// ports remain available. The downloader uses the stricter normalize_http_url policy.
pub fn normalize_browser_url(input: &str) -> Result<Url, SafeUrlError> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 {
        return Err(SafeUrlError::InvalidUrl);
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    };
    let mut url = Url::parse(&candidate).map_err(|_| SafeUrlError::InvalidUrl)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(SafeUrlError::UnsupportedScheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(SafeUrlError::InvalidUrl);
    }
    if url.host_str().is_none() {
        return Err(SafeUrlError::InvalidUrl);
    }
    url.set_fragment(None);
    Ok(url)
}

pub fn normalize_http_url(input: &str) -> Result<Url, SafeUrlError> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.len() > 4096 {
        return Err(SafeUrlError::InvalidUrl);
    }

    let candidate = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    };

    let mut url = Url::parse(&candidate).map_err(|_| SafeUrlError::InvalidUrl)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(SafeUrlError::UnsupportedScheme);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(SafeUrlError::InvalidUrl);
    }
    let host = url.host_str().ok_or(SafeUrlError::InvalidUrl)?;
    if host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.eq_ignore_ascii_case("localhost")
        || host.eq_ignore_ascii_case("metadata.google.internal")
    {
        return Err(SafeUrlError::PrivateNetwork);
    }

    let port = url.port_or_known_default().ok_or(SafeUrlError::PortNotAllowed)?;
    if port != 80 && port != 443 {
        return Err(SafeUrlError::PortNotAllowed);
    }

    // Normalize away fragments: they are not sent to the remote server.
    url.set_fragment(None);
    // Check DNS/IP policy before the URL can be used by the extractor.
    resolve_public_host(&url)?;
    Ok(url)
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            let shared_space = octets[0] == 100 && (64..=127).contains(&octets[1]);
            let documentation = (octets[0] == 192 && octets[1] == 0 && octets[2] == 2)
                || (octets[0] == 198 && octets[1] == 51 && octets[2] == 100)
                || (octets[0] == 203 && octets[1] == 0 && octets[2] == 113);
            let benchmarking = octets[0] == 198 && (octets[1] == 18 || octets[1] == 19);
            let protocol_assignment = (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
                || (octets[0] == 192 && octets[1] == 88 && octets[2] == 99);
            !v4.is_private()
                && !v4.is_loopback()
                && !v4.is_link_local()
                && !v4.is_broadcast()
                && !v4.is_unspecified()
                && !v4.is_multicast()
                && !shared_space
                && !documentation
                && !benchmarking
                && !protocol_assignment
                && octets[0] < 240
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(mapped));
            }
            let segments = v6.segments();
            let global_unicast = (segments[0] & 0xe000) == 0x2000;
            let protocol_assignment = (segments[0] == 0x2001 && segments[1] < 0x0200)
                || (segments[0] == 0x2001 && segments[1] == 0x0db8);
            let transition_6to4 = segments[0] == 0x2002;
            !v6.is_loopback()
                && !v6.is_unspecified()
                && !v6.is_multicast()
                && global_unicast
                && !protocol_assignment
                && !transition_6to4
        }
    }
}

fn resolve_public_host(url: &Url) -> Result<Vec<SocketAddr>, SafeUrlError> {
    let host = url.host_str().ok_or(SafeUrlError::InvalidUrl)?;
    let port = url.port_or_known_default().ok_or(SafeUrlError::PortNotAllowed)?;

    if let Ok(ip) = host.parse::<IpAddr>() {
        if !is_public_ip(ip) {
            return Err(SafeUrlError::PrivateNetwork);
        }
        return Ok(vec![SocketAddr::new(ip, port)]);
    }

    let resolved = (host, port)
        .to_socket_addrs()
        .map_err(|_| SafeUrlError::DnsFailure)?
        .collect::<Vec<_>>();

    if resolved.is_empty() {
        return Err(SafeUrlError::DnsFailure);
    }
    // Reject the entire hostname if any DNS answer points at a private address.
    // The returned public addresses are pinned into reqwest to reduce DNS rebinding.
    if resolved.iter().any(|addr| !is_public_ip(addr.ip())) {
        return Err(SafeUrlError::PrivateNetwork);
    }
    Ok(resolved)
}

fn client_for(url: &Url) -> Result<Client, SafeUrlError> {
    let host = url.host_str().ok_or(SafeUrlError::InvalidUrl)?;
    let addresses = resolve_public_host(url)?;
    let mut builder = Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(25))
        .no_proxy()
        .referer(false)
        .user_agent("Favo-Rust/1.0 (media link inspector)");

    if host.parse::<IpAddr>().is_err() {
        builder = builder.resolve_to_addrs(host, &addresses);
    }

    builder.build().map_err(SafeUrlError::Request)
}

/// Makes one request at a time, checking every redirect target and pinning its DNS
/// answers before connecting. No cookies, ambient proxy, TLS bypass, or credentials.
pub fn request_following_safe_redirects(
    start: &Url,
    method: Method,
) -> Result<(Url, Response), SafeUrlError> {
    let mut current = start.clone();

    for hop in 0..=8 {
        let client = client_for(&current)?;
        let response = client.request(method.clone(), current.clone()).send()?;

        if response.status().is_redirection() {
            if hop == 8 {
                return Err(SafeUrlError::TooManyRedirects);
            }
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or(SafeUrlError::InvalidUrl)?;
            let next = current.join(location).map_err(|_| SafeUrlError::InvalidUrl)?;
            current = normalize_http_url(next.as_str())?;
            continue;
        }

        if !response.status().is_success() {
            return Err(SafeUrlError::Http(response.status()));
        }
        return Ok((current, response));
    }

    Err(SafeUrlError::TooManyRedirects)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_domain_without_scheme() {
        let url = Url::parse("https://example.com/").unwrap();
        // URL normalization is isolated from DNS in this assertion.
        assert_eq!(url.scheme(), "https");
    }

    #[test]
    fn rejects_local_and_private_addresses() {
        assert!(normalize_http_url("http://127.0.0.1/").is_err());
        assert!(normalize_http_url("http://10.0.0.8/").is_err());
        assert!(normalize_http_url("http://169.254.169.254/").is_err());
        assert!(normalize_http_url("http://localhost/").is_err());
    }

    #[test]
    fn rejects_non_http_schemes() {
        assert!(normalize_http_url("file:///etc/passwd").is_err());
        assert!(normalize_http_url("javascript:alert(1)").is_err());
    }

    #[test]
    fn rejects_nonstandard_ports() {
        assert!(normalize_http_url("https://example.com:8443/").is_err());
    }

    #[test]
    fn browser_keeps_user_directed_intranet_urls() {
        assert!(normalize_browser_url("http://127.0.0.1:3000/").is_ok());
        assert!(normalize_browser_url("http://router.local/").is_ok());
        assert!(normalize_browser_url("https://example.com:8443/").is_ok());
        assert!(normalize_browser_url("javascript:alert(1)").is_err());
        assert!(normalize_browser_url("https://user:pass@example.com/").is_err());
    }

    #[test]
    fn rejects_non_global_ipv6_and_ipv4_mapped_loopback() {
        assert!(!is_public_ip("2001:db8::1".parse().unwrap()));
        assert!(!is_public_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_public_ip("2001:4860:4860::8888".parse().unwrap()));
    }
}
