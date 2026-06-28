@echo off
rem Build script for local_schedule. Requires Rust (rustup).
setlocal
cd /d "%~dp0"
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
echo.
echo Build OK: target\release\local_schedule.exe
echo Double-click run.bat to launch.
pause
