@echo off
setlocal
pushd "%~dp0.."
call scripts\build-env.cmd
if errorlevel 1 exit /b 1
cargo fmt --all
if errorlevel 1 exit /b 1
cargo test --frozen --target x86_64-pc-windows-msvc
if errorlevel 1 exit /b 1
cargo build --release --frozen --target x86_64-pc-windows-msvc
exit /b %errorlevel%
