//! The e-reader's ssh server, as the main menu shows it and turns it on or off (doc/SSH.md).

use crate::view::{EntryId, EntryKind, Event};
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::mpsc::Sender;

pub struct Status {
    /// The server runs now.
    pub running: bool,
    /// It will start with the e-reader.
    pub enabled: bool,
    pub address: Option<String>,
    /// How many keys it accepts.
    pub keys: usize,
}

pub trait Ssh {
    fn status(&self) -> Status;
    /// Returns at once: the outcome arrives on `hub`, as a notification.
    fn set(&self, on: bool, hub: &Sender<Event>);
    /// Makes a server that is on accept the keys only, if a firmware update undid that. Returns at
    /// once: a notification says so when there was something to repair.
    fn repair(&self, hub: &Sender<Event>);
}

/// The « SSH » submenu: what the server does, and the command that changes it.
pub fn menu_entries(status: &Status) -> Vec<EntryKind> {
    let mut info = match (status.running, status.enabled) {
        (true, true) => "Activé",
        (true, false) => "Activé jusqu'au redémarrage",
        (false, true) => "Désactivé, activé au redémarrage",
        (false, false) => "Désactivé",
    }
    .to_string();
    if status.running {
        if let Some(address) = &status.address {
            info = format!("{info} · {address}");
        }
        info = format!(
            "{info} · {} clé{}",
            status.keys,
            if status.keys > 1 { "s" } else { "" }
        );
    }
    let command = if status.running {
        "Désactiver"
    } else {
        "Activer"
    };
    vec![
        EntryKind::Message(info, None),
        EntryKind::Command(command.to_string(), EntryId::SetSsh(!status.running)),
    ]
}

/// Keeps what `command` starts from holding any file of this program open, beyond the standard
/// streams: a server left running would keep the partition of the books from being unmounted.
pub fn close_files_on_exec(command: &mut Command) -> &mut Command {
    // Safety: `fcntl` is async-signal-safe. The C libraries may open files without it.
    unsafe {
        command.pre_exec(|| {
            for fd in 3..1024 {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::os::fd::AsRawFd;

    fn menu(
        running: bool,
        enabled: bool,
        address: Option<&str>,
        keys: usize,
    ) -> (String, String, EntryId) {
        let status = Status {
            running,
            enabled,
            address: address.map(String::from),
            keys,
        };
        match &menu_entries(&status)[..] {
            [EntryKind::Message(info, _), EntryKind::Command(label, id)] => {
                (info.clone(), label.clone(), id.clone())
            }
            _ => panic!("one line, then one command"),
        }
    }

    #[test]
    fn the_menu_says_what_the_server_does_and_offers_the_opposite() {
        let on = |info: &str| {
            (
                info.to_string(),
                "Désactiver".to_string(),
                EntryId::SetSsh(false),
            )
        };
        let off = |info: &str| {
            (
                info.to_string(),
                "Activer".to_string(),
                EntryId::SetSsh(true),
            )
        };
        assert_eq!(
            menu(true, true, Some("192.0.2.7"), 2),
            on("Activé · 192.0.2.7 · 2 clés")
        );
        assert_eq!(
            menu(true, false, None, 1),
            on("Activé jusqu'au redémarrage · 1 clé")
        );
        assert_eq!(
            menu(false, true, Some("192.0.2.7"), 2),
            off("Désactivé, activé au redémarrage")
        );
        assert_eq!(menu(false, false, None, 0), off("Désactivé"));
    }

    #[test]
    fn a_command_inherits_no_file() {
        let file = File::open("/dev/null").unwrap();
        // As a C library opens it: inherited.
        assert_eq!(
            unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) },
            0
        );
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &format!("test -e /proc/$$/fd/{}", file.as_raw_fd())]);
        assert!(command.status().unwrap().success());
        assert!(!close_files_on_exec(&mut command)
            .status()
            .unwrap()
            .success());
    }
}
