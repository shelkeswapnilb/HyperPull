# Security Policy

## Architectural Security Controls

HyperPull is engineered as a local-first desktop utility with defense-in-depth protections:

* **Loopback-Only Binding & Session Auth:** The primary engine binds strictly to `127.0.0.1:49217`. Every launch generates a fresh 256-bit CSPRNG Bearer token (`getrandom`) verified in constant time (`subtle::ConstantTimeEq`). The dashboard strips `?token=` from the browser URL bar immediately via `history.replaceState`.
* **DNS Rebinding, CSRF & Header Hardening:** Every API and JSON-RPC request enforces exact `Host: 127.0.0.1:49217` and strict `Origin` allowlisting. Responses include `Content-Security-Policy` (`object-src 'none'; frame-ancestors 'none'`), `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, and `Referrer-Policy: no-referrer`.
* **SSRF & Protocol Guards:** Outbound HTTP, FTP, WebDAV, and webhook targets resolve DNS and block loopback, link-local, RFC 1918 private, and multicast ranges by default (`allow_lan = false`). FTP commands reject CRLF/NUL injection; `aria2c` invocations reject flag-injection targets and pass `--`.
* **Execution & File-System Safety:**
  * Post-download CLI hooks strip all Windows `cmd.exe` shell metacharacters (`& | < > ^ % ! ; \` " ' \r \n \0`) before variable expansion.
  * Live Preview blocks `ShellExecuteW` on executable extensions (`.exe`, `.bat`, `.ps1`, `.lnk`, `.vbs`, `.msi`) via an explicit media/document extension allowlist.
  * Archive extraction rejects Zip-Slip (`../`, drive letters, absolute paths), symbolic link entries, and archives exceeding the 50 GB bomb cap.
  * Local media conversion enforces a strict media-extension allowlist before invoking FFmpeg or deleting sources.
* **Encrypted Secrets & Ephemeral Remote Tokens:** Site credentials, archive passwords, and imported cookies are encrypted with Windows DPAPI (`CryptProtectData`, current-user hardware scope). Optional LAN remote sessions require a rate-limited 6-digit PIN and expire automatically after 24 hours.
* **DOM XSS Prevention:** All dynamic UI renders escape untrusted remote strings via `escHtml()` or assign `.textContent`.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities. Report vulnerabilities privately via GitHub Security Advisories (**Security → Advisories → Report a vulnerability**) with reproduction steps and affected version. We aim to acknowledge reports within 48 hours and release a patch promptly.
