# Security policy

## Supported versions

Only the latest release receives fixes.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's **Report a vulnerability**
button (Security tab → Advisories) on this repository. Expect an acknowledgement
within a week.

## Scope notes

libdock downloads ZIP archives and writes files into a KiCad library folder and
KiCad's `sym-lib-table` / `fp-lib-table`. Reports about path traversal in
archive extraction, unsafe file overwrites, or credential handling (the optional
`LIBDOCK_PASSWORD`) are especially welcome.
