// SPDX-License-Identifier: GPL-2.0-only WITH LicenseRef-limina-exception
// Copyright © 2026 Gustavo Noronha Silva

//! Which Linux a VM runs, in the few words a list has room for: "Debian 13", "Fedora 45".
//!
//! Nothing in a definition says it, so a managed VM learns it from its guest and keeps it in
//! `state.toml`, where it is still known once the VM is stopped. Two kinds of source:
//!
//! - **An agent**, which reads `/etc/os-release`: `limina-agent` in its HELLO, or
//!   `qemu-guest-agent` when [`crate::page_reporting`] asks it about the kernel.
//! - **The serial line**, for a guest with no agent: systemd's "Welcome to …!" and getty's login
//!   banner. Only distributions in [`KNOWN`] are taken from there, since any text can be printed
//!   on it and a wrong name is worse than none. An agent's answer outranks it.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::vmlib::bundle::VmBundle;
use crate::vmlib::state;

/// The longest name kept, in characters.
const LONGEST: usize = 40;

/// The longest console line looked at, in bytes.
const LINE: usize = 512;

/// How much of the end of a console log is read for a VM that has learned nothing yet.
const TAIL: u64 = 64 * 1024;

/// How often one boot may change the saved name, so that a guest cannot keep the disk busy.
const CHANGES: u8 = 4;

/// What a distribution calls itself, what it is called here, and whether its releases are
/// numbered. The first match counts, so a longer name goes before its beginning.
const KNOWN: &[(&str, &str, bool)] = &[
    ("Debian GNU/Linux", "Debian", true),
    ("Ubuntu", "Ubuntu", true),
    ("Fedora Linux Asahi Remix", "Fedora Asahi Remix", true),
    ("Fedora Linux", "Fedora", true),
    ("Fedora", "Fedora", true),
    ("Red Hat Enterprise Linux", "RHEL", true),
    ("CentOS Stream", "CentOS Stream", true),
    ("CentOS Linux", "CentOS", true),
    ("Rocky Linux", "Rocky Linux", true),
    ("AlmaLinux", "AlmaLinux", true),
    ("Oracle Linux Server", "Oracle Linux", true),
    ("Amazon Linux", "Amazon Linux", true),
    ("SUSE Linux Enterprise Server", "SLES", true),
    ("SLES", "SLES", true),
    ("openSUSE Leap", "openSUSE Leap", true),
    ("openSUSE Tumbleweed", "openSUSE Tumbleweed", false),
    // Its banner has the kernel's version where others have their own.
    ("Arch Linux ARM", "Arch Linux", false),
    ("Arch Linux", "Arch Linux", false),
    ("Manjaro ARM", "Manjaro", false),
    ("Manjaro Linux", "Manjaro", false),
    ("EndeavourOS", "EndeavourOS", false),
    ("Alpine Linux", "Alpine Linux", true),
    ("Kali GNU/Linux", "Kali Linux", false),
    ("Devuan GNU/Linux", "Devuan", true),
    ("Raspbian GNU/Linux", "Raspbian", true),
    ("Linux Mint", "Linux Mint", true),
    ("Pop!_OS", "Pop!_OS", true),
    ("Zorin OS", "Zorin OS", true),
    ("elementary OS", "elementary OS", true),
    ("NixOS", "NixOS", true),
    ("Gentoo Linux", "Gentoo", false),
    ("Gentoo", "Gentoo", false),
    ("Void", "Void Linux", false),
];

/// The names this gives the distributions it knows.
#[cfg(test)]
pub fn known_names() -> impl Iterator<Item = &'static str> {
    KNOWN.iter().map(|&(_, short, _)| short)
}

/// The entry of [`KNOWN`] that `text` begins with, and what follows it.
fn known(text: &str) -> Option<(&'static str, bool, &str)> {
    KNOWN.iter().find_map(|&(own, short, numbered)| {
        let rest = text.strip_prefix(own)?;
        (rest.is_empty() || rest.starts_with(' ')).then_some((short, numbered, rest))
    })
}

/// The release at the start of `text`, as "13" or "26.04": a point release is not told apart,
/// since not every source says it.
fn release(text: &str) -> Option<String> {
    let word = text.split_whitespace().next()?;
    let mut parts = word.split('.');
    let number = |p: &&str| !p.is_empty() && p.len() <= 8 && p.bytes().all(|b| b.is_ascii_digit());
    let major = parts.next().filter(number)?;
    Some(match parts.next().filter(number) {
        Some(minor) => format!("{major}.{minor}"),
        None => major.to_string(),
    })
}

/// "Debian 13" out of text that begins with a known distribution's own name for itself.
fn from_banner(text: &str) -> Option<String> {
    let (short, numbered, rest) = known(text)?;
    Some(match release(rest).filter(|_| numbered) {
        Some(release) => format!("{short} {release}"),
        None => short.to_string(),
    })
}

