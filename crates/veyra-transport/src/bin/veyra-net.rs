//! Single privileged session. Talks only to its parent over stdin/stdout.
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::{Read, Write},
    os::fd::AsRawFd,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tokio::{sync::oneshot, time::sleep};
use veyra_ipc::{BLOCKED, Phase, Session};
use veyra_transport::{
    AmneziaWg,
    profile::{self, Config, MARK},
};

const BIN: &str = "/usr/local/libexec/veyra";
const DEV: &str = "veyra0";
const IP: &str = "/usr/bin/ip";
const NFT: &str = "/usr/sbin/nft";
const RESOLVE: &str = "/usr/bin/resolvectl";
const RULE: [&str; 7] = ["priority", "105", "not", "fwmark", MARK, "lookup", MARK];
fn exec(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()?;
    ensure!(out.status.success(), "Ошибка {} {}", program, args[0]);
    Ok(String::from_utf8(out.stdout)?)
}

fn firewall(cfg: &Config) -> Result<()> {
    let rules = format!(
        r#"create table inet veyra
add chain inet veyra output {{ type filter hook output priority 0; policy drop; }}
add rule inet veyra output oifname "lo" accept
add rule inet veyra output meta mark {MARK} ip daddr {} udp dport {} accept
add rule inet veyra output meta nfproto ipv4 oifname "{DEV}" accept
add chain inet veyra dns {{ type nat hook output priority dstnat; policy accept; }}
add rule inet veyra dns meta mark != {MARK} ip daddr != 127.0.0.0/8 meta l4proto {{ tcp, udp }} th dport 53 dnat ip to {}
"#,
        cfg.endpoint.ip(),
        cfg.endpoint.port(),
        cfg.dns
    );
    let mut child = Command::new(NFT)
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .context("nft stdin")?
        .write_all(rules.as_bytes())?;
    ensure!(child.wait()?.success(), "Не удалось включить Kill Switch");
    Ok(())
}
fn policy(op: &str) -> Result<()> {
    let mut args = vec!["-4", "rule", op];
    args.extend_from_slice(&RULE);
    exec(IP, &args)?;
    Ok(())
}
fn configure(cfg: &Config) -> Result<()> {
    exec(
        IP,
        &["addr", "add", &format!("{}/32", cfg.address), "dev", DEV],
    )?;
    exec(IP, &["link", "set", DEV, "mtu", &cfg.mtu.to_string(), "up"])?;
    exec(
        IP,
        &["-4", "route", "add", "default", "dev", DEV, "table", MARK],
    )?;
    // Non-loopback DNS is redirected by nftables. Give resolved a per-link
    // default DNS route as well, so it does not bind to a physical interface.
    if Path::new("/run/systemd/resolve").is_dir() {
        exec(RESOLVE, &["dns", DEV, &cfg.dns.to_string()])?;
        exec(RESOLVE, &["domain", DEV, "~."])?;
    }
    Ok(())
}

fn report(s: &Session) -> Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", serde_json::to_string(s)?)?;
    out.flush()?;
    Ok(())
}

