//! Strict subset of AWG quick profiles. Never execute hooks or log field values.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::BTreeSet,
    net::{Ipv4Addr, SocketAddrV4},
};

pub const MAX: usize = 16384;
pub const MARK: &str = "51826";

// Deliberately neither Debug nor Serialize: config contains the device private key.
pub struct Config {
    pub endpoint: SocketAddrV4,
    pub address: Ipv4Addr,
    pub dns: Ipv4Addr,
    pub mtu: u16,
    pub engine: String,
}
fn address(value: &str) -> Result<Ipv4Addr> {
    let addr: Ipv4Addr = value.parse().context("Нужен IPv4-адрес")?;
    ensure!(
        !addr.is_unspecified()
            && !addr.is_loopback()
            && !addr.is_multicast()
            && !addr.is_broadcast(),
        "Недопустимый IPv4-адрес"
    );
    Ok(addr)
}
pub fn parse(input: &str) -> Result<Config> {
    ensure!(
        input.len() <= MAX && !input.contains('\0'),
        "Недопустимый размер или формат файла"
    );
    let mut keys = BTreeSet::new();
    let (mut local, mut dns, mut endpoint) = (None, None, None);
    let mut mtu = 1280;
    let mut output = String::new();
    let mut section = 0;
    for raw in input.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.eq_ignore_ascii_case("[Interface]") && section == 0 {
            section = 1;
            output.push_str(&format!("[Interface]\nFwMark = {MARK}\n"));
            continue;
        }
        if line.eq_ignore_ascii_case("[Peer]") && section == 1 {
            section = 2;
            output.push_str("[Peer]\n");
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .context("Нужен один раздел Interface и один Peer")?;
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        ensure!(
            !value.is_empty()
                && value.is_ascii()
                && !value.bytes().any(|b| b.is_ascii_control())
                && keys.insert(key.clone()),
            "Пустое или повторное поле профиля"
        );
        match (section, key.as_str()) {
            (1, "address") => {
                let (ip, prefix) = value.split_once('/').unwrap_or((value, "32"));
                ensure!(
                    prefix.parse::<u8>().is_ok_and(|n| n <= 32),
                    "Неверная маска адреса"
                );
                local = Some(address(ip)?);
                continue;
            }
            (1, "dns") => {
                dns = Some(address(value)?);
                continue;
            }
            (1, "mtu") => {
                mtu = value.parse().context("Неверный MTU")?;
                ensure!(
                    (1100..=1420).contains(&mtu),
                    "MTU должен быть от 1100 до 1420"
                );
                continue;
            }
            (2, "endpoint") => {
                let peer: SocketAddrV4 =
                    value.parse().context("Для VPN нужен IPv4 и порт сервера")?;
                address(&peer.ip().to_string())?;
                ensure!(peer.port() != 0, "Не указан порт сервера");
                endpoint = Some(peer)
            }
            (2, "allowedips") => ensure!(
                value == "0.0.0.0/0",
                "Требуется полный туннель IPv4 (0.0.0.0/0)"
            ),
            (1, "privatekey") | (2, "publickey" | "presharedkey") => {
                ensure!(
                    STANDARD
                        .decode(value)
                        .is_ok_and(|v| v.len() == 32 && v.iter().any(|&b| b != 0)),
                    "Неверный ключ профиля"
                )
            }
            (
                1,
                "jc"
                | "jmin"
                | "jmax"
                | "s1"
                | "s2"
                | "s3"
                | "s4"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "i1"
                | "i2"
                | "i3"
                | "i4"
                | "i5"
                | "randomtrailers"
                | "headerprotectionkey"
                | "contentpaddingaddition",
            )
            | (2, "persistentkeepalive" | "advancedsecurity") => {}
            _ => bail!("Профиль содержит неподдерживаемое поле или команду"),
        }
        output.push_str(line);
        output.push('\n');
    }
    ensure!(
        keys.contains("privatekey") && keys.contains("publickey") && keys.contains("allowedips"),
        "Отсутствуют ключи или AllowedIPs"
    );
    if !keys.contains("persistentkeepalive") {
        output.push_str("PersistentKeepalive = 25\n");
    }
    Ok(Config {
        endpoint: endpoint.context("Не указан Endpoint")?,
        address: local.context("Не указан Address")?,
        dns: dns.context("Не указан DNS")?,
        mtu,
        engine: output,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> String {
        let key = STANDARD.encode([1u8; 32]);
        format!(
            "[Interface]\nPrivateKey = {key}\nDNS = 10.77.0.1\nAddress=10.77.0.2/24\nRandomTrailers=on\n[Peer]\nPublicKey={key}\nEndpoint=192.0.2.1:51820\nAllowedIPs=0.0.0.0/0\n"
        )
    }
    #[test]
    fn separates_os_configuration() {
        let p = parse(&sample()).unwrap();
        assert_eq!(p.address.to_string(), "10.77.0.2");
        assert!(!p.engine.contains("DNS"));
        assert!(p.engine.contains("FwMark = 51826"));
    }
    #[test]
    fn reject_unsafe_or_ambiguous_profiles() {
        for extra in [
            "PostUp=echo test",
            "[Peer]",
            "Endpoint=192.0.2.2:53",
            "Table=main",
            "FwMark=1",
        ] {
            assert!(parse(&(sample() + extra)).is_err());
        }
        for bad in ["0.0.0.0/1", "::/0"] {
            assert!(parse(&sample().replace("0.0.0.0/0", bad)).is_err());
        }
        assert!(parse(&sample().replace("DNS", "PreUp")).is_err());
    }
}
