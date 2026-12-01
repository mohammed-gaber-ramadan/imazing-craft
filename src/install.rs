//! Per-user setup and uninstall, built into the app itself.
//!
//! The setup program is this same executable named `…Setup….exe`. It copies itself to
//! `%LOCALAPPDATA%\Programs\iMazing Craft\iMazingCraft.exe`, adds Start menu and desktop
//! shortcuts and registers an uninstaller in Settings > Apps for the current user only
//! (no administrator rights, nothing outside the user's profile). Uninstall removes those
//! again; preferences and export history under `%LOCALAPPDATA%\Stillport` are kept.
use crate::VERSION;
use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
};

const PRODUCT: &str = "iMazing Craft";
const EXE: &str = "iMazingCraft.exe";
const UNINSTALL_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\iMazingCraft";
const LICENSE: &str = include_str!("../LICENSE");
const NOTICES: &str = include_str!("../assets/THIRD-PARTY-NOTICES.txt");

pub struct Options {
    pub silent: bool,
    /// Install somewhere else and skip shortcuts and Settings > Apps (used by release checks).
    pub test_dir: Option<PathBuf>,
}

/// True when this executable was started as the setup program.
pub fn is_setup_program() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
        .is_some_and(|s| s.contains("setup"))
}

pub fn default_dir() -> io::Result<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|p| PathBuf::from(p).join("Programs").join(PRODUCT))
        .ok_or_else(|| {
            io::Error::other("The Windows local application data folder is unavailable.")
        })
}

fn ask(title: &str, text: &str) -> bool {
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(text)
        .set_level(rfd::MessageLevel::Info)
        .set_buttons(rfd::MessageButtons::YesNo)
        .show()
        == rfd::MessageDialogResult::Yes
}

fn tell(title: &str, text: &str, error: bool) {
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(text)
        .set_level(if error {
            rfd::MessageLevel::Error
        } else {
            rfd::MessageLevel::Info
        })
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

pub fn run_setup(options: Options) -> i32 {
    let title = format!("{PRODUCT} {VERSION} Setup");
    let dir = match options.test_dir.clone().map(Ok).unwrap_or_else(default_dir) {
        Ok(d) => d,
        Err(e) => {
            if !options.silent {
                tell(&title, &e.to_string(), true);
            }
            return 1;
        }
    };
    if !options.silent
        && !ask(
            &title,
            &format!(
                "Install {PRODUCT} {VERSION} for this Windows user?\n\n\
                 It will be placed in:\n{}\n\n\
                 Start menu and desktop shortcuts are added, and it can be removed later from \
                 Settings > Apps. No administrator rights are needed.\n\n\
                 Apple device support (Apple Devices or iTunes from the Microsoft Store) is \
                 installed separately if Windows doesn't show your iPhone.",
                dir.display()
            ),
        )
    {
        return 2;
    }
    match install(&dir, options.test_dir.is_none()) {
        Ok(exe) => {
            if !options.silent
                && ask(
                    &title,
                    &format!("{PRODUCT} {VERSION} is installed.\n\nOpen it now?"),
                )
            {
                let _ = Command::new(&exe).current_dir(&dir).spawn();
            }
            0
        }
        Err(e) => {
            if !options.silent {
                tell(&title, &format!("Setup could not finish: {e}"), true);
            } else {
                eprintln!("Setup could not finish: {e}");
            }
            1
        }
    }
}

fn install(dir: &Path, register: bool) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let target = dir.join(EXE);
    let me = std::env::current_exe()?;
    if me.canonicalize().ok() != target.canonicalize().ok() {
        // Replace through a temporary name so a failed copy never leaves half a program.
        let staging = dir.join(format!("{EXE}.new"));
        std::fs::copy(&me, &staging)?;
        if let Err(e) = std::fs::rename(&staging, &target) {
            let _ = std::fs::remove_file(&staging);
            return Err(io::Error::other(format!(
                "{e}. Close {PRODUCT} if it is open, then run setup again."
            )));
        }
    }
    std::fs::write(dir.join("LICENSE.txt"), LICENSE)?;
    std::fs::write(dir.join("THIRD-PARTY-NOTICES.txt"), NOTICES)?;
    if register {
        for link in shortcut_paths()? {
            if let Some(parent) = link.parent() {
                std::fs::create_dir_all(parent)?;
            }
            shortcut(&link, &target, dir)?;
        }
        let size_kb = std::fs::metadata(&target)
            .map(|m| m.len() / 1024)
            .unwrap_or(0);
        let exe = target.display().to_string();
        for (name, kind, value) in [
            ("DisplayName", "REG_SZ", PRODUCT.to_string()),
            ("DisplayVersion", "REG_SZ", VERSION.to_string()),
            ("Publisher", "REG_SZ", PRODUCT.to_string()),
            ("DisplayIcon", "REG_SZ", exe.clone()),
            ("InstallLocation", "REG_SZ", dir.display().to_string()),
            (
                "UninstallString",
                "REG_SZ",
                format!("\"{exe}\" --uninstall"),
            ),
            (
                "QuietUninstallString",
                "REG_SZ",
                format!("\"{exe}\" --uninstall /S"),
            ),
            ("NoModify", "REG_DWORD", "1".into()),
            ("NoRepair", "REG_DWORD", "1".into()),
            ("EstimatedSize", "REG_DWORD", size_kb.to_string()),
        ] {
            reg(&[
                "add",
                UNINSTALL_KEY,
                "/v",
                name,
                "/t",
                kind,
                "/d",
                &value,
                "/f",
            ])?;
        }
    }
    Ok(target)
}