async fn monitor(dev: &mut AmneziaWg, cfg: &Config, state: &mut Session) -> Result<()> {
    configure(cfg)?;
    let start = Instant::now();
    let mut online = None;
    let base = (state.rx, state.tx, state.seconds);
    let socket = tokio::net::UdpSocket::bind("0.0.0.0:0").await?;
    socket.connect((cfg.dns, 53)).await?;
    let mut last_rx = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut count = 0;
    loop {
        tokio::select! {
            _ = dev.wait() => bail!("Движок остановился"),
            _ = tick.tick() => {}
        }
        // Query the configured DNS for the root NS set to trigger the initial handshake.
        if count % 10 == 0 {
            socket
                .send(&[0x76, 0x72, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1])
                .await?;
        }
        count += 1;
        let (rx, tx) = dev.transfer().await?;
        if rx + base.0 > state.rx {
            last_rx = Instant::now();
        }
        state.rx = base.0 + rx;
        state.tx = base.1 + tx;
        if online.is_none() && dev.handshakes().await?.established > 0 {
            online = Some(Instant::now());
            state.phase = Phase::Connected;
            state.message.clear();
        }
        if let Some(since) = online {
            state.seconds = base.2 + since.elapsed().as_secs();
            ensure!(last_rx.elapsed().as_secs() < 45, "Сервер перестал отвечать");
        } else {
            ensure!(start.elapsed().as_secs() < 15, "Нет рукопожатия");
        }
        report(state)?;
    }
}
async fn run(cfg: Config, mut stop: oneshot::Receiver<bool>) -> Result<()> {
    let mut profile = tempfile::tempfile_in("/run")?;
    profile.write_all(cfg.engine.as_bytes())?;
    let path = format!("/proc/self/fd/{}", profile.as_raw_fd());
    let existing = exec(IP, &["-4", "rule", "show"])?;
    ensure!(
        !existing
            .lines()
            .any(|r| r.starts_with("105:") || r.contains("lookup 51826")),
        "Таблица или приоритет Veyra заняты"
    );
    ensure!(
        exec(IP, &["-4", "route", "show", "table", MARK])
            .unwrap_or_default()
            .trim()
            .is_empty(),
        "Таблица Veyra занята"
    );
    ensure!(
        exec(IP, &["link", "show", DEV]).is_err(),
        "Интерфейс Veyra уже существует"
    );
    let device = AmneziaWg::start(Path::new(BIN), DEV, Path::new(&path)).await?;
    if let Err(e) = firewall(&cfg) {
        device.stop().await?;
        return Err(e);
    }
    if let Err(e) = fs::write(BLOCKED, b"")
        .map_err(anyhow::Error::from)
        .and_then(|_| policy("add"))
    {
        exec(NFT, &["delete", "table", "inet", "veyra"])?;
        let _ = fs::remove_file(BLOCKED);
        device.stop().await?;
        return Err(e);
    }
    let mut state = Session {
        phase: Phase::Starting,
        locked: true,
        ..Default::default()
    };
    let mut active = Some(device);
    let explicit = loop {
        if report(&state).is_err() {
            break false;
        }
        if let Some(mut dev) = active.take() {
            let outcome = tokio::select! {
                stop=&mut stop=>{let _=dev.stop().await;break stop.unwrap_or(false)}
                r=monitor(&mut dev,&cfg,&mut state)=>r
            };
            let _ = dev.stop().await;
            state.message = outcome.err().map(|e| e.to_string()).unwrap_or_default();
        }
        state.phase = Phase::Retrying;
        state.retries += 1;
        if report(&state).is_err() {
            break false;
        }
        tokio::select! {
            stop=&mut stop=>break stop.unwrap_or(false),
            _=sleep(Duration::from_secs(3))=>{}
        }
        match AmneziaWg::start(Path::new(BIN), DEV, Path::new(&path)).await {
            Ok(dev) => active = Some(dev),
            Err(e) => state.message = e.to_string(),
        }
    };
    if let Some(dev) = active {
        let _ = dev.stop().await;
    }
    policy("del")?;
    if explicit {
        exec(NFT, &["delete", "table", "inet", "veyra"])?;
        fs::remove_file(BLOCKED)?;
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    ensure!(
        rustix::process::geteuid().is_root(),
        "Требуются сетевые права"
    );
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open("/run/veyra-net.lock")?;
    lock.try_lock().context("Сеанс уже запущен")?;
    if std::env::args().nth(1).as_deref() == Some("--reset") {
        ensure!(
            exec(IP, &["link", "show", DEV]).is_err(),
            "Интерфейс ещё активен"
        );
        ensure!(Path::new(BLOCKED).is_file(), "Нет блокировки Veyra");
        if exec(NFT, &["list", "table", "inet", "veyra"]).is_ok() {
            let _ = policy("del");
            exec(NFT, &["delete", "table", "inet", "veyra"])?;
        }
        fs::remove_file(BLOCKED)?;
        return Ok(());
    }
    let mut len = [0; 4];
    std::io::stdin().read_exact(&mut len)?;
    let size = u32::from_be_bytes(len) as usize;
    ensure!(size <= profile::MAX, "Файл слишком большой");
    let mut data = vec![0; size];
    std::io::stdin().read_exact(&mut data)?;
    let cfg = profile::parse(std::str::from_utf8(&data)?)?;
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        let mut b = [0];
        let _ = tx.send(std::io::stdin().read_exact(&mut b).is_ok() && b == [1]);
    });
    if let Err(e) = run(cfg, rx).await {
        let locked = exec(NFT, &["list", "table", "inet", "veyra"]).is_ok();
        report(&Session {
            phase: Phase::Failed,
            message: e.to_string(),
            locked,
            ..Default::default()
        })?;
        std::process::exit(1)
    }
    Ok(())
}
