//! For tests: a small HTTP proxy ([`TestHttpProxy`]) and a small SOCKS5 proxy
//! ([`TestSocksProxy`]), each on a port of its own on 127.0.0.1, which pass every connection
//! on and remember where it went; and a desktop portal's proxy resolver that answers per host
//! ([`TestPortal`]), to serve on a private bus.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use tokio::io::{copy_bidirectional, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use url::Url;

use crate::proxy_setting::ProxyAddress;

/// Where each connection went, in the order they came.
#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Vec<String>>>);

impl Seen {
    fn push(&self, what: String) {
        crate::lock(&self.0).push(what);
    }

    fn all(&self) -> Vec<String> {
        crate::lock(&self.0).clone()
    }
}

/// An HTTP proxy: `CONNECT host:port` opens a tunnel; any other request, in absolute form, is
/// passed to its host as it came, and the connection after it.
pub struct TestHttpProxy {
    address: SocketAddr,
    seen: Seen,
}

impl TestHttpProxy {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let seen = Seen::default();
        let seen_by_task = seen.clone();
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                tokio::spawn(serve_http(client, seen_by_task.clone()));
            }
        });
        Self { address, seen }
    }

    /// `http://127.0.0.1:<port>`.
    pub fn address(&self) -> ProxyAddress {
        ProxyAddress::parse(&format!("http://{}", self.address)).unwrap()
    }

    /// Each connection's first line: `CONNECT host:port`, or a request's method and URL.
    pub fn seen(&self) -> Vec<String> {
        self.seen.all()
    }
}

async fn serve_http(mut client: TcpStream, seen: Seen) {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    let end = loop {
        let Ok(n) = client.read(&mut buf).await else { return };
        if n == 0 {
            return;
        }
        head.extend_from_slice(&buf[..n]);
        if let Some(at) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let text = String::from_utf8_lossy(&head[..end]).into_owned();
    let mut words = text.lines().next().unwrap_or_default().split(' ');
    let (method, target) = (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
    if method == "CONNECT" {
        seen.push(format!("CONNECT {target}"));
        let Ok(mut upstream) = TcpStream::connect(target.as_str()).await else {
            let _ = client.write_all(b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n").await;
            return;
        };
        if client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await.is_err() || upstream.write_all(&head[end..]).await.is_err() {
            return;
        }
        let _ = copy_bidirectional(&mut client, &mut upstream).await;
    } else {
        seen.push(format!("{method} {target}"));
        let Ok(url) = Url::parse(&target) else { return };
        let (Some(host), Some(port)) = (url.host_str(), url.port_or_known_default()) else { return };
        let Ok(mut upstream) = TcpStream::connect((host, port)).await else { return };
        if upstream.write_all(&head).await.is_err() {
            return;
        }
        let _ = copy_bidirectional(&mut client, &mut upstream).await;
    }
}

/// A SOCKS5 proxy that asks for no login.
pub struct TestSocksProxy {
    address: SocketAddr,
    seen: Seen,
}

impl TestSocksProxy {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let seen = Seen::default();
        let seen_by_task = seen.clone();
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                tokio::spawn(serve_socks(client, seen_by_task.clone()));
            }
        });
        Self { address, seen }
    }

    /// `socks5://127.0.0.1:<port>`.
    pub fn address(&self) -> ProxyAddress {
        ProxyAddress::parse(&format!("socks5://{}", self.address)).unwrap()
    }

    /// Where each connection asked to go: `host:port`, the host as the client gave it.
    pub fn seen(&self) -> Vec<String> {
        self.seen.all()
    }
}

async fn serve_socks(mut client: TcpStream, seen: Seen) -> std::io::Result<()> {
    let mut greeting = [0u8; 2];
    client.read_exact(&mut greeting).await?;
    let mut methods = vec![0u8; usize::from(greeting[1])];
    client.read_exact(&mut methods).await?;
    client.write_all(&[5, 0]).await?;
    let mut request = [0u8; 4];
    client.read_exact(&mut request).await?;
    let host = match request[3] {
        1 => {
            let mut octets = [0u8; 4];
            client.read_exact(&mut octets).await?;
            Ipv4Addr::from(octets).to_string()
        }
        3 => {
            let mut length = [0u8; 1];
            client.read_exact(&mut length).await?;
            let mut name = vec![0u8; usize::from(length[0])];
            client.read_exact(&mut name).await?;
            String::from_utf8_lossy(&name).into_owned()
        }
        4 => {
            let mut octets = [0u8; 16];
            client.read_exact(&mut octets).await?;
            format!("[{}]", Ipv6Addr::from(octets))
        }
        _ => return Ok(()),
    };
    let mut port = [0u8; 2];
    client.read_exact(&mut port).await?;
    let target = format!("{host}:{}", u16::from_be_bytes(port));
    seen.push(target.clone());
    let Ok(mut upstream) = TcpStream::connect(target.as_str()).await else {
        client.write_all(&[5, 5, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(());
    };
    client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    copy_bidirectional(&mut client, &mut upstream).await?;
    Ok(())
}

/// The desktop portal's proxy resolver, answering each URL it is asked about with the list
/// given for it, and `direct://` for any other; it remembers every URL it was asked about.
/// Served at `/org/freedesktop/portal/desktop` under `org.freedesktop.portal.Desktop`
/// ([`serve`](Self::serve)).
#[derive(Clone, Default)]
pub struct TestPortal {
    answers: HashMap<String, Vec<String>>,
    asked: Seen,
    /// Held: no answer goes out until it is opened.
    gate: Option<Arc<watch::Sender<bool>>>,
}

impl TestPortal {
    /// Answers `uri` (`scheme://host:port/`) with `list`.
    pub fn answering(mut self, uri: &str, list: &[&str]) -> Self {
        self.answers.insert(uri.to_owned(), list.iter().map(|entry| (*entry).to_owned()).collect());
        self
    }

    /// Answers nothing until [`open`](Self::open): what it is asked meanwhile waits.
    pub fn held(mut self) -> Self {
        self.gate = Some(Arc::new(watch::Sender::new(false)));
        self
    }

    /// Answers what waits, and everything after.
    pub fn open(&self) {
        if let Some(gate) = &self.gate {
            gate.send_replace(true);
        }
    }

    /// Every URL it was asked about, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.all()
    }

    /// Serves it on the bus at `address`; the connection serves it while it is kept.
    pub async fn serve(&self, address: &str) -> zbus::Connection {
        zbus::connection::Builder::address(address)
            .unwrap()
            .name("org.freedesktop.portal.Desktop")
            .unwrap()
            .serve_at("/org/freedesktop/portal/desktop", self.clone())
            .unwrap()
            .build()
            .await
            .unwrap()
    }
}

#[zbus::interface(name = "org.freedesktop.portal.ProxyResolver")]
impl TestPortal {
    async fn lookup(&self, uri: &str) -> Vec<String> {
        self.asked.push(uri.to_owned());
        if let Some(gate) = &self.gate {
            // The sender is kept by `self`, so the wait ends only at an opening.
            let _ = gate.subscribe().wait_for(|open| *open).await;
        }
        self.answers.get(uri).cloned().unwrap_or_else(|| vec!["direct://".to_owned()])
    }
}
