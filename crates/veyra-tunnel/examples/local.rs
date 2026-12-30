//! One isolated link per process. Only the test runner provisions keys and routes.
use anyhow::{Context, Result, ensure};
use quinn::{
    Endpoint,
    crypto::rustls::{QuicClientConfig, QuicServerConfig},
};
use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    server::WebPkiClientVerifier,
};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tun_rs::DeviceBuilder;
use veyra_tunnel::{MTU, Route, relay};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let role = args.next().context("missing role")?;
    let id: u8 = args.next().context("missing link number")?.parse()?;
    ensure!(
        (1..=3).contains(&id) && matches!(role.as_str(), "client" | "server"),
        "invalid lab link"
    );
    let server = role == "server";
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from_pem_file("ca.pem")?)?;
    let chain = vec![CertificateDer::from_pem_file(format!("{role}.pem"))?];
    let key = PrivateKeyDer::from_pem_file(format!("{role}.key"))?;
    let base = (id - 1) * 4;
    let addr = SocketAddr::from(([192, 0, 2, base + 1], 4433));
    let endpoint;
    #[expect(
        deprecated,
        reason = "QUIC lab only: use Quinn’s ring backend until the alternative provider is available"
    )]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let connection = if server {
        let verifier =
            WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                .build()?;
        let tls = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_client_cert_verifier(verifier)
            .with_single_cert(chain, key)?;
        let config = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
        endpoint = Endpoint::server(config, addr)?;
        println!("LISTEN {addr}");
        loop {
            let incoming = endpoint.accept().await.context("listener closed")?;
            match incoming.await {
                Ok(c) => break c,
                Err(e) => eprintln!("REJECT {e}"),
            }
        }
    } else {
        let tls = rustls::ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_root_certificates(roots)
            .with_client_auth_cert(chain, key)?;
        let config = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls)?));
        endpoint = Endpoint::client(SocketAddr::from(([192, 0, 2, base + 2], 0)))?;
        endpoint.connect_with(config, addr, "server.test")?.await?
    };
    // Wait for TLS client authentication to finish on both sides before creating TUN.
    if server {
        let mut stream = connection.open_uni().await?;
        stream.write_all(b"ready").await?;
        stream.finish()?;
    } else {
        let mut ready =
            tokio::time::timeout(Duration::from_secs(5), connection.accept_uni()).await??;
        ensure!(
            ready.read_to_end(5).await? == b"ready",
            "invalid server acknowledgement"
        );
    }
    let outbound = Route {
        source: Ipv4Addr::new(10, 77, id, 2),
        destination: Ipv4Addr::new(198, 51, 100, 2),
    };
    let local = if server {
        Ipv4Addr::new(10, 77, id, 1)
    } else {
        outbound.source
    };
    let device = DeviceBuilder::new()
        .name(format!("vt{id}"))
        .mtu(MTU)
        .ipv4(local, 30, None)
        .enable(true)
        .build_async()?;
    println!("UP {local}");
    relay(
        device,
        connection,
        if server { outbound.reverse() } else { outbound },
    )
    .await
}
