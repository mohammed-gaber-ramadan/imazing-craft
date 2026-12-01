@echo off
rem Called by the app's launchers; changes only the calling process environment.
set "STILLPORT_APP=%~dp0.."
for %%I in ("%STILLPORT_APP%") do set "STILLPORT_APP=%%~fI"
set "CARGO_HOME=%STILLPORT_APP%\.build-tools\cargo"
set "RUSTUP_HOME=%STILLPORT_APP%\.build-tools\rustup"
rem Keep the pinned toolchain available when a child runs outside app/.
set "RUSTUP_TOOLCHAIN=1.98.1-x86_64-pc-windows-msvc"
set "CARGO_TARGET_DIR=%STILLPORT_APP%\target"
set "STILLPORT_CARGO=%CARGO_HOME%\bin\cargo.exe"
set "PATH=%CARGO_HOME%\bin;%PATH%"
if not exist "%CARGO_HOME%\bin\cargo.exe" (
    echo Project-local Cargo is missing. See scripts\setup-rust.ps1.
    exit /b 1
)
if defined VCINSTALLDIR goto :verify
set "STILLPORT_VCVARS="
if exist "D:\BuildTools\VS2022\VC\Auxiliary\Build\vcvars64.bat" set "STILLPORT_VCVARS=D:\BuildTools\VS2022\VC\Auxiliary\Build\vcvars64.bat"
if defined STILLPORT_VCVARS goto :load_msvc
set "STILLPORT_VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if not exist "%STILLPORT_VSWHERE%" goto :missing_msvc
for /f "usebackq delims=" %%I in (`"%STILLPORT_VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "STILLPORT_VCVARS=%%I\VC\Auxiliary\Build\vcvars64.bat"
if not defined STILLPORT_VCVARS goto :missing_msvc
:load_msvc
call "%STILLPORT_VCVARS%" >nul
if errorlevel 1 exit /b 1
:verify
where cl.exe >nul 2>nul
if errorlevel 1 goto :missing_msvc
where rc.exe >nul 2>nul
if errorlevel 1 goto :missing_msvc
"%CARGO_HOME%\bin\rustc.exe" --version
if errorlevel 1 exit /b 1
"%STILLPORT_CARGO%" --version
if errorlevel 1 exit /b 1
exit /b 0
:missing_msvc
echo Visual Studio x64 C++ Build Tools and Windows SDK are required.
exit /b 1