/// The short name for an os-release's `NAME` and `VERSION_ID`. One not in [`KNOWN`] is called
/// what it calls itself.
pub fn from_os_release(name: &str, version: Option<&str>) -> Option<String> {
    let clean = |s: &str| {
        let printable: String = s.chars().filter(|c| !c.is_control()).collect();
        printable.trim().to_string()
    };
    let (name, version) = (clean(name), clean(version.unwrap_or_default()));
    if name.is_empty() {
        return None;
    }
    let full = format!("{name} {version}");
    Some(from_banner(&full).unwrap_or_else(|| full.trim().chars().take(LONGEST).collect()))
}

/// `line` without its terminal escape sequences and control characters.
fn plain(line: &[u8]) -> String {
    let text = String::from_utf8_lossy(line);
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.next_if_eq(&'[').is_some() {
                // Up to the letter that ends it.
                while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
            }
        } else if !c.is_control() {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// Finds the system's name in what a serial line prints.
#[derive(Default)]
pub struct Console {
    line: Vec<u8>,
    /// The last line with anything on it: some banners name the system a line above the terminal.
    before: String,
}

impl Console {
    /// The name in the lines that end within `bytes`, the last if there are several.
    pub fn feed(&mut self, bytes: &[u8]) -> Option<String> {
        let mut found = None;
        for &b in bytes {
            if b != b'\n' {
                if self.line.len() < LINE {
                    self.line.push(b);
                }
                continue;
            }
            let line = plain(&std::mem::take(&mut self.line));
            if line.is_empty() {
                continue;
            }
            found = self.name_in(&line).or(found);
            self.before = line;
        }
        found
    }

    fn name_in(&self, line: &str) -> Option<String> {
        if let Some(welcome) = line.strip_prefix("Welcome to ") {
            return from_banner(welcome);
        }
        if !line.trim_end_matches(')').ends_with("ttyAMA0") {
            return None;
        }
        if line.starts_with("Kernel ") {
            return from_banner(&self.before);
        }
        from_banner(line)
    }
}

/// What the current boot has taught.
struct Learned {
    state_file: Option<PathBuf>,
    from_agent: bool,
    changes: u8,
}

impl Learned {
    fn take(&mut self, name: &str, from_agent: bool) {
        let Some(path) = &self.state_file else {
            return;
        };
        if self.from_agent && !from_agent {
            return;
        }
        self.from_agent = from_agent;
        if self.changes == 0 || saved(path).as_deref() == Some(name) {
            return;
        }
        self.changes -= 1;
        match state::set_system(path, name) {
            Ok(()) => log::info!("the guest runs {name}"),
            Err(e) => log::warn!("cannot record that the guest runs {name}: {e}"),
        }
    }
}

static LEARNED: Mutex<Learned> = Mutex::new(Learned {
    state_file: None,
    from_agent: false,
    changes: 0,
});

fn learned() -> std::sync::MutexGuard<'static, Learned> {
    LEARNED.lock().unwrap_or_else(|p| p.into_inner())
}

/// Say where to keep what the guest of the worker being spawned teaches.
pub fn note_spawn(state_file: Option<&Path>) {
    *learned() = Learned {
        state_file: state_file.map(Path::to_path_buf),
        from_agent: false,
        changes: CHANGES,
    };
}

/// An agent in the guest read its os-release.
pub fn agent_says(name: &str, version: Option<&str>) {
    if let Some(name) = from_os_release(name, version) {
        learned().take(&name, true);
    }
}

/// The serial line named the system.
pub fn console_says(name: &str) {
    learned().take(name, false);
}

fn saved(state_file: &Path) -> Option<String> {
    state::load(state_file)?.system
}

/// What `bundle` runs, as far as is known: what it learned, or, for a VM last started by a limina
/// that did not learn it, what its last boot printed. That is saved too, for whoever reads only
/// `state.toml`.
pub fn of(bundle: &VmBundle) -> Option<String> {
    let path = bundle.state_toml();
    saved(&path).or_else(|| {
        let name = in_log(&bundle.path.join("logs/console.log"))?;
        if let Err(e) = state::set_system(&path, &name) {
            log::debug!("cannot record that {} runs {name}: {e}", bundle.dir_name());
        }
        Some(name)
    })
}

