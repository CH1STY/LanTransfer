@echo off
setlocal
cd /d "%~dp0"
if exist "dist\rust\LANTransfer.exe" (
    start "" "dist\rust\LANTransfer.exe"
    exit /b
)
echo Building the Rust app. Rust and a Windows C/C++ build toolchain are required.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Build-Rust.ps1"
if errorlevel 1 pause
if exist "dist\rust\LANTransfer.exe" start "" "dist\rust\LANTransfer.exe"
