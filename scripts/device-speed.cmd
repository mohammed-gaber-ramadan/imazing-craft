@echo off
rem Hardware check: the app's own export path with previews loading (read-only on the device).
setlocal
call "%~dp0build-env.cmd" >nul
if errorlevel 1 exit /b 1
pushd "%~dp0.."
"%STILLPORT_CARGO%" test --release --frozen --target x86_64-pc-windows-msvc physical_app_export_speed -- --ignored --nocapture
set "STILLPORT_EXIT=%ERRORLEVEL%"
popd
exit /b %STILLPORT_EXIT%
