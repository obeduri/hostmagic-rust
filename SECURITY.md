# Security Policy

## Supported Versions

Security updates are provided for the latest `1.x` release line.

| Version | Supported |
| --- | --- |
| 1.2.x | Yes |
| < 1.2.0 | No |

## Security Model & Privilege Boundaries

Hostmagic is a local development tool that interacts with privileged OS surfaces:
- **Loopback Binding:** The reverse proxy, OAuth callback bridge, and desktop IPC control server bind strictly to loopback interfaces (`127.0.0.1`).
- **System `hosts` Synchronization:** Edits are scoped to `# BEGIN hostmagic:<project>` ... `# END hostmagic:<project>` blocks with automatic backup creation prior to elevated writes (`RunAs` UAC on Windows, `osascript`/`sudo` on macOS, `pkexec`/`sudo` on Linux).
- **Port `80` Access:** Uses `setcap 'cap_net_bind_service=+ep'` on Linux or a transient `pfctl` loopback anchor (`com.hostmagic`) on macOS rather than running the desktop GUI permanently as `root`.
- **Environment Isolation:** Service environment variables (including `PORT` and OAuth URLs) are injected in memory into spawned child processes without modifying project `.env` files on disk.

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub issues.

Instead, report them privately via [GitHub Security Advisories](https://github.com/obeduri/hostmagic-rust/security/advisories/new) or email the maintainer (`enobe220@gmail.com`) with:
- A description of the issue and affected component (`hostmagic-core`, `hostmagic-app`, `hostmagic-cli`, or packaging scripts)
- Steps to reproduce or a minimal proof of concept
- Affected OS and version (`hm --version`)

You should receive an acknowledgment within 72 hours, and we will coordinate disclosure once a fix is ready.
