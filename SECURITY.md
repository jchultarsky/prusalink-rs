# Security Policy

## Supported versions

Only the latest released minor version receives security fixes while the crate is
pre-1.0.

| Version | Supported |
|---------|-----------|
| 0.3.x   | ✅        |

## Reporting a vulnerability

Please **do not** open a public issue for security problems.

Report privately through GitHub's
[private vulnerability reporting](https://github.com/jchultarsky/prusalink-rs/security/advisories/new).
You should get an acknowledgement within a week. Once a fix is ready, we will publish a
release and a GitHub security advisory crediting you (unless you prefer otherwise).

## Scope notes

PrusaLink is designed for trusted local networks and is normally served over plain HTTP.
Digest authentication protects the password, but not the traffic itself. Do not expose a
printer's PrusaLink port to the internet; use a VPN or an HTTPS reverse proxy instead.