fn in_log(log: &Path) -> Option<String> {
    let mut file = std::fs::File::open(log).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL))).ok()?;
    let mut end = Vec::new();
    file.take(TAIL).read_to_end(&mut end).ok()?;
    Console::default().feed(&end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_release_is_cut_to_name_and_release() {
        for (name, version, want) in [
            ("Debian GNU/Linux", Some("13"), "Debian 13"),
            ("Debian GNU/Linux", None, "Debian"),
            ("Fedora Linux", Some("45"), "Fedora 45"),
            ("Ubuntu", Some("26.04"), "Ubuntu 26.04"),
            ("Red Hat Enterprise Linux", Some("10.1"), "RHEL 10.1"),
            ("Alpine Linux", Some("3.22.1"), "Alpine Linux 3.22"),
            ("Arch Linux", None, "Arch Linux"),
            (
                "openSUSE Tumbleweed",
                Some("20260901"),
                "openSUSE Tumbleweed",
            ),
            ("Some OS", Some("7-beta"), "Some OS 7-beta"),
            ("Ubuntuish", Some("1"), "Ubuntuish 1"),
            ("Evil\x1b\n", Some("1\n"), "Evil 1"),
        ] {
            assert_eq!(from_os_release(name, version).as_deref(), Some(want));
        }
        assert_eq!(from_os_release(" \n", Some("3")), None);
        let long = from_os_release(&"x".repeat(5000), None).unwrap();
        assert_eq!(long.len(), LONGEST);
    }

    fn console(text: &str) -> Option<String> {
        Console::default().feed(text.as_bytes())
    }

    #[test]
    fn login_banners_and_welcomes_name_the_system() {
        for (text, want) in [
            (
                "\r\nDebian GNU/Linux 13 limina ttyAMA0\r\n\r\nlimina login: ",
                "Debian 13",
            ),
            ("Ubuntu 26.04.1 LTS box ttyAMA0\n", "Ubuntu 26.04"),
            (
                "Fedora Linux 45 (Workstation Edition)\r\nKernel 7.2.8 on aarch64 (ttyAMA0)\r\n",
                "Fedora 45",
            ),
            ("Arch Linux 7.2.1-1 (ttyAMA0)\n", "Arch Linux"),
            (
                "Welcome to \x1b[0;38;2;60;110;180mFedora Linux 45 (KDE Plasma)\x1b[0m!\r\n",
                "Fedora 45",
            ),
            (
                "Welcome to Alpine Linux 3.22\nKernel 6.12 on an aarch64 (/dev/ttyAMA0)\n",
                "Alpine Linux 3.22",
            ),
        ] {
            assert_eq!(console(text).as_deref(), Some(want), "{text:?}");
        }
    }

    #[test]
    fn other_lines_name_nothing() {
        for text in [
            "",
            "Debian GNU/Linux 13 limina ttyAMA0", // not ended yet
            "Debian GNU/Linux 13\n",
            "[  OK  ] Stopped serial-getty@ttyAMA0.service - Serial Getty on ttyAMA0.\n",
            "Welcome to the machine ttyAMA0\n",
            "Welcome to GRUB!\n",
            "Debianish 13 ttyAMA0\n",
        ] {
            assert_eq!(console(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_line_may_come_in_pieces_and_an_endless_one_is_not_kept() {
        let mut c = Console::default();
        assert_eq!(c.feed(b"Debian GNU/Li"), None);
        assert_eq!(c.feed(b"nux 13 x ttyAMA0\r"), None);
        assert_eq!(c.feed(b"\n").as_deref(), Some("Debian 13"));
        c.feed(&vec![b'x'; 100_000]);
        assert!(c.line.len() <= LINE);
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("limina-system-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        dir
    }

    #[test]
    fn an_agent_outranks_the_console_and_changes_are_limited() {
        let dir = scratch("learn");
        let path = dir.join("state.toml");
        let mut l = Learned {
            state_file: Some(path.clone()),
            from_agent: false,
            changes: CHANGES,
        };
        l.take("Debian 12", false);
        assert_eq!(saved(&path).as_deref(), Some("Debian 12"));
        l.take("Debian 13", true);
        l.take("Debian 12", false);
        assert_eq!(saved(&path).as_deref(), Some("Debian 13"));
        for n in 0..20 {
            l.take(&format!("Spam {n}"), true);
        }
        assert_eq!(saved(&path).as_deref(), Some("Spam 1"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_vm_that_learned_nothing_is_read_from_its_last_boot() {
        let dir = scratch("log");
        let bundle = VmBundle::new(&dir);
        assert_eq!(of(&bundle), None);
        let mut log = vec![b'.'; 200_000];
        log.extend(b"\nDebian GNU/Linux 13 limina ttyAMA0\r\n\r\nlimina login: ");
        std::fs::write(dir.join("logs/console.log"), log).unwrap();
        assert_eq!(of(&bundle).as_deref(), Some("Debian 13"));
        assert_eq!(saved(&bundle.state_toml()).as_deref(), Some("Debian 13"));
        state::set_system(&bundle.state_toml(), "Fedora 45").unwrap();
        assert_eq!(of(&bundle).as_deref(), Some("Fedora 45"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
