@echo off
setlocal
cd /d "%~dp0"

echo ====================================================================
echo   HyperPull v12.0.2 - Repository Hygiene ^& Unwanted File Cleaner
echo ====================================================================
echo Cleaning obsolete launchers, unused duplicate icons, and stray zips...

if exist "Launch_HyperPull.bat" (
    del /F /Q "Launch_HyperPull.bat"
    echo   [REMOVED] Launch_HyperPull.bat
)
if exist "assets\hyperpull_icon_4k.png" (
    del /F /Q "assets\hyperpull_icon_4k.png"
    echo   [REMOVED] assets\hyperpull_icon_4k.png (2.1 MB unused master PNG)
)
for %%F in (icon_16.png icon_48.png icon_128.png) do (
    if exist "assets\%%F" (
        del /F /Q "assets\%%F"
        echo   [REMOVED] assets\%%F (unused duplicate)
    )
)
for %%Z in (HyperPull_v*.zip) do (
    del /F /Q "%%Z"
    echo   [REMOVED] %%Z (old archive)
)
for %%D in (hyperpull-core.exe hyperpull-host.exe hyperpull-cli.exe hyperpull.ico) do (
    if exist "dist\%%D" (
        del /F /Q "dist\%%D"
        echo   [REMOVED] dist\%%D (now embedded inside single dist\HyperPull.exe)
    )
)

echo.
echo [DONE] Repository is clean. Run Build_And_Launch.cmd to build single dist\HyperPull.exe.
pause
