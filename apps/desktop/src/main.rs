fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--daemon")) {
        veyra_daemon::run(true)?;
    } else {
        veyra_ui::run()?;
    }
    Ok(())
}
