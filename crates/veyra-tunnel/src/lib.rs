//! Point-to-point IPv4 relay for the isolated Linux lab.
use anyhow::{Result, ensure};
use quinn::Connection;
use std::net::Ipv4Addr;
use tun_rs::AsyncDevice;

// Leave room for QUIC headers even on the minimum 1200-byte UDP payload.
pub const MTU: u16 = 1100;

#[derive(Clone, Copy, Debug)]
pub struct Route {
    pub source: Ipv4Addr,
    pub destination: Ipv4Addr,
}

impl Route {
    pub fn reverse(self) -> Self {
        Self {
            source: self.destination,
            destination: self.source,
        }
    }

    // Only the two hosts for this authenticated link may exchange packets.
    // The local kernel remains responsible for IP checksum verification.
    fn accepts(self, packet: &[u8]) -> bool {
        if !(20..=usize::from(MTU)).contains(&packet.len()) || packet[0] >> 4 != 4 {
            return false;
        }
        let header = usize::from(packet[0] & 15) * 4;
        (20..=packet.len()).contains(&header)
            && usize::from(u16::from_be_bytes([packet[2], packet[3]])) == packet.len()
            && packet[12..16] == self.source.octets()
            && packet[16..20] == self.destination.octets()
    }
}

/// Each TUN read corresponds to exactly one encrypted QUIC datagram.
/// Stop on transport or device loss. Neither direction falls back to a host route.
pub async fn relay(device: AsyncDevice, connection: Connection, outbound: Route) -> Result<()> {
    ensure!(
        connection
            .max_datagram_size()
            .is_some_and(|n| n >= usize::from(MTU)),
        "insufficient datagram size"
    );
    let mut buffer = [0; MTU as usize + 1];
    loop {
        tokio::select! {
            result = device.recv(&mut buffer) => {
                let n = result?;
                ensure!(n != 0, "TUN closed");
                if outbound.accepts(&buffer[..n]) {
                    connection.send_datagram(buffer[..n].to_vec().into())?;
                }
            }
            result = connection.read_datagram() => {
                let packet = result?;
                if outbound.reverse().accepts(&packet) {
                    ensure!(device.send(&packet).await? == packet.len(), "short TUN write");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROUTE: Route = Route {
        source: Ipv4Addr::new(10, 77, 1, 2),
        destination: Ipv4Addr::new(198, 51, 100, 2),
    };
    fn packet(len: usize) -> Vec<u8> {
        let mut p = vec![0; len];
        p[0] = 0x45;
        p[2..4].copy_from_slice(&(len as u16).to_be_bytes());
        p[12..16].copy_from_slice(&ROUTE.source.octets());
        p[16..20].copy_from_slice(&ROUTE.destination.octets());
        p
    }
    #[test]
    fn only_assigned_pair_in_expected_direction() {
        let mut p = packet(84);
        assert!(ROUTE.accepts(&p));
        assert!(!ROUTE.reverse().accepts(&p));
        p[14] = 2;
        assert!(!ROUTE.accepts(&p));
        p[14] = 1;
        p[19] = 3;
        assert!(!ROUTE.accepts(&p));
    }
    #[test]
    fn enforce_mtu_and_declared_length() {
        let p = packet(MTU.into());
        assert!(ROUTE.accepts(&p));
        for n in 0..p.len() {
            assert!(!ROUTE.accepts(&p[..n]));
        }
        assert!(!ROUTE.accepts(&packet(MTU as usize + 1)));
    }
    #[test]
    fn reject_other_versions_and_bad_header_lengths() {
        let mut p = packet(28);
        for first in [0x60, 0x44, 0x48] {
            p[0] = first;
            assert!(!ROUTE.accepts(&p));
        }
        p[0] = 0x46;
        assert!(ROUTE.accepts(&p));
    }
}
