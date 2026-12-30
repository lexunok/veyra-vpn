use std::{
    fs,
    io::{self, Read, Write},
    os::unix::fs::MetadataExt,
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::oneshot,
};
use veyra_core::Profile;
use veyra_ipc::{BLOCKED, Phase, Reply, Request, Session};
use veyra_transport::profile::{self, MAX};

const HELPER: &str = "/usr/local/libexec/veyra/veyra-net";

#[derive(Default)]
struct State {
    status: Session,
    connected_profile: Option<Profile>,
    stop: Option<oneshot::Sender<()>>,
}
#[derive(Default)]
pub(super) struct Control {
    live: Arc<Mutex<State>>,
}

fn read_profile(path: &Path, private: bool) -> Result<String, String> {
    if !fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        return Err("Выберите обычный файл профиля AWG.".into());
    }
    let file = fs::File::open(path).map_err(|_| "Не удалось открыть профиль AWG")?;
    let meta = file.metadata().map_err(|_| "Нет доступа к профилю")?;
    if !meta.is_file() || meta.len() > MAX as u64 || (private && meta.mode() & 0o077 != 0) {
        return Err("Проверьте размер и права доступа к профилю AWG.".into());
    }
    let mut raw = String::new();
    file.take((MAX + 1) as u64)
        .read_to_string(&mut raw)
        .map_err(|_| "Нужен текстовый файл AWG")?;
    Ok(raw)
}
fn import(source: &Path, dest: &Path) -> Result<(), String> {
    let raw = read_profile(source, false)?;
    profile::parse(&raw).map_err(|e| e.to_string())?;
    let persist = || -> io::Result<()> {
        let dir = dest.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(raw.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(dest)?;
        Ok(())
    };
    persist().map_err(|_| "Не удалось сохранить данные AWG.".into())
}

impl Control {
    pub fn active(&self) -> bool {
        self.live.lock().unwrap().status.phase.active()
    }
    pub fn apply(&self, path: &Path, req: Request) -> Reply {
        let dest = path.with_file_name("client.conf");
        let mut state = self.live.lock().unwrap();
        if matches!(req, Request::Disconnect)
            && let Some(tx) = state.stop.take()
        {
            state.status.phase = Phase::Stopping;
            let _ = tx.send(());
        }
        let busy = state.status.phase.active();
        if busy {
            // Keep the live connection controllable even if the file disappears.
            return match req {
                Request::Overview | Request::Disconnect => Reply::Overview {
                    profile: state.connected_profile.clone(),
                    imported: true,
                    session: state.status.clone(),
                },
                Request::Snapshot => Reply::Snapshot(state.connected_profile.clone()),
                _ => Reply::Rejected("Сначала отключите VPN.".into()),
            };
        }
        if Path::new(BLOCKED).is_file() {
            if matches!(req, Request::Reset) {
                state.status.phase = Phase::Stopping;
                let shared = self.live.clone();
                tokio::spawn(async move {
                    let result = helper().arg("--reset").stdin(Stdio::null()).status().await;
                    let mut state = shared.lock().unwrap();
                    state.status = Session::default();
                    if !result.is_ok_and(|s| s.success()) {
                        state.status.phase = Phase::Failed;
                        state.status.message =
                            "Не удалось снять блокировку. Проверьте разрешение и активные сеансы."
                                .into();
                    }
                });
            } else if !matches!(
                req,
                Request::Overview | Request::Disconnect | Request::Snapshot
            ) {
                return Reply::Rejected("Сначала восстановите сеть.".into());
            } else {
                state.status.phase = Phase::Failed;
            }
            state.status.locked = true;
            return Reply::Overview {
                profile: None,
                imported: false,
                session: state.status.clone(),
            };
        }
        if matches!(req, Request::Reset) {
            return Reply::Rejected("Блокировка уже снята.".into());
        }
        if let Request::Import(ref src) = req {
            if let Err(e) = import(src, &dest) {
                return Reply::Rejected(e);
            }
            state.status = Session::default();
        }
        if !dest.exists() {
            return match req {
                Request::Overview | Request::Disconnect => match super::load(path) {
                    Ok(profile) => Reply::Overview {
                        profile,
                        imported: false,
                        session: state.status.clone(),
                    },
                    Err(e) => Reply::Unreadable(e.into()),
                },
                Request::Connect => Reply::Rejected("Импортируйте профиль AmneziaWG.".into()),
                other => super::apply(path, other),
            };
        }
        let raw = match read_profile(&dest, true) {
            Ok(s) => s,
            Err(e) => return Reply::Unreadable(e),
        };
        let cfg = match profile::parse(&raw) {
            Ok(c) => c,
            Err(e) => return Reply::Unreadable(e.to_string()),
        };
        let profile = Some(Profile {
            endpoint: cfg.endpoint.to_string(),
            location: String::new(),
        });
        match req {
            Request::Replace { expected, next } => {
                if expected != profile {
                    return Reply::Conflict(profile);
                }
                if next.is_some() {
                    return Reply::Rejected("Для смены сервера импортируйте новый файл.".into());
                }
                if fs::remove_file(dest).is_err() {
                    return Reply::Rejected("Не удалось удалить профиль.".into());
                }
                state.status = Session::default();
                return match super::load(path) {
                    Ok(profile) => Reply::Overview {
                        profile,
                        imported: false,
                        session: state.status.clone(),
                    },
                    Err(e) => Reply::Unreadable(e.into()),
                };
            }
            Request::Snapshot => return Reply::Snapshot(profile),
            Request::Connect => {
                if !Path::new(HELPER).is_file() {
                    return Reply::Rejected(
                        "Сетевой модуль не установлен. См. раздел Linux в README.".into(),
                    );
                }
                let (tx, rx) = oneshot::channel();
                state.stop = Some(tx);
                state.connected_profile = profile.clone();
                state.status = Session {
                    phase: Phase::Starting,
                    ..Session::default()
                };
                let shared = self.live.clone();
                tokio::spawn(async move {
                    let result = supervise(raw, shared.clone(), rx).await;
                    let mut state = shared.lock().unwrap();
                    state.stop = None;
                    state.connected_profile = None;
                    if result.is_ok() {
                        state.status.phase = Phase::Off;
                        state.status.locked = false;
                        state.status.message.clear();
                    } else {
                        state.status.phase = Phase::Failed;
                        if state.status.message.is_empty() {
                            state.status.message =
                                "Нет разрешения или сетевой процесс завершился.".into();
                        }
                    }
                });
            }
            _ => {}
        }
        Reply::Overview {
            profile,
            imported: true,
            session: state.status.clone(),
        }
    }
}
fn helper() -> Command {
    if rustix::process::geteuid().is_root() {
        Command::new(HELPER)
    } else {
        let mut cmd = Command::new("/usr/bin/pkexec");
        cmd.args(["--disable-internal-agent", HELPER]);
        cmd
    }
}
async fn supervise(
    raw: String,
    live: Arc<Mutex<State>>,
    mut stop: oneshot::Receiver<()>,
) -> io::Result<()> {
    let mut cmd = helper();
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    input.write_all(&(raw.len() as u32).to_be_bytes()).await?;
    input.write_all(raw.as_bytes()).await?;
    let mut stopping = false;
    loop {
        tokio::select! {
            _ = &mut stop, if !stopping=>{
                stopping=true;
                input.write_all(&[1]).await?;
            }
            result=lines.next_line()=>{
                let Some(line)=result? else{break};
                let status:Session=serde_json::from_str(&line)?;
                if !stopping{
                    let mut state=live.lock().unwrap();
                    if state.stop.is_some(){state.status=status;}
                }
            }
        }
    }
    if child.wait().await?.success() && stopping {
        Ok(())
    } else {
        Err(io::Error::other("network helper exited"))
    }
}
