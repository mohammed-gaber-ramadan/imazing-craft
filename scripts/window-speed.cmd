@echo off
rem Hardware check in the real window: exports the largest videos and some photos
rem from the connected iPhone into a temporary folder (the device is only read).
setlocal
set "STILLPORT_SPEED_TEST=%~f1"
if "%~1"=="" set "STILLPORT_SPEED_TEST=%~dp0..\shots\window-speed.json"
if not "%~2"=="" set "STILLPORT_SPEED_VIDEOS=%~2"
start "" /wait "%~dp0..\target\x86_64-pc-windows-msvc\release\stillport.exe"
type "%STILLPORT_SPEED_TEST%"
