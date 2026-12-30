//! One bounded JSON line per connection. Never automatically replay writes.
use rustix::process::geteuid;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
    time::timeout,
};
use veyra_core::Profile;

pub const BLOCKED: &str = "/run/veyra-net.blocked";
const LIMIT: usize = 8192;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Request {
    Overview,
    Import(PathBuf),
    Connect,
    Disconnect,
    Reset,
    Snapshot,
    Replace {
        expected: Option<Profile>,
        next: Option<Profile>,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Reply {
    Overview {
        profile: Option<Profile>,
        imported: bool,
        session: Session,
    },
    Snapshot(Option<Profile>),
    Rejected(String),
    Unreadable(String),
    Conflict(Option<Profile>),
}

pub fn socket_path() -> io::Result<PathBuf> {
    let uid = geteuid().as_raw();
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")));
    let meta = dir.symlink_metadata()?;
    if !dir.is_absolute() || !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Нужен личный каталог XDG_RUNTIME_DIR с правами 0700",
        ));
    }
    Ok(dir.join("veyrad.sock"))
}

pub fn check_peer(stream: &UnixStream) -> io::Result<()> {
    if stream.peer_cred()?.uid() != geteuid().as_raw() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

pub async fn receive<T: DeserializeOwned>(stream: &mut UnixStream) -> io::Result<T> {
    let mut buf = Vec::new();
    BufReader::new(stream.take(LIMIT as u64))
        .read_until(b'\n', &mut buf)
        .await?;
    if buf.last() != Some(&b'\n') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(serde_json::from_slice(&buf)?)
}
pub async fn send(stream: &mut UnixStream, msg: &impl Serialize) -> io::Result<()> {
    let mut buf = serde_json::to_vec(msg)?;
    buf.push(b'\n');
    if buf.len() > LIMIT {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    stream.write_all(&buf).await
}
pub async fn exchange(path: &Path, request: &Request) -> io::Result<Reply> {
    timeout(Duration::from_secs(3), async {
        let mut stream = UnixStream::connect(path).await?;
        check_peer(&stream)?;
        send(&mut stream, request).await?;
        receive(&mut stream).await
    })
    .await?
}

/// Only launch on initial read or explicit user retry, never on a write.
pub async fn query(request: Request, launch: bool) -> io::Result<Reply> {
    let path = socket_path()?;
    match exchange(&path, &request).await {
        Err(e)
            if launch
                && matches!(request, Request::Snapshot | Request::Overview)
                && matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
        {
            let mut child = std::process::Command::new(std::env::current_exe()?)
                .arg("--daemon")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()?;
            std::thread::spawn(move || child.wait());
            for _ in 0..30 {
                tokio::time::sleep(Duration::from_millis(50)).await;
                match exchange(&path, &request).await {
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                        ) =>
                    {
                        continue;
                    }
                    result => return result,
                }
            }
            Err(e)
        }
        other => other,
    }
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Off,
    Starting,
    Connected,
    Retrying,
    Stopping,
    Failed,
}
impl Phase {
    pub fn active(self) -> bool {
        !matches!(self, Self::Off | Self::Failed)
    }
}
#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub phase: Phase,
    pub message: String,
    pub locked: bool,
    pub seconds: u64,
    pub rx: u64,
    pub tx: u64,
    pub retries: u32,
}
