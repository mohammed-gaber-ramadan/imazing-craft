@echo off
rem Quick release build without the test pass (developer convenience).
setlocal
call "%~dp0build-env.cmd" >nul
if errorlevel 1 exit /b 1
pushd "%~dp0.."
"%STILLPORT_CARGO%" fmt --all
"%STILLPORT_CARGO%" build --release --frozen --target x86_64-pc-windows-msvc
set "STILLPORT_EXIT=%ERRORLEVEL%"
popd
exit /b %STILLPORT_EXIT%
