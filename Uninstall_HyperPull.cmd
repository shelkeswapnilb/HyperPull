@echo off
setlocal
echo ====================================================================
echo   HyperPull - Clean Uninstaller (Your Downloaded Files Stay Safe!)
echo ====================================================================

echo [1/4] Stopping HyperPull processes...
taskkill /F /IM HyperPull.exe >nul 2>&1
taskkill /F /IM hyperpull-core.exe >nul 2>&1
taskkill /F /IM hyperpull-host.exe >nul 2>&1
timeout /t 1 /nobreak >nul

set "INSTALL_DIR=%LOCALAPPDATA%\HyperPull\App"

echo [2/4] Removing Start Menu ^& Desktop shortcuts...
if exist "%INSTALL_DIR%\HyperPull.exe" (
    "%INSTALL_DIR%\HyperPull.exe" --uninstall-shortcuts >nul 2>&1
)
del /F /Q "%APPDATA%\Microsoft\Windows\Start Menu\Programs\HyperPull.lnk" >nul 2>&1
del /F /Q "%USERPROFILE%\Desktop\HyperPull.lnk" >nul 2>&1

echo [3/4] Cleaning Registry keys (Startup, Add/Remove Programs, Browser Bridges)...
reg.exe delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v "HyperPull" /f >nul 2>&1
reg.exe delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HyperPull" /f >nul 2>&1
reg.exe delete "HKCU\Software\Google\Chrome\NativeMessagingHosts\io.hyperpull.bridge" /f >nul 2>&1
reg.exe delete "HKCU\Software\Microsoft\Edge\NativeMessagingHosts\io.hyperpull.bridge" /f >nul 2>&1
reg.exe delete "HKCU\Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\io.hyperpull.bridge" /f >nul 2>&1
reg.exe delete "HKCU\Software\Mozilla\NativeMessagingHosts\io.hyperpull.bridge" /f >nul 2>&1

echo [4/4] Removing application binaries in %INSTALL_DIR%...
if /I "%~dp0"=="%INSTALL_DIR%\" (
    start "" /B cmd.exe /C "timeout /t 2 /nobreak >nul & rmdir /S /Q \"%INSTALL_DIR%\""
) else (
    if exist "%INSTALL_DIR%" rmdir /S /Q "%INSTALL_DIR%"
)

echo.
echo HyperPull has been uninstalled cleanly.
echo Note: Your downloaded files in %USERPROFILE%\Downloads\HyperPull were NOT deleted.
pause
