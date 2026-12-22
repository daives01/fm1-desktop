use fm1_bridge::{Bridge, Token};
use std::{
    env, fs,
    process::Command,
    thread,
    time::{Duration, Instant},
};

struct Mapping(String);
impl Drop for Mapping {
    fn drop(&mut self) {
        Bridge::unlink(&self.0);
    }
}

fn main() {
    let home = env::temp_dir().join(format!("fm1-blood-host-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    let fixture = home.join("Synth.fwsc");
    fs::write(&fixture, b"FM-1 Desktop fixture\nTest Synth").unwrap();
    let mapping = Mapping(format!("/fm1-test-{}", std::process::id()));
    let bridge = Bridge::create_at(&mapping.0).unwrap();
    let token = Token::new();
    assert!(bridge.claim(token, false));
    bridge.request(48000, 1024);
    let mut child = Command::new(env::args_os().nth(1).expect("Blood executable"))
        .env("FM1_HOME", &home)
        .env("FM1_TEST_BRIDGE", &mapping.0)
        .arg("bridge")
        .arg(&fixture)
        .args(["--for", "1.5"])
        .spawn()
        .unwrap();
    let start = Instant::now();
    let mut samples = [[0.0; 2]; 1024];
    let mut screen = Vec::new();
    let (mut played, mut pressed, mut released) = (false, false, false);
    let mut frame_count = 0;
    while start.elapsed() < Duration::from_millis(1400) {
        bridge.beat_plugin(1024);
        if bridge.queued() >= 1024 {
            let n = bridge.pop_audio(&mut samples);
            assert!(samples[..n].iter().all(|&x| x == [0.5, -0.25]));
            frame_count += n;
            if !played {
                assert!(bridge.push_midi(&[144, 61, 100]));
                played = true;
            }
        }
        if bridge.read_screen(&mut screen).is_some() && screen.get(1) == Some(&0xffff) {
            if screen[0] == 1 && !pressed {
                pressed = true;
                bridge.request(44100, 1024);
                assert!(bridge.push_midi(&[128, 61, 0]));
            } else if pressed && screen[0] == 0 {
                released = true;
            }
        }
        thread::sleep(Duration::from_millis(12));
    }
    bridge.release(token);
    assert!(child.wait().unwrap().success());
    assert_eq!(bridge.status(), "Synth");
    assert_eq!(bridge.library().unwrap().1, ["Synth"]);
    assert_eq!(bridge.current(), Some(0));
    assert!(bridge.app_beat() >= 5);
    assert!(played && pressed && released && frame_count > 20000);
    fs::remove_dir_all(home).unwrap();
}
