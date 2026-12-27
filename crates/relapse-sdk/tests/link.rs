// SPDX-License-Identifier: GPL-3.0-or-later
//! The link against dev/mock_relapse.py. No game, no real sockets.

mod common;

use std::{
    io::{BufRead as _, BufReader, Read as _, Write as _},
    os::unix::net::UnixListener,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use common::Folder;
use relapse_sdk::{
    Client, ErrorCode,
    link::{Event, Link},
    list_clients,
};
use smol::channel::Receiver;

struct Setup {
    folder: Folder,
    mock: Child,
    said: mpsc::Receiver<String>,
    link: Link,
    events: Receiver<Event>,
}

impl Setup {
    fn new(clients: &[&str]) -> Self {
        let folder = Folder::new();
        // Left by a launcher that has ended.
        drop(UnixListener::bind(folder.join("relapse-Dead.sock")).unwrap());
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../dev/mock_relapse.py");
        let mut mock = Command::new("python3")
            .args(["-I", script])
            .arg(&*folder)
            .args(clients)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (say, said) = mpsc::channel();
        let lines = BufReader::new(mock.stdout.take().unwrap()).lines();
        thread::spawn(move || {
            lines
                .map_while(Result::ok)
                .all(|line| say.send(line).is_ok())
        });
        let up = said.recv_timeout(Duration::from_secs(8)).unwrap();
        assert_eq!(up, "mock up");
        let (link, events) = Link::start(folder.to_path_buf());
        Self {
            folder,
            mock,
            said,
            link,
            events,
        }
    }

    fn id(&self, profile: &str) -> PathBuf {
        self.folder.join(format!("relapse-{profile}.sock"))
    }

    fn next(&self, wait: Duration) -> Option<Event> {
        smol::block_on(smol::future::or(
            async { self.events.recv().await.ok() },
            async {
                smol::Timer::after(wait).await;
                None
            },
        ))
    }

    fn until<T>(&self, what: &str, want: impl Fn(Event) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(8);
        while let Some(event) = self.next(end.saturating_duration_since(Instant::now())) {
            if let Some(found) = want(event) {
                return found;
            }
        }
        panic!("timed out: {what}");
    }

    fn clients(&self, want: &[(&str, bool)]) {
        self.until(&format!("{want:?}"), |event| {
            let Event::Clients(clients) = event else {
                return None;
            };
            let found: Vec<_> = clients
                .iter()
                .map(|c| (c.profile.as_str(), c.ready))
                .collect();
            (found == want).then_some(())
        });
    }

    fn output(&self, want: (&str, &str)) {
        self.until(&format!("{want:?}"), |event| match event {
            Event::Output { level, text, .. } if (level.as_str(), text.as_str()) == want => {
                Some(())
            }
            _ => None,
        });
    }

    fn refused(&self) -> ErrorCode {
        self.until("a refusal", |event| match event {
            Event::Sent { result, .. } => Some(result.err()?.code),
            _ => None,
        })
    }

    fn mock_says(&self, want: impl Fn(&str) -> bool) -> String {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let line = self.said.recv_timeout(left).expect("the mock said nothing");
            if want(&line) {
                return line;
            }
        }
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.mock.kill().ok();
        self.mock.wait().ok();
    }
}

#[test]
fn no_client() {
    let test = Setup::new(&[]);
    test.clients(&[]);
    test.link.refresh();
    test.clients(&[]);
}

#[test]
fn several_with_one_stuck() {
    let test = Setup::new(&["Default", "Alt", "Stuck:never"]);
    test.clients(&[("Alt", true), ("Default", true), ("Stuck", false)]);
    test.mock_says(|line| line == "output script Default");
    thread::sleep(Duration::from_millis(800));
    let source = "print(\"hi \\\"there\\\"\")\n-- \\ ]] é 🦅 \r\n\twarn(\"careful\")\n";
    test.link
        .execute(&[test.id("Default")], "a \"b\".luau", source);
    let ran = test.mock_says(|line| line.starts_with("ran Default a \"b\".luau"));
    assert!(ran.contains(&format!(" {} ", source.len())), "{ran}");
    assert!(ran.ends_with(&sha256(source)), "{ran}");
    test.output(("print", "hi \"there\""));
    test.output(("warn", "careful"));

    // Scripts arrive in the order they were sent.
    for number in 0..10 {
        test.link
            .execute(&[test.id("Alt")], &format!("s{number}"), "x()");
    }
    for number in 0..10 {
        let ran = test.mock_says(|line| line.starts_with("ran Alt "));
        assert!(ran.starts_with(&format!("ran Alt s{number} ")), "{ran}");
        test.until("Alt's answer", |event| match event {
            Event::Sent { profile, result } if profile == "Alt" => result.ok(),
            _ => None,
        });
    }

    let place = smol::block_on(test.link.place(&test.id("Alt"))).unwrap();
    assert_eq!(
        (place.place.as_str(), place.name.as_deref()),
        ("42", Some("Game of Alt"))
    );
    smol::block_on(test.link.run(&test.id("Alt"), "own", "x()")).unwrap();
    test.mock_says(|line| line.starts_with("ran Alt own"));
    let missing = smol::block_on(test.link.place(&test.id("Gone"))).unwrap_err();
    assert_eq!(missing.code, ErrorCode::Disconnected);

    test.link.execute(&[test.id("Stuck")], "b", "x()");
    assert_eq!(test.refused(), ErrorCode::NotReady);
    test.link.execute(&[test.id("Gone")], "b", "x()");
    assert_eq!(test.refused(), ErrorCode::Disconnected);

    let quiet = test.next(Duration::from_millis(3500));
    assert!(quiet.is_none(), "not quiet while idle: {quiet:?}");

    let found = smol::block_on(list_clients(&test.folder, Duration::from_secs(1))).unwrap();
    let found: Vec<_> = found
        .iter()
        .map(|c| (c.profile.as_deref(), c.pid, c.ready))
        .collect();
    let (alt, default) = ((Some("Alt"), 11, true), (Some("Default"), 11, true));
    assert_eq!(found, [alt, default, (Some("Stuck"), 11, false)]);
}

