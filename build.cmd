@echo off
setlocal
pushd "%~dp0"
if errorlevel 1 exit /b 1
call "%~dp0scripts\build-env.cmd"
if errorlevel 1 goto :failed
"%STILLPORT_CARGO%" fmt --all --check
if errorlevel 1 goto :failed
"%STILLPORT_CARGO%" test --frozen --target x86_64-pc-windows-msvc
if errorlevel 1 goto :failed
"%STILLPORT_CARGO%" build --release --frozen --target x86_64-pc-windows-msvc
if errorlevel 1 goto :failed
echo Build and automated tests passed.
popd
exit /b 0
:failed
echo Build failed. See the error above.
popd
exit /b 1
