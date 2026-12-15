# Security Policy

## Supported Versions

| Version | Supported |
| :--- | :---: |
| `v2.1.x` (`main`) | Yes |

## Security & Integrity Boundaries

- **No network listeners or telemetry:** `erza-heart`, `erza-ears`, `erza-words`, and `erza-compose` operate purely on local files and stdio with zero outbound API calls.
- **Manual outbox boundary:** Producer tools write atomic, FNV-1a manifest-verified batches to `outbox/` (`OUTBOX-CONTRACT.md`) and never auto-deliver to a live `inbox/`.
- **Zero-SQLite VM core:** `erza-heart --no-default-features` compiles with zero C/SQLite dependencies for minimal attack surface.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, submit a private report via the repository's **Security -> Advisories -> Report a vulnerability** tab on GitHub (`zackruce/erza-heart`).
