// SPDX-License-Identifier: MIT OR Apache-2.0
//! Setting up Flatpak when it isn't installed: asked where it's needed (opening
//! Flathub, dropping a .flatpak file) and from Options.
//!
//! - Entropy_OS (its `entropy-system` helper is on PATH): switch on the system's
//!   flatpak setting, which rebuilds the system and adds Flathub for everyone.
//! - Other NixOS: the line to add to configuration.nix.
//! - Other systems: the install command for the system's package manager.
use super::{App, Confirmed, Modal, Suspend};
use crate::system::which;

/// How Flatpak can be set up on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Setup {
    /// Entropy_OS: app_killer runs the system helper (admin password).
    Entropy,
    /// NixOS: a line for configuration.nix.
    NixOS,
    /// A command to run, for this system's package manager.
    Command(String),
    /// Nothing known: point at flatpak.org.
    Unknown,
}

pub fn installed() -> bool {
    which("flatpak").is_some()
}

/// The Entropy_OS helper's command that turns the system's Flatpak setting on or off.
pub fn entropy_command(on: bool) -> String {
    format!("pkexec entropy-system set flatpak {on}")
}

pub fn setup(is_nixos: bool) -> Setup {
    if which("entropy-system").is_some() {
        return Setup::Entropy;
    }
    if is_nixos {
        return Setup::NixOS;
    }
    let found = |c: &str| which(c).is_some();
    package_command(&found).map_or(Setup::Unknown, Setup::Command)
}

/// The install command for the first package manager found.
fn package_command(found: &dyn Fn(&str) -> bool) -> Option<String> {
    [
        ("apt", "sudo apt install flatpak"),
        ("dnf", "sudo dnf install flatpak"),
        ("pacman", "sudo pacman -S flatpak"),
        ("zypper", "sudo zypper install flatpak"),
        ("apk", "sudo apk add flatpak"),
        ("xbps-install", "sudo xbps-install -S flatpak"),
        ("emerge", "sudo emerge --ask sys-apps/flatpak"),
    ]
    .iter()
    .find(|(c, _)| found(c))
    .map(|(_, cmd)| cmd.to_string())
}

const WHY: &str = "Flathub apps are installed with Flatpak. Setting it up adds the Flatpak \
service and the Flathub store for everyone on this computer.";

const FLATHUB_REMOTE: &str =
    "flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo";

impl App {
    /// If Flatpak is missing, ask to set it up and return true.
    pub(super) fn flatpak_missing(&mut self) -> bool {
        if installed() {
            return false;
        }
        self.flatpak_offer();
        true
    }

    /// "Flatpak isn't installed on this computer", with the way to set it up here.
    pub(super) fn flatpak_offer(&mut self) {
        match setup(self.nixos.is_some()) {
            Setup::Entropy => {
                self.modal = Modal::Confirm {
                    title: "Flatpak isn't installed on this computer".into(),
                    body: format!(
                        "{WHY}\n\nNeeds the admin password and a few minutes while \
                         Entropy_OS rebuilds. app_killer will pause and run:\n\n  {}",
                        entropy_command(true)
                    ),
                    yes: "✔  Set up Flatpak (y)".into(),
                    action: Confirmed::FlatpakSetup,
                };
            }
            Setup::NixOS => self.message(
                "Flatpak isn't installed on this computer",
                format!(
                    "{WHY}\n\nOn NixOS, add this line to /etc/nixos/configuration.nix and \
                     rebuild (sudo nixos-rebuild switch):\n\n  services.flatpak.enable = true;\n\n\
                     Then add Flathub:\n\n  {FLATHUB_REMOTE}"
                ),
            ),
            Setup::Command(cmd) => self.message(
                "Flatpak isn't installed on this computer",
                format!("{WHY}\n\nInstall it with:\n\n  {cmd}\n\nThen add Flathub:\n\n  {FLATHUB_REMOTE}"),
            ),
            Setup::Unknown => self.message(
                "Flatpak isn't installed on this computer",
                format!(
                    "{WHY}\n\nSee flatpak.org/setup for how to install it on this system, \
                     then add Flathub:\n\n  {FLATHUB_REMOTE}"
                ),
            ),
        }
    }

    pub(super) fn flatpak_do_setup(&mut self, on: bool) {
        self.suspend = Some(Suspend::Shell {
            cmd: entropy_command(on),
            title: if on {
                "Set up Flatpak".into()
            } else {
                "Turn off Flatpak".into()
            },
        });
    }

    /// Options › Flatpak: set it up, or (on Entropy_OS) offer to turn it off.
    pub(super) fn flatpak_option(&mut self) {
        if !installed() {
            self.flatpak_offer();
        } else if setup(self.nixos.is_some()) == Setup::Entropy {
            self.modal = Modal::Confirm {
                title: "Turn off Flatpak?".into(),
                body: format!(
                    "Removes the Flatpak service from Entropy_OS (admin password, a few \
                     minutes' rebuild). Apps already installed with Flatpak stay on disk but \
                     won't start until it's back on. app_killer will pause and run:\n\n  {}",
                    entropy_command(false)
                ),
                yes: "✔  Turn it off (y)".into(),
                action: Confirmed::FlatpakOff,
            };
        } else {
            self.message(
                "Flatpak",
                "Flatpak is installed. It is managed by this system's package manager.",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands() {
        assert_eq!(
            entropy_command(true),
            "pkexec entropy-system set flatpak true"
        );
        assert_eq!(
            entropy_command(false),
            "pkexec entropy-system set flatpak false"
        );
        assert_eq!(
            package_command(&|c| c == "pacman").as_deref(),
            Some("sudo pacman -S flatpak")
        );
        // apt comes first when both are found
        assert_eq!(
            package_command(&|c| c == "dnf" || c == "apt").as_deref(),
            Some("sudo apt install flatpak")
        );
        assert_eq!(package_command(&|_| false), None);
    }
}
