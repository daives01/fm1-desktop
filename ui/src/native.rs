use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

fn engine() -> Command {
    Command::new(
        std::env::current_exe()
            .unwrap()
            .with_file_name("fm1-engine"),
    )
}

pub fn dispatch() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(flag) = args.first() {
        let flag = flag.to_string_lossy();
        if !flag.ends_with(".fwsc")
            && !flag.starts_with("-psn_")
            && !matches!(&*flag, "--dev" | "--scene" | "--list-scenes")
        {
            panic!("Could not execute Blood: {}", engine().args(args).exec());
        }
    }
}

pub struct Bridge {
    task: thread::JoinHandle<()>,
    send: mpsc::Sender<Value>,
    receive: mpsc::Receiver<(Value, Vec<u8>)>,
}
impl Bridge {
    pub fn start(wake: rune::Waker) -> Self {
        let mut command = engine();
        command
            .arg("--rune-engine")
            .args(std::env::args_os().skip(1));
        Self::spawn(command, wake)
    }
    pub fn silent(home: &std::path::Path, firmware: &std::path::Path) -> Self {
        let mut command = engine();
        command
            .arg("--rune-engine")
            .arg(firmware)
            .env("FM1_HOME", home)
            .env("FM1_RUNE_SILENT", "1")
            .env("FM1_NO_UPDATE_CHECK", "1")
            .env("FM1_NO_AU_INSTALL", "1");
        Self::spawn(command, std::sync::Arc::new(|| {}))
    }
    fn spawn(command: Command, wake: rune::Waker) -> Self {
        let (send, actions) = mpsc::channel();
        let (updates, receive) = mpsc::sync_channel(2);
        let task = thread::spawn(move || {
            let result = serve(command, actions, &updates, &wake);
            if let Err(err) = result {
                let _ = updates.send((serde_json::json!({"error":err.to_string()}), vec![]));
                wake();
            }
        });
        Self {
            task,
            send,
            receive,
        }
    }
    pub fn finish(self) {
        drop(self.send);
        drop(self.receive);
        self.task.join().expect("Blood transport");
    }
    pub fn send(&self, action: Value) {
        let _ = self.send.send(action);
    }
    pub fn take(&self) -> Option<(Value, Vec<u8>)> {
        self.receive.try_recv().ok()
    }
}

fn serve(
    mut command: Command,
    actions: mpsc::Receiver<Value>,
    updates: &mpsc::SyncSender<(Value, Vec<u8>)>,
    wake: &rune::Waker,
) -> anyhow::Result<()> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut batch = Vec::new();
    loop {
        batch.extend(actions.try_iter());
        let mut request = serde_json::to_vec(&batch)?;
        request.push(b'\n');
        input.write_all(&request)?;
        batch.clear();
        let mut line = String::new();
        anyhow::ensure!(
            reader.read_line(&mut line)? > 0,
            "Blood engine disconnected"
        );
        if line != "{}\n" {
            let update: Value = serde_json::from_str(&line)?;
            let mut pixels = Vec::new();
            if update["frame"] == true {
                let mut rgb = vec![0; 240 * 240 * 3];
                reader.read_exact(&mut rgb)?;
                pixels.reserve(240 * 240 * 4);
                for pixel in rgb.chunks_exact(3) {
                    pixels.extend_from_slice(pixel);
                    pixels.push(255);
                }
            }
            if updates.send((update, pixels)).is_err() {
                break;
            }
            wake();
        }
        match actions.recv_timeout(Duration::from_millis(12)) {
            Ok(action) => batch.push(action),
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(_) => break,
        }
    }
    drop(input);
    child.wait()?;
    Ok(())
}
