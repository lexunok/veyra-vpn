//! Public server metadata only. Never store credentials here.
#[cfg(test)]
mod simulation;

use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};

#[derive(Debug, Default, PartialEq, Eq, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub endpoint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub location: String,
}
fn valid_host(host: &str) -> bool {
    if host.parse::<IpAddr>().is_ok() {
        return true;
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    !host.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        && host.len() <= 253
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}
impl Profile {
    pub fn validate(&self) -> Result<Self, &'static str> {
        let endpoint = self.endpoint.trim();
        let location = self.location.trim();
        let valid = if endpoint.parse::<IpAddr>().is_ok() {
            true
        } else if let Ok(socket) = endpoint.parse::<SocketAddr>() {
            socket.port() != 0
        } else if let Some((host, port)) = endpoint.rsplit_once(':') {
            !host.contains(':')
                && valid_host(host)
                && port.bytes().all(|c| c.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|p| p != 0)
        } else {
            valid_host(endpoint)
        };
        if !valid {
            return Err("Укажите IP или домен без схемы. Порт от 1 до 65535 необязателен.");
        }
        if location.chars().count() > 80 || location.chars().any(char::is_control) {
            return Err("Локация должна быть одной строкой до 80 символов.");
        }
        Ok(Self {
            endpoint: endpoint.into(),
            location: location.into(),
        })
    }
    pub fn parse(raw: &str) -> Result<Self, &'static str> {
        toml::from_str::<Self>(raw)
            .map_err(|_| "Не удалось прочитать профиль TOML.")?
            .validate()
    }
    pub fn encode(&self) -> Result<String, &'static str> {
        toml::to_string(&self.validate()?).map_err(|_| "Не удалось подготовить профиль.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_location_required() {
        for value in [
            "vpn.example.org",
            "vpn.example.org:443",
            "192.0.2.1",
            "::1",
            "[2001:db8::1]:51820",
        ] {
            let p = Profile {
                endpoint: value.into(),
                ..Default::default()
            };
            assert_eq!(Profile::parse(&p.encode().unwrap()).unwrap(), p);
        }
    }
    #[test]
    fn arbitrary_location_roundtrips() {
        let p = Profile {
            endpoint: "host.example".into(),
            location: "Любой регион · 東京".into(),
        };
        assert_eq!(Profile::parse(&p.encode().unwrap()).unwrap(), p);
    }
    #[test]
    fn rejects_invalid_addresses() {
        for value in [
            "",
            "http://host",
            "bad name",
            "1.2.3.400",
            "host:0",
            "host:65536",
            "host:",
            "host..name",
            "user@host",
        ] {
            assert!(
                Profile {
                    endpoint: value.into(),
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
        }
    }
}
