# Security policy

## Supported versions

Only the latest release of app_killer gets security fixes.

## Reporting a vulnerability

Please do not open a public issue for security problems.

Report them privately through GitHub instead: go to the
[Security tab](https://github.com/KaijuKiller/app_killer/security) and choose
**Report a vulnerability**. You should get a reply within a week.

Useful things to include:

- the app_killer version (`app_killer --version`) and your distribution
- what you did, what happened, and what you expected
- whether it involves the GitHub installer, self-update, or package removal

## Scope

app_killer runs package-manager commands (apt, dnf, pacman, flatpak, snap and
others) and downloads files from GitHub releases. Issues in how it builds
those commands, verifies downloads (sha256), or writes files under your home
directory are in scope. Bugs in the package managers themselves are not.
