@echo off
chcp 65001 >nul
REM WinRazer - one-click build and launch (native WebView2 desktop app).
REM Usage: start-gui.bat                -> real HID device, desktop window
REM        start-gui.bat --simulate     -> simulated mouse
REM        start-gui.bat --tray --no-browser -> background tray only
setlocal
set "ROOT=%~dp0"
set "CARGO_BIN=%USERPROFILE%\.cargo\bin"
set "SELFC=%USERPROFILE%\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"
set "PATH=%CARGO_BIN%;%PATH%"
if exist "%SELFC%" set "LIBRARY_PATH=%SELFC%"

cd /d "%ROOT%"

echo [1/2] Building Leptos UI (WASM)...
pushd ui
call trunk build --release
if errorlevel 1 (echo UI build failed & popd & exit /b 1)
popd

echo [2/2] Building single-file desktop app...
cargo build -p winrazer-server --release
if errorlevel 1 (echo Server build failed & exit /b 1)

echo.
echo Starting WinRazer...
"target\release\winrazer-server.exe" %*
endlocal
