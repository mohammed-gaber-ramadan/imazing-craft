@echo off
setlocal
pushd "%~dp0"
if errorlevel 1 exit /b 1
call "%~dp0scripts\build-env.cmd"
if errorlevel 1 goto :failed
if /i "%~1"=="--check" (
    call "%~dp0build.cmd"
    if errorlevel 1 goto :failed
    popd
    exit /b 0
)
set "STILLPORT_CRAFT=E:\Installed Apps\Craft Anything\craft-anything.exe"
if not exist "%STILLPORT_CRAFT%" (
    echo Craft Anything was not found at "%STILLPORT_CRAFT%".
    goto :failed
)
rem A running instance keeps its old environment even if this launcher has Cargo.
set "STILLPORT_RUNNING="
for /f "tokens=1 delims=," %%I in ('tasklist /fi "imagename eq craft-anything.exe" /fo csv /nh 2^>nul') do if /i "%%~I"=="craft-anything.exe" set "STILLPORT_RUNNING=1"
if defined STILLPORT_RUNNING (
    echo Close all Craft Anything windows, then run this launcher again.
    echo The existing process cannot pick up the local Cargo environment.
    goto :failed
)
echo The new process will inherit the local Cargo and Visual Studio environment.
start "" "%STILLPORT_CRAFT%"
popd
exit /b 0
:failed
popd
exit /b 1
