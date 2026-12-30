//! Single-user service. Network changes run in a separate helper.
mod session;
use session::Control;
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{FileTypeExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::{UnixListener, UnixStream},
    sync::{Mutex, Semaphore},
    time::timeout,
};
use veyra_core::Profile;
use veyra_ipc::{Reply, Request, check_peer, receive, send, socket_path};

fn profile_path() -> io::Result<PathBuf> {
    let root = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".config"))
        })
        .ok_or_else(|| io::Error::other("Не найдена папка настроек."))?;
    let current = root.join("veyra/server.toml");
    let previous = root.join("nile/server.toml");
    Ok(if !current.try_exists()? && previous.is_file() {
        previous
    } else {
        current
    })
}

fn load(path: &Path) -> Result<Option<Profile>, &'static str> {
    const READ_ERROR: &str = "Не удалось прочитать server.toml. Проверьте права доступа.";
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(m) if m.is_file() && m.len() <= 16384 => {}
        _ => return Err(READ_ERROR),
    }
    let mut raw = String::new();
    fs::File::open(path)
        .and_then(|f| f.take(16385).read_to_string(&mut raw))
        .map_err(|_| READ_ERROR)?;
    if raw.len() > 16384 {
        return Err(READ_ERROR);
    }
    Profile::parse(&raw).map(Some)
}

fn save(path: &Path, profile: &Profile) -> io::Result<()> {
    let data = profile.encode().map_err(io::Error::other)?;
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    temp.write_all(data.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

fn apply(path: &Path, request: Request) -> Reply {
    let current = match load(path) {
        Ok(value) => value,
        Err(e) => return Reply::Unreadable(e.into()),
    };
    let Request::Replace { expected, next } = request else {
        return Reply::Snapshot(current);
    };
    if expected != current {
        return Reply::Conflict(current);
    }
    if let Some(input) = next {
        let profile = match input.validate() {
            Ok(p) => p,
            Err(e) => return Reply::Rejected(e.into()),
        };
        match save(path, &profile) {
            Ok(()) => Reply::Snapshot(Some(profile)),
            Err(_) => Reply::Rejected("Не удалось сохранить профиль.".into()),
        }
    } else if current.is_some() && fs::remove_file(path).is_err() {
        Reply::Rejected("Не удалось удалить профиль.".into())
    } else {
        Reply::Snapshot(None)
    }
}

async fn serve(
    mut stream: UnixStream,
    store: Arc<Mutex<(PathBuf, Arc<Control>)>>,
) -> io::Result<()> {
    check_peer(&stream)?;
    let request = timeout(Duration::from_secs(2), receive(&mut stream)).await??;
    // Keep read / compare / replace serialized even if a client disconnects.
    let reply = tokio::task::spawn_blocking(move || {
        let guard = store.blocking_lock();
        guard.1.apply(&guard.0, request)
    })
    .await?;
    timeout(Duration::from_secs(2), send(&mut stream, &reply)).await?
}

pub fn run(auto_started: bool) -> io::Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let path = socket_path()?;
            let lock = OpenOptions::new()
                .create(true)
                .truncate(false)
                .mode(0o600)
                .write(true)
                .open(path.with_extension("lock"))?;
            lock.try_lock()
                .map_err(|_| io::Error::other("Служба Veyra уже запущена."))?;
            if let Ok(meta) = path.symlink_metadata() {
                if !meta.file_type().is_socket() || UnixStream::connect(&path).await.is_ok() {
                    return Err(io::Error::other("Путь сокета занят."));
                }
                fs::remove_file(&path)?;
            }
            let control = Arc::new(Control::default());
            let store = Arc::new(Mutex::new((profile_path()?, control.clone())));
            let listener = UnixListener::bind(&path)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
            let slots = Arc::new(Semaphore::new(16));
            loop {
                let accepted = if auto_started {
                    match timeout(Duration::from_secs(60), listener.accept()).await {
                        Ok(r) => r,
                        Err(_) if control.active() => continue,
                        Err(_) => break,
                    }
                } else {
                    listener.accept().await
                };
                let (stream, _) = accepted?;
                let Ok(permit) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                let store = store.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let _ = serve(stream, store).await;
                });
            }
            fs::remove_file(path)
        })
}
