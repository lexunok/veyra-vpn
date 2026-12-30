use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::{Child, Command, Stdio},
    time::Duration,
};
use tempfile::TempDir;
use tokio::{io::AsyncWriteExt, net::UnixStream};
use veyra_core::Profile;
use veyra_ipc::{Reply, Request, exchange};

struct Service {
    dir: TempDir,
    child: Child,
}
fn command(dir: &TempDir) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_veyrad"));
    cmd.env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_RUNTIME_DIR", dir.path());
    cmd
}
impl Service {
    async fn start(dir: TempDir) -> Self {
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let child = command(&dir).spawn().unwrap();
        let service = Self { dir, child };
        service.ready().await;
        service
    }
    fn socket(&self) -> std::path::PathBuf {
        self.dir.path().join("veyrad.sock")
    }
    async fn ready(&self) {
        for _ in 0..100 {
            if exchange(&self.socket(), &Request::Snapshot).await.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("no socket")
    }
    async fn call(&self, r: Request) -> Reply {
        exchange(&self.socket(), &r).await.unwrap()
    }
    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Drop for Service {
    fn drop(&mut self) {
        self.stop()
    }
}
fn profile(address: &str) -> Profile {
    Profile {
        endpoint: address.into(),
        location: "Регион".into(),
    }
}
#[tokio::test]
async fn persistence_restart_and_stale_writes() {
    let mut daemon = Service::start(tempfile::tempdir().unwrap()).await;
    assert_eq!(
        fs::metadata(daemon.socket()).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(
        !command(&daemon.dir)
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );
    assert!(matches!(
        daemon.call(Request::Snapshot).await,
        Reply::Snapshot(None)
    ));
    let p = Some(profile("vpn.example:443"));
    assert!(
        matches!(daemon.call(Request::Replace{expected:None,next:p.clone()}).await,Reply::Snapshot(v) if v==p)
    );
    assert!(
        matches!(daemon.call(Request::Replace{expected:None,next:None}).await,Reply::Conflict(v) if v==p)
    );
    daemon.stop();
    assert!(
        exchange(&daemon.socket(), &Request::Snapshot)
            .await
            .is_err()
    );
    daemon.child = command(&daemon.dir).spawn().unwrap();
    daemon.ready().await;
    assert!(matches!(daemon.call(Request::Snapshot).await,Reply::Snapshot(v) if v==p));
    assert!(matches!(
        daemon
            .call(Request::Replace {
                expected: p.clone(),
                next: Some(profile("bad host"))
            })
            .await,
        Reply::Rejected(_)
    ));
    assert!(matches!(
        daemon
            .call(Request::Replace {
                expected: p,
                next: None
            })
            .await,
        Reply::Snapshot(None)
    ));
    assert!(!daemon.dir.path().join("veyra/server.toml").exists());
}
#[tokio::test]
async fn legacy_file_and_recovery_from_invalid_toml() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("nile")).unwrap();
    let file = dir.path().join("nile/server.toml");
    fs::write(&file, "broken").unwrap();
    let daemon = Service::start(dir).await;
    assert!(matches!(
        daemon
            .call(Request::Replace {
                expected: None,
                next: None
            })
            .await,
        Reply::Unreadable(_)
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), "broken");
    let p = profile("[::1]:443");
    fs::write(&file, p.encode().unwrap()).unwrap();
    assert!(matches!(daemon.call(Request::Snapshot).await,Reply::Snapshot(Some(v)) if v==p));
}
#[tokio::test]
async fn malformed_and_slow_clients_do_not_block_other_windows() {
    let daemon = Service::start(tempfile::tempdir().unwrap()).await;
    let _idle = UnixStream::connect(daemon.socket()).await.unwrap();
    for data in [b"invalid\n".to_vec(), vec![b'a'; 8193]] {
        let mut stream = UnixStream::connect(daemon.socket()).await.unwrap();
        stream.write_all(&data).await.unwrap();
        assert!(veyra_ipc::receive::<Reply>(&mut stream).await.is_err());
    }
    let response = tokio::time::timeout(Duration::from_secs(1), daemon.call(Request::Snapshot))
        .await
        .unwrap();
    assert!(matches!(response, Reply::Snapshot(None)));
}
