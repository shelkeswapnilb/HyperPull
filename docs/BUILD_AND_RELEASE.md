# Build & Release Guide

## 1. Run Automated Verification Suite (102 Tests)

```cmd
Run_Tests.cmd
```

Runs `cargo test --workspace` covering:
* `hyperpull-core`: 94 unit & live mock-HTTP E2E tests (security, SSRF, hook command-injection guard, FTP CRLF guard, aria2c flag-injection guard, Zip-Slip guard, chunk scheduler, SQLite WAL, QR ECC, JSON-RPC, Metalink, Remote ZIP, RSS, storage)
* `hyperpull-cli`: 7 CLI argument & command tests
* `hyperpull-host`: 1 Native Messaging framing test

## 2. Fast Development Build & Launch

```cmd
Build_And_Launch.cmd
```

Compiles release binaries, embeds `hyperpull-core.exe`, `hyperpull-host.exe`, `hyperpull-cli.exe`, and `hyperpull.ico` into a single **`dist\HyperPull.exe`**, updates Desktop & Start Menu shortcuts, syncs extension folders, and launches HyperPull into the System Tray.

## 3. Build Shareable Portable Installer (`.exe`)

```cmd
Build_Portable_Installer.cmd
```

Produces two self-contained executables in `dist\`:
1. **`dist\HyperPull_Portable_Setup_v12.1.1.exe`** — Shareable GUI installer + uninstaller embedding `HyperPull.exe`, Chrome/Edge & Firefox extensions, uninstaller script, and automatic `winget` dependency checks.
2. **`dist\HyperPull.exe`** — Standalone portable app executable (runs directly from any folder).

## 4. Automated GitHub Releases

Pushing a SemVer tag (`git tag v12.0.0 && git push origin v12.0.0`) triggers `.github/workflows/release.yml` on `windows-latest` with `RUSTFLAGS="-D warnings"`, runs all tests, compiles both `HyperPull_Portable_Setup_v12.1.1.exe` and `HyperPull.exe`, packages Chrome/Edge and Firefox extension ZIPs, and publishes them directly to GitHub Releases.