pub fn run_uninstall(silent: bool) -> i32 {
    let title = format!("Uninstall {PRODUCT}");
    if !silent
        && !ask(
            &title,
            &format!(
                "Remove {PRODUCT} {VERSION} from this PC?\n\n\
                 Your exported photos and videos are not touched. Settings and export history \
                 in %LOCALAPPDATA%\\Stillport are kept."
            ),
        )
    {
        return 2;
    }
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    if let Ok(links) = shortcut_paths() {
        for link in links {
            let _ = std::fs::remove_file(link);
        }
    }
    let _ = reg(&["delete", UNINSTALL_KEY, "/f"]);
    // Only remove a folder that holds this program, and only after it has exited.
    if let Some(dir) = dir.filter(|d| d.join(EXE).is_file()) {
        let _ = std::fs::remove_file(dir.join("LICENSE.txt"));
        let _ = std::fs::remove_file(dir.join("THIRD-PARTY-NOTICES.txt"));
        hidden(Command::new("cmd").args([
            "/d",
            "/c",
            &format!(
                "ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" & rmdir \"{}\"",
                dir.join(EXE).display(),
                dir.display()
            ),
        ]))
        .spawn()
        .ok();
    }
    if !silent {
        tell(&title, &format!("{PRODUCT} was removed."), false);
    }
    0
}

fn shortcut_paths() -> io::Result<Vec<PathBuf>> {
    let roaming = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| {
            io::Error::other("The Windows roaming application data folder is unavailable.")
        })?;
    let mut links = vec![roaming
        .join(r"Microsoft\Windows\Start Menu\Programs")
        .join(format!("{PRODUCT}.lnk"))];
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let desktop = PathBuf::from(profile).join("Desktop");
        if desktop.is_dir() {
            links.push(desktop.join(format!("{PRODUCT}.lnk")));
        }
    }
    Ok(links)
}

fn hidden(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

fn reg(args: &[&str]) -> io::Result<()> {
    let status = hidden(&mut Command::new("reg")).args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Windows could not update the Settings > Apps entry ({status})."
        )))
    }
}

#[cfg(windows)]
fn shortcut(link: &Path, target: &Path, dir: &Path) -> io::Result<()> {
    use windows::{
        core::{Interface, HSTRING},
        Win32::{
            System::Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile,
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
            },
            UI::Shell::{IShellLinkW, ShellLink},
        },
    };
    unsafe {
        let initialised = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| -> windows::core::Result<()> {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shell.SetPath(&HSTRING::from(target.as_os_str()))?;
            shell.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
            shell.SetIconLocation(&HSTRING::from(target.as_os_str()), 0)?;
            shell.SetDescription(&HSTRING::from(
                "Browse and export iPhone and iPad photos and videos",
            ))?;
            let file: IPersistFile = shell.cast()?;
            file.Save(&HSTRING::from(link.as_os_str()), true)
        })();
        if initialised {
            CoUninitialize();
        }
        result.map_err(|e| io::Error::other(format!("Could not create a shortcut: {e}")))
    }
}

#[cfg(not(windows))]
fn shortcut(_: &Path, _: &Path, _: &Path) -> io::Result<()> {
    Err(io::Error::other("Setup requires Windows."))
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_install_copies_program_and_notices_without_registering() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("Programs").join("iMazing Craft");
        let exe = super::install(&target, false).unwrap();
        assert!(exe.is_file());
        assert!(target.join("LICENSE.txt").is_file());
        assert!(
            std::fs::read_to_string(target.join("THIRD-PARTY-NOTICES.txt"))
                .unwrap()
                .contains("eframe")
        );
    }
}
