//! Pin each SDK connection to one address. Never use ordinary DNS as evidence
//! that an address belongs to the user's tailnet.
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::SocketAddr;

use anyhow::Context as _;
use anyhow::Result;
use anyhow::ensure;
use reqwest::Client;
use reqwest::ClientBuilder;
use url::Host;
use url::Url;

pub(super) fn parse(input: &str) -> Result<Url> {
    ensure!(
        input.len() <= 2048
            && !input.contains(['\\', '@', '?', '#'])
            && !input.chars().any(|c| c.is_control() || c.is_whitespace()),
        "invalid server URL"
    );
    let url = Url::parse(input)?;
    let (scheme, rest) = input.split_once("://").context("missing scheme")?;
    let authority = rest.split('/').next().context("missing host")?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.port() != Some(0)
            && scheme.eq_ignore_ascii_case(url.scheme())
            && !authority.is_empty()
            && authority.is_ascii()
            && !authority.contains('%'),
        "invalid server URL"
    );
    let valid = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback() || matches!(ip.octets(), [100, 64..=127, _, _]),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(name)) => {
            let labels = name.strip_suffix(".ts.net").map_or_else(
                || !name.contains('.'),
                |prefix| prefix.split('.').count() == 2,
            );
            labels
                && name.split('.').all(|part| {
                    !part.is_empty()
                        && part.len() <= 63
                        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
        }
        None => false,
    };
    ensure!(valid, "expected localhost or a Tailscale peer");
    Ok(url)
}

fn loopback(url: &Url) -> Option<IpAddr> {
    match url.host()? {
        Host::Domain("localhost") => Some(Ipv4Addr::LOCALHOST.into()),
        Host::Ipv4(ip) if ip.is_loopback() => Some(ip.into()),
        Host::Ipv6(ip) if ip.is_loopback() => Some(ip.into()),
        Host::Domain(_) | Host::Ipv4(_) | Host::Ipv6(_) => None,
    }
}

pub(super) async fn client(url: &Url) -> Result<Client> {
    // reqwest's rustls-no-provider feature lets us use ring on all desktops.
    // A provider already installed by another component is left in place.
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _already_installed = rustls::crypto::ring::default_provider().install_default();
    }
    let http = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never());
    let host = url.host_str().context("missing host")?;
    let (http, ip) = if let Some(ip) = loopback(url) {
        (http, ip)
    } else {
        tailnet(http, host).await?
    };
    Ok(http.resolve(host, SocketAddr::new(ip, 0)).build()?)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
fn peer_ip(net: &tailnet_sync::Network, host: &str) -> Result<IpAddr> {
    let ip = host.parse::<IpAddr>().ok();
    let label = host.split_once('.').map_or(host, |(name, _)| name);
    let mut matching = net
        .peers
        .iter()
        .filter(|device| ip.map_or_else(|| device.name == label, |addr| device.ip == addr));
    let peer = matching.next().context("unknown Tailscale device")?;
    ensure!(matching.next().is_none(), "ambiguous Tailscale destination");
    Ok(peer.ip)
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
async fn tailnet(http: ClientBuilder, host: &str) -> Result<(ClientBuilder, IpAddr)> {
    let net = tokio::task::spawn_blocking(tailnet_sync::discover).await??;
    let ip = peer_ip(&net, host)?;
    // Only use a full DNS name (for TLS) when it resolves to the same peer.
    // The actual HTTP connection uses the pinned address, never a second lookup.
    if host.ends_with(".ts.net") {
        ensure!(
            tokio::net::lookup_host((host, 0))
                .await?
                .any(|addr| addr.ip() == ip),
            "MagicDNS name does not match peer"
        );
    }
    let http = http.local_address(net.me.ip);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let http = {
        let mut interfaces = if_addrs::get_if_addrs()?
            .into_iter()
            .filter(|i| i.ip() == net.me.ip);
        let interface = interfaces.next().context("missing Tailscale interface")?;
        ensure!(
            interfaces.all(|i| i.name == interface.name),
            "ambiguous Tailscale interface"
        );
        http.interface(&interface.name)
    };
    tokio::task::spawn_blocking(move || tailnet_sync::verify(&net, ip)).await??;
    Ok((http, ip))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
async fn tailnet(_: ClientBuilder, _: &str) -> Result<(ClientBuilder, IpAddr)> {
    anyhow::bail!("Tailscale unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_urls_are_explicit_and_do_not_carry_credentials() {
        for input in [
            "http://localhost:11434/v1/",
            "http://127.0.0.1:8080/api/v1",
            "https://[::1]/v1",
        ] {
            assert!(loopback(&parse(input).expect("local")).is_some());
        }
        for input in [
            "http://nas:8080/v1",
            "https://nas.example.ts.net/api/v1/",
            "http://100.64.1.2:8000/v1",
        ] {
            assert!(loopback(&parse(input).expect("needs verification")).is_none());
        }
        for input in [
            "localhost:8080",
            "http:///localhost",
            "http:other/path://localhost",
            "http://localhost:0",
            "http://127.0.0.1@test/v1",
            "http://user:pass@localhost",
            "http://localhost?foo",
            "https://localhost/#key",
            "ftp://localhost",
            "http://api.openai.com/v1",
            "http://localhost.invalid",
            "http://10.0.0.1/v1",
            "http://100.128.0.1/v1",
            "http://[::ffff:10.0.0.1]",
            "http://%6cocalhost",
            "http://localhost\\evil",
            "http://local\nhost",
        ] {
            assert!(parse(input).is_err(), "{input}");
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn only_unambiguous_eligible_peers_can_be_pinned() {
        let device = |name: &str, last: u8| tailnet_sync::Device {
            name: name.to_owned(),
            id: last.to_string(),
            ip: Ipv4Addr::new(100, 64, 1, last).into(),
            online: true,
        };
        let mut net = tailnet_sync::Network {
            me: device("self", 1),
            peers: vec![device("nas", 2)],
            tailnet: "test".into(),
        };
        for name in ["nas", "nas.example.ts.net", "100.64.1.2"] {
            assert_eq!(peer_ip(&net, name).expect("peer"), net.peers[0].ip);
        }
        for name in ["self", "other", "100.64.1.3"] {
            assert!(peer_ip(&net, name).is_err());
        }
        net.peers.push(device("nas", 3));
        assert!(peer_ip(&net, "nas").is_err());
    }
}
