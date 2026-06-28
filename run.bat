@echo off
rem Launcher for local_schedule. Builds first if needed, then starts the app.

setlocal
cd /d "%~dp0"

set "EXE=target\release\local_schedule.exe"
set "NOTIFIER=target\release\notifier.exe"

if not exist "%EXE%" goto build
if not exist "%NOTIFIER%" goto build
goto launch

:build
echo Build not found. Running cargo build --release ...
where cargo >nul 2>&1
if errorlevel 1 (
    echo [ERROR] cargo not found. Install Rust from https://rustup.rs/
    pause
    exit /b 1
)
cargo build --release
if errorlevel 1 (
    echo [ERROR] Build failed.
    pause
    exit /b 1
)

:launch
start "" "%EXE%"
exit /b 0
