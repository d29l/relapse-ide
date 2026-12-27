// SPDX-License-Identifier: GPL-3.0-or-later
//! Accounts in made-up folders, started by a made-up launcher.

mod common;

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use common::Folder;
use relapse_sdk::{
    Folders,
    launcher::{join_link, launch},
    manage::{self, Locks},
    profiles,
};

fn folders(root: &Path) -> Folders {
    Folders {
        config: root.join("config"),
        data: root.join("data"),
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < end, "timed out: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn start_and_stop() {
    let root = Folder::new();
    let folders = folders(&root);
    let account = profiles::create("One", &folders).unwrap();
    let (launcher, log) = (root.join("launcher"), root.join("logs/One.log"));
    // Holds the lock like the real one; one child ignores the polite signal.
    let script = format!(
        "#!/bin/bash\necho \"$@\"\nexec flock -x '{0}/.lock' bash -c '\n\
         sleep 30 & bash -c \"trap : TERM; echo \\$\\$ > {0}/stubborn; for i in {{1..300}}; do sleep 0.1; done\" & wait'\n",
        account.data_dir.display()
    );
    fs::write(&launcher, script).unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
    let mut bystander = Command::new("sleep")
        .arg("30")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    assert!(!Locks::read().running(&account.data_dir));
    manage::stop(&account.data_dir).unwrap();
    let link = join_link(" 42 ", "").unwrap();
    let mut child = launch(&launcher, "One", link.as_deref(), Some(&log)).unwrap();
    until("running", || Locks::read().running(&account.data_dir));
    let stubborn = account.data_dir.join("stubborn");
    until("its child", || {
        fs::read(&stubborn).is_ok_and(|id| !id.is_empty())
    });
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        "--profile One --no-launch-ui -- roblox://placeId=42\n"
    );
    assert!(manage::rename("One", "Two", &folders).is_err());
    assert!(manage::remove("One", &folders, |_| panic!("removed while it runs")).is_err());

    let stubborn = fs::read_to_string(&stubborn).unwrap();
    thread::spawn(move || child.wait());
    manage::stop(&account.data_dir).unwrap();
    assert!(!Locks::read().running(&account.data_dir));
    let left = fs::read_to_string(format!("/proc/{}/stat", stubborn.trim()));
    assert!(
        left.is_err() || left.unwrap().contains(") Z"),
        "a child was left"
    );
    assert!(
        bystander.try_wait().unwrap().is_none(),
        "something else was ended"
    );
    bystander.kill().unwrap();
    bystander.wait().unwrap();
}

#[test]
fn rename_and_remove() {
    let root = Folder::new();
    let folders = folders(&root);
    for name in ["One", "Two"] {
        profiles::create(name, &folders).unwrap();
    }
    assert!(profiles::create("One", &folders).is_err());
    assert!(profiles::create("../One", &folders).is_err());
    let global = "{\n  // mine\n  \"defaultProfile\" : \"One\",\n  \"x\": 1\n}\n";
    fs::write(folders.global_file(), global).unwrap();
    let one = folders.default_data_dir("One");
    fs::write(one.join("kept"), "yes").unwrap();
    let login = r#"{"cookie":"secret","username":"someone","display_name":"Some One"}"#;
    fs::write(one.join("account.json"), login).unwrap();

    assert!(manage::rename("One", "Two", &folders).is_err());
    assert!(manage::rename("One", "a b", &folders).is_err());
    manage::rename("One", "Three", &folders).unwrap();
    let three = profiles::get("Three", &folders).unwrap();
    assert_eq!(three.data_dir, folders.default_data_dir("Three"));
    assert_eq!(
        fs::read_to_string(three.data_dir.join("kept")).unwrap(),
        "yes"
    );
    assert_eq!(
        fs::read_to_string(folders.global_file()).unwrap(),
        global.replace("One", "Three")
    );
    let names = manage::names(&three.data_dir).unwrap();
    assert!(!format!("{names:?}").contains("secret"));
    assert_eq!(
        (names.username.as_str(), names.display_name.as_str()),
        ("someone", "Some One")
    );

    // A data folder elsewhere stays where it is.
    let elsewhere = root.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let config = format!(r#"{{"dataDir": "{}", "own": 1}}"#, elsewhere.display());
    fs::write(folders.profile_file("Two").unwrap(), config).unwrap();
    manage::rename("Two", "Four", &folders).unwrap();
    assert_eq!(profiles::get("Four", &folders).unwrap().data_dir, elsewhere);

    let work = three.data_dir.join("state/assets-work/work");
    fs::create_dir_all(&work).unwrap();
    fs::set_permissions(&work, fs::Permissions::from_mode(0)).unwrap();
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    manage::remove("Three", &folders, |path| {
        let kind = if path.starts_with(&folders.data) {
            "data"
        } else {
            "config"
        };
        fs::rename(path, bin.join(kind)).unwrap();
        Ok(())
    })
    .unwrap();
    assert!(bin.join("config/config.json").is_file() && bin.join("data/kept").is_file());
    let mode = fs::metadata(bin.join("data/state/assets-work/work"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    let left: Vec<_> = profiles::list(&folders)
        .unwrap()
        .into_iter()
        .map(|it| it.name)
        .collect();
    assert_eq!(left, ["Four"]);
}

#[test]
fn join_links() {
    let job = "0da8e4ed-0000-4000-8000-00000000000A";
    assert_eq!(join_link("", "").unwrap(), None);
    let server = format!("roblox://placeId=42&gameInstanceId={job}");
    assert_eq!(join_link("042", job).unwrap(), Some(server));
    for (place, job) in [
        ("", job),
        ("0", ""),
        ("-1", ""),
        ("+1", ""),
        ("9223372036854775808", ""),
        ("1", "x"),
    ] {
        assert!(join_link(place, job).is_err(), "{place} {job}");
    }
}
