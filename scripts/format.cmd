@echo off
setlocal
call "%~dp0build-env.cmd"
if errorlevel 1 exit /b 1
pushd "%~dp0.."
"%STILLPORT_CARGO%" fmt --all
set "STILLPORT_FORMAT_EXIT=%ERRORLEVEL%"
popd
exit /b %STILLPORT_FORMAT_EXIT%
