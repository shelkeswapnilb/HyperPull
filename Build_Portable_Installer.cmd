@echo off
setlocal enabledelayedexpansion
cd /d "%~dp0"

echo ====================================================================
echo   HyperPull v12.1.1 - Build Shareable Portable Installer (.exe)
echo ====================================================================

echo [1/4] Stopping any running HyperPull processes...
taskkill /F /IM HyperPull.exe >nul 2>&1
taskkill /F /IM hyperpull-core.exe >nul 2>&1
taskkill /F /IM hyperpull-host.exe >nul 2>&1
timeout /t 1 /nobreak >nul

where cargo >nul 2>&1
if errorlevel 1 (
    echo [ERROR] Rust cargo is not on PATH. Install via: winget install Rustlang.Rustup
    pause
    exit /b 1
)

echo [2/4] Compiling Rust release binaries (core, host, cli with LTO)...
cargo build --release --workspace
if errorlevel 1 (
    echo [ERROR] Cargo release build failed.
    pause
    exit /b 1
)

if not exist "dist" mkdir "dist"

set "CSC=C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
if not exist "%CSC%" set "CSC=C:\Windows\Microsoft.NET\Framework\v4.0.30319\csc.exe"
if not exist "%CSC%" (
    echo [ERROR] .NET Framework 4.x csc.exe not found.
    pause
    exit /b 1
)

echo [3/4] Packaging single portable app dist\HyperPull.exe ^& extension ZIPs...
"%CSC%" /nologo /optimize+ /target:winexe "/win32icon:assets\hyperpull.ico" "/out:dist\HyperPull.exe" ^
    /r:System.Windows.Forms.dll /r:System.Drawing.dll /r:System.dll ^
    "/resource:target\release\hyperpull-core.exe,hyperpull-core.exe" ^
    "/resource:target\release\hyperpull-host.exe,hyperpull-host.exe" ^
    "/resource:target\release\hyperpull-cli.exe,hyperpull-cli.exe" ^
    "/resource:assets\hyperpull.ico,hyperpull.ico" ^
    "tray\HyperPullTray.cs"
if errorlevel 1 (
    echo [ERROR] HyperPull.exe packaging failed.
    pause
    exit /b 1
)

powershell -NoProfile -ExecutionPolicy Bypass -Command "Compress-Archive -Path 'extension\*' -DestinationPath 'dist\extension.zip' -Force; Compress-Archive -Path 'extension-firefox\*' -DestinationPath 'dist\extension-firefox.zip' -Force"
if errorlevel 1 (
    echo [ERROR] Failed to archive browser extensions.
    pause
    exit /b 1
)

echo [4/4] Compiling shareable GUI Portable Installer dist\HyperPull_Portable_Setup_v12.1.1.exe...
"%CSC%" /nologo /optimize+ /target:winexe "/win32icon:assets\hyperpull.ico" "/out:dist\HyperPull_Portable_Setup_v12.1.1.exe" ^
    /r:System.Windows.Forms.dll /r:System.Drawing.dll /r:System.dll ^
    /r:System.IO.Compression.dll /r:System.IO.Compression.FileSystem.dll ^
    "/resource:dist\HyperPull.exe,HyperPull.exe" ^
    "/resource:dist\extension.zip,extension.zip" ^
    "/resource:dist\extension-firefox.zip,extension-firefox.zip" ^
    "/resource:Uninstall_HyperPull.cmd,Uninstall_HyperPull.cmd" ^
    "/resource:assets\hyperpull.ico,hyperpull.ico" ^
    "installer\HyperPullInstaller.cs"
if errorlevel 1 (
    echo [ERROR] Portable Installer compilation failed.
    pause
    exit /b 1
)

del /F /Q "dist\extension.zip" >nul 2>&1
del /F /Q "dist\extension-firefox.zip" >nul 2>&1

echo.
echo ====================================================================
echo   BUILD COMPLETE! Ready to share with anyone:
echo     - Portable Installer: dist\HyperPull_Portable_Setup_v12.1.1.exe
echo     - Portable App Only:  dist\HyperPull.exe
echo ====================================================================
pause
