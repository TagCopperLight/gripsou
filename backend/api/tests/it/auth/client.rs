use axum::http::HeaderMap;
use gripsou_api::auth::client::{Client, device_name};
use std::net::SocketAddr;

#[test]
fn client_ip_takes_the_hop_the_nearest_proxy_wrote() {
    let peer: SocketAddr = "10.0.0.9:443".parse().unwrap();
    let mut h = HeaderMap::new();
    assert_eq!(Client::new(&h, peer).ip, "10.0.0.9");
    h.insert("x-real-ip", "6.6.6.6".parse().unwrap());
    assert_eq!(Client::new(&h, peer).ip, "10.0.0.9");
    h.insert("x-forwarded-for", "6.6.6.6, 203.0.113.7".parse().unwrap());
    assert_eq!(Client::new(&h, peer).ip, "203.0.113.7");
}

#[test]
fn parses_common_user_agents() {
    let chrome_mac = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
        (KHTML, like Gecko) Chrome/120.0 Safari/537.36";
    assert_eq!(device_name(chrome_mac), "Chrome on macOS");

    let ff_linux = "Mozilla/5.0 (X11; Linux x86_64; rv:121.0) Gecko/20100101 Firefox/121.0";
    assert_eq!(device_name(ff_linux), "Firefox on Linux");

    let edge_win = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
        (KHTML, like Gecko) Chrome/120.0 Safari/537.36 Edg/120.0";
    assert_eq!(device_name(edge_win), "Edge on Windows");

    let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";
    assert_eq!(device_name(iphone), "Safari on iOS");
    let ipad = "Mozilla/5.0 (iPad; CPU OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";
    assert_eq!(device_name(ipad), "Safari on iOS");
    assert_eq!(device_name("weird"), "Unknown browser on Unknown OS");
}
