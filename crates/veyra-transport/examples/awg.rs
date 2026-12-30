//! Lab supervisor. The test runner supplies isolated namespaces, routes and profiles.
use anyhow::{Context, Result};
use std::{path::Path, time::Duration};
use tokio::signal::unix::{SignalKind, signal};
use veyra_transport::AmneziaWg;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().context("missing backend directory")?;
    let name = args.next().context("missing interface")?;
    let profile = args.next().context("missing configuration")?;
    let mut term = signal(SignalKind::terminate())?;
    let mut device = AmneziaWg::start(Path::new(&dir), &name, Path::new(&profile)).await?;
    println!("READY {name}");
    let mut interval = tokio::time::interval(Duration::from_millis(200));
    let mut last = None;
    loop {
        tokio::select! {
            _ = term.recv() => return device.stop().await,
            status = device.wait() => return status,
            _ = interval.tick() => {
                let current = match device.handshakes().await {
                    Ok(stats) => stats,
                    Err(error) => {
                        device.stop().await?;
                        return Err(error);
                    }
                };
                if last.as_ref() != Some(&current) {
                    println!("PEERS {} {}", current.peers, current.established);
                    last = Some(current);
                }
            }
        }
    }
}
