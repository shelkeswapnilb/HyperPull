@echo off
setlocal
cd /d "%~dp0"

echo ====================================================================
echo   HyperPull v12.0 - Companion Extension Sync (Chrome/Edge + Firefox)
echo ====================================================================

set "APP_DIR=%LOCALAPPDATA%\HyperPull\App"
if exist "%APP_DIR%\extension" (
    echo [1/2] Updating installed Chrome/Edge extension in %APP_DIR%\extension...
    xcopy /E /I /Y /Q "extension" "%APP_DIR%\extension" >nul
)
if exist "%APP_DIR%\extension-firefox" (
    echo [2/2] Updating installed Firefox add-on in %APP_DIR%\extension-firefox...
    xcopy /E /I /Y /Q "extension-firefox" "%APP_DIR%\extension-firefox" >nul
)

echo.
echo [DONE] Extension files updated to v12.0.0!
echo Next steps:
echo   1. Open chrome://extensions (or edge://extensions)
echo   2. Click Reload on "HyperPull Turbo Capture" (confirm version 12.0.0)
echo   3. Click Errors -^> Clear all, then refresh open tabs (F5).
pause
