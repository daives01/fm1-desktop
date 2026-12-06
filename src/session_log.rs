use std::{
    fmt, fs,
    io::Write,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

static LOCK: Mutex<()> = Mutex::new(());

pub fn write(message: fmt::Arguments<'_>) {
    if std::env::var_os("FM1_SESSION_TRACE").is_some() {
        eprintln!("FM-1 session: {message}");
    }
    let Ok(_lock) = LOCK.lock() else { return };
    let root = crate::catalog::root();
    let path = root.join("session.log");
    if fs::create_dir_all(&root).is_err() {
        return;
    }
    if fs::metadata(&path).is_ok_and(|m| m.len() >= 256 * 1024) {
        let _ = fs::rename(&path, root.join("session.previous.log"));
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let _ = writeln!(file, "{}.{:03} {message}", t.as_secs(), t.subsec_millis());
    }
}
