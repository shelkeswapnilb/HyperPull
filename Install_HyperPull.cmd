@echo off
setlocal enabledelayedexpansion
cd /d "%~dp0"

echo ====================================================================
echo   HyperPull v12.0.1 - One-Click Single-EXE Installer (Zero UAC)
echo ====================================================================

if not exist "dist\HyperPull.exe" (
    echo [INFO] dist\HyperPull.exe not found. Building from source first...
    call "%~dp0Build_And_Launch.cmd"
    if errorlevel 1 (
        echo [ERROR] Build failed. Fix build errors before installing.
        pause
        exit /b 1
    )
)

echo [1/4] Stopping any running HyperPull processes...
taskkill /F /IM HyperPull.exe >nul 2>&1
taskkill /F /IM hyperpull-core.exe >nul 2>&1
taskkill /F /IM hyperpull-host.exe >nul 2>&1
timeout /t 1 /nobreak >nul

set "INSTALL_DIR=%LOCALAPPDATA%\HyperPull\App"
echo [2/4] Installing single HyperPull.exe ^& extensions to %INSTALL_DIR%...
if not exist "%INSTALL_DIR%" mkdir "%INSTALL_DIR%"
if not exist "%INSTALL_DIR%\extension" mkdir "%INSTALL_DIR%\extension"
if not exist "%INSTALL_DIR%\extension-firefox" mkdir "%INSTALL_DIR%\extension-firefox"

copy /Y "dist\HyperPull.exe" "%INSTALL_DIR%\" >nul
copy /Y "Uninstall_HyperPull.cmd" "%INSTALL_DIR%\" >nul
xcopy /E /I /Y /Q "extension" "%INSTALL_DIR%\extension" >nul
xcopy /E /I /Y /Q "extension-firefox" "%INSTALL_DIR%\extension-firefox" >nul

echo [3/4] Creating Desktop ^& Start Menu shortcuts + Add/Remove Programs entry...
"%INSTALL_DIR%\HyperPull.exe" --install-shortcuts

reg.exe add "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull" /v "DisplayName" /t REG_SZ /d "HyperPull Turbo Download Studio" /f >nul
reg.exe add "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull" /v "DisplayVersion" /t REG_SZ /d "12.0.1" /f >nul
reg.exe add "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull" /v "Publisher" /t REG_SZ /d "HyperPull Project" /f >nul
reg.exe add "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull" /v "InstallLocation" /t REG_SZ /d "%INSTALL_DIR%" /f >nul
reg.exe add "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull" /v "DisplayIcon" /t REG_SZ /d "%INSTALL_DIR%\HyperPull.exe,0" /f >nul
reg.exe add "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull" /v "UninstallString" /t REG_SZ /d "\"%INSTALL_DIR%\Uninstall_HyperPull.cmd\"" /f >nul
reg.exe add "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull" /v "NoModify" /t REG_DWORD /d 1 /f >nul
reg.exe add "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull" /v "NoRepair" /t REG_DWORD /d 1 /f >nul

if /I not "%~1"=="--no-startup" (
    reg.exe add "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v "HyperPull" /t REG_SZ /d "\"%INSTALL_DIR%\HyperPull.exe\"" /f >nul
    echo   [OK] Registered Windows Startup auto-launch.
)

echo [4/4] Launching HyperPull v12.0.1...
start "" /D "%INSTALL_DIR%" "%INSTALL_DIR%\HyperPull.exe"
echo.
echo ====================================================================
echo   HyperPull v12.0.1 Single-EXE Installed Successfully!
echo   - Installed EXE:         %INSTALL_DIR%\HyperPull.exe
echo   - Desktop Shortcut:      %USERPROFILE%\Desktop\HyperPull.lnk
echo   - Chrome/Edge Extension: %INSTALL_DIR%\extension
echo   - Firefox Add-on:        %INSTALL_DIR%\extension-firefox
echo ====================================================================