#[test]
fn becomes_ready() {
    let test = Setup::new(&["Default:wait=3"]);
    test.clients(&[("Default", false)]);
    test.clients(&[("Default", true)]);
}

#[test]
fn lookups() {
    let setup = Setup::new(&["Default", "Never:never"]);
    setup.clients(&[("Default", true), ("Never", false)]);
    let lookups = setup.link.lookups();
    let look = |profile: &str, path| smol::block_on(lookups.look(&setup.id(profile), path));
    let answer = look("Default", serde_json::json!([{ "n": "workspace" }])).unwrap();
    assert_eq!(answer["class"], "Workspace");
    assert_eq!(answer["children"][1]["n"], "My Car");
    let answer = look("Default", serde_json::json!([{ "n": "nothing" }])).unwrap();
    assert_eq!(answer["ok"], false);
    let error = look("Never", serde_json::json!([{ "n": "game" }])).unwrap_err();
    assert_eq!(error.code, ErrorCode::Disconnected);
}

#[test]
fn lost_output_script_and_a_closed_client() {
    let mut test = Setup::new(&["Default", "--lose", "1"]);
    test.mock_says(|line| line.starts_with("lost"));
    test.mock_says(|line| line == "output script Default");
    thread::sleep(Duration::from_secs(1));
    test.link
        .execute(&[test.id("Default")], "a", "print(\"back\")");
    test.output(("print", "back"));
    test.mock.kill().unwrap();
    test.clients(&[]);
}

fn sha256(text: &str) -> String {
    let mut sum = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    sum.stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let out = sum.wait_with_output().unwrap().stdout;
    String::from_utf8(out).unwrap()[..64].to_owned()
}

fn framed(body: &str) -> Vec<u8> {
    [&(body.len() as u32).to_be_bytes(), body.as_bytes()].concat()
}

/// What a client says that answers the opening with `answer`, or how connecting to it fails.
fn connect(answer: Vec<u8>) -> Result<Client, ErrorCode> {
    let folder = Folder::new();
    let path = folder.join("relapse-Bad.sock");
    let server = UnixListener::bind(&path).unwrap();
    thread::spawn(move || {
        let (mut stream, _) = server.accept().unwrap();
        let mut size = [0; 4];
        stream.read_exact(&mut size).unwrap();
        let mut opening = vec![0; u32::from_be_bytes(size) as usize];
        stream.read_exact(&mut opening).unwrap();
        assert_eq!(opening, br#"{"version":1,"channel":"@main"}"#);
        // In two parts, so that one of them ends inside a frame.
        let (first, second) = answer.split_at(answer.len() / 2);
        stream.write_all(first).unwrap();
        thread::sleep(Duration::from_millis(50));
        stream.write_all(second).ok();
        thread::sleep(Duration::from_millis(700));
    });
    smol::block_on(Client::connect(&path, Duration::from_millis(500), |_| {}))
        .map_err(|error| error.code)
}

#[test]
fn wrong_answers() {
    let ok = framed(r#"{"ok":true,"version":1.0,"max_message_bytes":65536.0}"#);
    let after = |body: &str| [ok.clone(), framed(body)].concat();
    let hello = r#"{"type":"hello","pid":7.0,"profile":"default","ready":true,"session":1.0}"#;
    let cases = [
        (vec![0, 0, 0, 0], ErrorCode::ProtocolError),
        // Longer than an opening may be, and then longer than was agreed.
        (vec![0, 0, 0x10, 1], ErrorCode::ProtocolError),
        (
            [ok.clone(), vec![0, 1, 0, 1]].concat(),
            ErrorCode::ProtocolError,
        ),
        (framed("nonsense"), ErrorCode::ProtocolError),
        (
            framed(r#"{"ok":true,"version":2,"max_message_bytes":9}"#),
            ErrorCode::ProtocolError,
        ),
        (
            framed(r#"{"ok":false,"error":"no"}"#),
            ErrorCode::ChannelRejected,
        ),
        (
            after(r#"{"type":"status","ready":true,"session":1}"#),
            ErrorCode::ProtocolError,
        ),
        (
            after(r#"{"type":"error","detail":"no"}"#),
            ErrorCode::ProtocolError,
        ),
        (after(&hello.replace("1.0", "0")), ErrorCode::ProtocolError),
        (ok.clone(), ErrorCode::Timeout),
    ];
    for (answer, code) in cases {
        let shown = String::from_utf8_lossy(&answer).into_owned();
        assert_eq!(connect(answer).err(), Some(code), "{shown}");
    }
    let client = connect(after(hello)).unwrap();
    let info = client.info();
    assert_eq!(
        (info.profile.as_deref(), info.pid, info.session),
        (Some("Bad"), 7, 1)
    );
    let long = smol::block_on(client.main().execute(&"x".repeat(65536), "a")).unwrap_err();
    assert_eq!(long.code, ErrorCode::MessageTooLarge);
    // Two hellos: the connection ends, and ends by itself.
    if let Ok(client) = connect([after(hello), framed(hello)].concat()) {
        thread::sleep(Duration::from_millis(100));
        assert!(!client.connected());
    }
}
