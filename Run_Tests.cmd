@echo off
cd /d "%~dp0"
echo ====================================================================
echo   HyperPull v12.0.1 - Running Automated Rust Unit Test Suite
echo ====================================================================
cargo test --workspace
if errorlevel 1 (
    echo [FAIL] One or more unit tests failed.
    pause
    exit /b 1
)
echo [PASS] All HyperPull unit tests passed!
pause
