@echo off
setlocal enabledelayedexpansion
cd /d "%~dp0"

echo ====================================================================
echo   HyperPull v12.1.0 - Single-EXE Build, Desktop Shortcut ^& Launch
echo ====================================================================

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

echo [1/4] Compiling Rust Engine, Native Host ^& CLI (release + LTO)...
cargo build --release
if errorlevel 1 (
    echo [ERROR] Cargo build failed.
    pause
    exit /b 1
)

echo [2/4] Packaging SINGLE self-contained dist\HyperPull.exe...
if not exist "dist" mkdir "dist"
taskkill /F /IM hyperpull-host.exe >nul 2>&1

set "CSC=C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
if not exist "%CSC%" set "CSC=C:\Windows\Microsoft.NET\Framework\v4.0.30319\csc.exe"
if not exist "%CSC%" (
    echo [ERROR] .NET csc.exe compiler not found.
    pause
    exit /b 1
)

"%CSC%" /nologo /optimize+ /target:winexe "/win32icon:assets\hyperpull.ico" "/out:dist\HyperPull.exe" ^
    /r:System.Windows.Forms.dll /r:System.Drawing.dll /r:System.dll ^
    "/resource:target\release\hyperpull-core.exe,hyperpull-core.exe" ^
    "/resource:target\release\hyperpull-host.exe,hyperpull-host.exe" ^
    "/resource:target\release\hyperpull-cli.exe,hyperpull-cli.exe" ^
    "/resource:assets\hyperpull.ico,hyperpull.ico" ^
    "tray\HyperPullTray.cs"
if errorlevel 1 (
    echo [ERROR] Single-EXE packaging failed.
    pause
    exit /b 1
)

del /F /Q "dist\hyperpull-core.exe" >nul 2>&1
del /F /Q "dist\hyperpull-host.exe" >nul 2>&1
del /F /Q "dist\hyperpull-cli.exe" >nul 2>&1
del /F /Q "dist\hyperpull.ico" >nul 2>&1

echo [3/4] Creating Desktop ^& Start Menu shortcuts + syncing browser extensions...
"%~dp0dist\HyperPull.exe" --install-shortcuts

if exist "%LOCALAPPDATA%\HyperPull\App\extension" (
    xcopy /E /I /Y /Q "extension" "%LOCALAPPDATA%\HyperPull\App\extension" >nul
)
if exist "%LOCALAPPDATA%\HyperPull\App\extension-firefox" (
    xcopy /E /I /Y /Q "extension-firefox" "%LOCALAPPDATA%\HyperPull\App\extension-firefox" >nul
)

echo [4/4] Launching single-EXE HyperPull v12.1.0 into Windows System Tray...
start "" /D "%~dp0dist" "%~dp0dist\HyperPull.exe"
echo DONE! Desktop shortcut created and single dist\HyperPull.exe is running in your System Tray.
