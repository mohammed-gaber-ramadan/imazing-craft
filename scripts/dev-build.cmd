@echo off
rem The plain `cargo build` Craft Anything runs for Play and checks (target\debug).
setlocal
call "%~dp0build-env.cmd" >nul
if errorlevel 1 exit /b 1
pushd "%~dp0.."
"%STILLPORT_CARGO%" build --frozen
set "STILLPORT_EXIT=%ERRORLEVEL%"
popd
exit /b %STILLPORT_EXIT%
