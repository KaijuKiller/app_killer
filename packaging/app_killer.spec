# Build an RPM from source (Fedora / openSUSE on a Pi):
#   rpmbuild -ta app_killer-0.5.0-source.tar.gz
Name:           app_killer
Version:        0.5.0
Release:        1%{?dist}
Summary:        Terminal application browser for native packages, Flatpaks, AppImages and Snaps
License:        MIT OR Apache-2.0
URL:            https://github.com/KaijuKiller/app_killer
Source0:        https://github.com/KaijuKiller/app_killer/releases/download/v%{version}/app_killer-%{version}-source.tar.gz
BuildRequires:  cargo
Recommends:     flatpak
Suggests:       man-db curl

%description
app_killer shows every installed application in a grid with logos and
package-type badges, and lets you launch, update, uninstall and install apps,
including drag-and-drop Flatpak installs, optional Flathub browsing and
updates from GitHub releases.

%global debug_package %{nil}

%prep
%setup -q -n app_killer-%{version}

%build
cargo build --release --locked
cp packaging/RUST-STD-LICENSES.html .

%install
install -Dm755 target/release/app_killer %{buildroot}%{_bindir}/app_killer
install -Dm644 packaging/app_killer.desktop %{buildroot}%{_datadir}/applications/app_killer.desktop
install -Dm644 packaging/app_killer.1 %{buildroot}%{_mandir}/man1/app_killer.1
install -Dm644 packaging/app_killer.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/app_killer.svg

%files
%license LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.md RUST-STD-LICENSES.html
%doc README.md CHANGELOG.md
%{_bindir}/app_killer
%{_datadir}/applications/app_killer.desktop
%{_mandir}/man1/app_killer.1*
%{_datadir}/icons/hicolor/scalable/apps/app_killer.svg
