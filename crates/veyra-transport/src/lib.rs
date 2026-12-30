//! Linux userspace AmneziaWG adapter. Network addresses and routes belong to the caller.
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    time::{sleep, timeout},
};

fn validate_name(name: &str) -> Result<()> {
    ensure!(
        (1..=15).contains(&name.len())
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'),
        "invalid interface name"
    );
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Handshakes {
    pub peers: usize,
    /// Number of peers with a nonzero timestamp, not a live connectivity check.
    pub established: usize,
}
fn parse_handshakes(raw: &str) -> Result<Handshakes> {
    let mut stats = Handshakes {
        peers: 0,
        established: 0,
    };
    for line in raw.lines() {
        let (key, ts) = line.split_once('\t').context("invalid handshake record")?;
        ensure!(!key.is_empty(), "missing public key");
        stats.peers += 1;
        stats.established += usize::from(ts.parse::<u64>()? != 0);
    }
    Ok(stats)
}

pub struct AmneziaWg {
    engine: Child,
    tool: PathBuf,
    name: String,
    socket_id: Option<(u64, u64)>,
}

impl AmneziaWg {
    /// Use a private, pre-provisioned awg setconf file, never an awg-quick script.
    pub async fn start(bin_dir: &Path, name: &str, config: &Path) -> Result<Self> {
        validate_name(name)?;
        let file = fs::File::open(config).context("open private AWG profile")?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.mode() & 0o077 == 0,
            "AWG profile must be private"
        );
        let socket = Path::new("/var/run/amneziawg").join(format!("{name}.sock"));
        ensure!(!socket.try_exists()?, "AWG socket already exists");
        let child = Command::new(bin_dir.join("amneziawg-go"))
            .args(["-f", name])
            .env("WG_PROCESS_FOREGROUND", "1")
            .env("LOG_LEVEL", "silent")
            .env_remove("WG_TUN_FD")
            .env_remove("WG_UAPI_FD")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("start amneziawg-go")?;
        let mut device = Self {
            engine: child,
            tool: bin_dir.join("awg"),
            name: name.into(),
            socket_id: None,
        };
        let setup = timeout(Duration::from_secs(5), async {
            while !socket.try_exists()? {
                if let Some(status) = device.engine.try_wait()? {
                    bail!("amneziawg-go stopped during startup: {status}")
                }
                sleep(Duration::from_millis(20)).await;
            }
            let meta = fs::symlink_metadata(&socket)?;
            device.socket_id = Some((meta.dev(), meta.ino()));
            // Do not leak configuration lines from parser diagnostics or put keys in argv.
            let status = device
                .command()
                .args(["setconf", name, "/dev/stdin"])
                .stdin(file)
                .status()
                .await?;
            ensure!(status.success(), "awg rejected profile");
            ensure!(device.handshakes().await?.peers > 0, "empty peer list");
            Ok::<_, anyhow::Error>(())
        })
        .await
        .context("AWG startup timeout")
        .and_then(|result| result);
        if let Err(error) = setup {
            device
                .stop()
                .await
                .context("failed to clean up AWG startup")?;
            return Err(error);
        }
        Ok(device)
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.tool);
        cmd.kill_on_drop(true).stderr(Stdio::null());
        cmd
    }
    async fn show(&self, field: &str) -> Result<String> {
        let result = timeout(
            Duration::from_secs(2),
            self.command().args(["show", &self.name, field]).output(),
        )
        .await??;
        ensure!(result.status.success(), "awg status unavailable");
        Ok(String::from_utf8(result.stdout)?)
    }
    pub async fn transfer(&self) -> Result<(u64, u64)> {
        let output = self.show("transfer").await?;
        let mut fields = output.split_whitespace();
        fields.next().context("missing peer")?;
        let rx = fields.next().context("missing rx")?.parse()?;
        let tx = fields.next().context("missing tx")?.parse()?;
        ensure!(fields.next().is_none(), "expected a single peer");
        Ok((rx, tx))
    }
    pub async fn handshakes(&self) -> Result<Handshakes> {
        parse_handshakes(&self.show("latest-handshakes").await?)
    }
    pub async fn wait(&mut self) -> Result<()> {
        let status = self.engine.wait().await?;
        ensure!(status.success(), "amneziawg-go exited: {status}");
        Ok(())
    }
    pub async fn stop(mut self) -> Result<()> {
        // Userspace AWG removes the TUN when its control socket is unlinked.
        let socket = Path::new("/var/run/amneziawg").join(format!("{}.sock", self.name));
        let running = self.engine.try_wait()?.is_none();
        let ours =
            fs::symlink_metadata(&socket).is_ok_and(|m| Some((m.dev(), m.ino())) == self.socket_id);
        if ours {
            fs::remove_file(socket)?;
        }
        if running {
            if ours && let Ok(status) = timeout(Duration::from_secs(2), self.engine.wait()).await {
                status?;
                return Ok(());
            }
            self.engine.kill().await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_names() {
        for name in ["", "../vt", "dev/a", "-f", "vt 1", "1234567890123456"] {
            assert!(validate_name(name).is_err());
        }
        assert!(validate_name("vt0").is_ok());
    }
    #[test]
    fn handshake_is_not_configuration() {
        assert_eq!(
            parse_handshakes("a\t0\nb\t123\n").unwrap(),
            Handshakes {
                peers: 2,
                established: 1
            }
        );
        assert!(parse_handshakes("x\tnone").is_err());
        assert!(parse_handshakes("x").is_err());
    }
    #[tokio::test]
    async fn refuses_public_files_before_launch() {
        use std::os::unix::fs::PermissionsExt;
        let f = tempfile::NamedTempFile::new().unwrap();
        fs::set_permissions(f.path(), fs::Permissions::from_mode(0o644)).unwrap();
        let err = AmneziaWg::start(Path::new("/missing"), "vt0", f.path())
            .await
            .err()
            .unwrap();
        assert!(err.to_string().contains("private"));
    }
}

pub mod profile;
