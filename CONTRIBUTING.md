# Contributing to HyperPull

Thank you for helping improve HyperPull!

## Development Standards

1. **Rust Zero-Warning Gate:** All workspace crates must pass `RUSTFLAGS="-D warnings" cargo test --workspace` with zero warnings and zero test failures.
2. **Strict C# 5.0 Compatibility:** `tray/HyperPullTray.cs` and `installer/HyperPullInstaller.cs` are compiled with Windows' built-in `.NET Framework 4.x csc.exe`. Do **not** use C# 6+ syntax (`$"..."`, `?.`, `=>` expression-bodied members, `out var`, `nameof()`).
3. **Sanzo Wada UI Governance:** Follow the rules in `ui/design-system.html` — `1px` hairlines, zero `box-shadow` drop shadows, zero neon gradients, WCAG AA/AAA contrast, `tabular-nums` on dynamic metrics, and `flex-shrink: 0` on sidebar items.
4. **No Personal Data or Binaries in Git:** Never commit `.exe`, `.zip`, `.db`, `.token`, cookies, or personal file paths.

## Pull Request Checklist

- [ ] `Run_Tests.cmd` passes (100% green)
- [ ] `Build_Portable_Installer.cmd` succeeds cleanly on Windows
- [ ] New security-sensitive paths include unit tests
- [ ] UI changes verified in both **Warm Paper (Light)** and **Deep Indigo (Dark)** themes
