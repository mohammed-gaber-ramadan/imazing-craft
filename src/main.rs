#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod albums;
mod backups;
mod branding;
mod export;
mod export_options;
mod guide;
mod install;
mod manifest;
mod media_tools;
mod model;
mod preferences;
mod preview;
#[cfg(windows)]
mod probe;
mod sample;
mod source;
mod stream;
mod ui;
use eframe::egui;
use std::path::PathBuf;
/// The release version, from Cargo.toml (also embedded in the Windows file properties).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(
            windows::core::w!("iMazingCraft.Desktop"),
        );
    }
    // Setup and uninstall (see install.rs) run before anything else and never open the app.
    {
        let all: Vec<String> = std::env::args().skip(1).collect();
        let silent = all
            .iter()
            .any(|a| a.eq_ignore_ascii_case("/S") || a == "--silent");
        if all.iter().any(|a| a == "--uninstall") {
            std::process::exit(install::run_uninstall(silent));
        }
        let test_dir = all
            .iter()
            .position(|a| a == "--install-test-dir")
            .and_then(|i| all.get(i + 1))
            .map(PathBuf::from);
        if all.iter().any(|a| a == "--install") || test_dir.is_some() || install::is_setup_program()
        {
            std::process::exit(install::run_setup(install::Options { silent, test_dir }));
        }
    }
    let mut screenshot: Option<PathBuf> = None;
    let mut sample = false;
    let mut capture_scene = None;
    let mut diagnostic = false;
    let mut settings_check = None;
    let mut verify_device: Option<PathBuf> = None;
    let mut verify_video = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--screenshot" => {
                screenshot = args.next().map(PathBuf::from);
                if screenshot.is_none() {
                    eprintln!("--screenshot requires a PNG filename");
                    std::process::exit(2);
                }
            }
            "--version" => {
                println!("iMazing Craft {VERSION}");
                return Ok(());
            }
            "--sample" => sample = true,
            "--capture-scene" => capture_scene = args.next(),
            "--diagnose" => diagnostic = true,
            "--verify-preferences" => {
                settings_check = Some((args.next(), args.next(), args.next()));
            }
            "--verify-device-export" => verify_device = args.next().map(PathBuf::from),
            "--probe-device" => {
                let report = args
                    .next()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| "probe.json".into());
                #[cfg(windows)]
                {
                    if let Err(e) = probe::run(&report) {
                        let _ =
                            std::fs::write(&report, serde_json::json!({ "error": e }).to_string());
                    }
                }
                return Ok(());
            }
            "--verify-device-video" => {
                verify_video = true;
                verify_device = args.next().map(PathBuf::from);
            }
            _ => {
                eprintln!("Usage: stillport [--sample] [--diagnose] [--screenshot picture.png]");
                std::process::exit(2);
            }
        }
    }
    if let Some((Some(theme), Some(language), Some(report))) = settings_check {
        let theme = match theme.as_str() {
            "Light" => preferences::Theme::Light,
            "Dark" => preferences::Theme::Dark,
            "System" => preferences::Theme::System,
            _ => std::process::exit(2),
        };
        let prefs = preferences::Preferences {
            theme,
            arabic: language == "ar",
            ..Default::default()
        };
        if prefs.save().is_err() {
            std::process::exit(1);
        }
        let loaded = preferences::Preferences::load();
        std::fs::write(report, serde_json::to_vec_pretty(&loaded).unwrap()).unwrap();
        return Ok(());
    }
    if let Some(destination) = verify_device {
        let result = (|| -> Result<serde_json::Value, String> {
            let devices = source::devices()?;
            let device = devices.first().ok_or("No Apple device connected")?;
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let items = source::device_media(device, &cancel)?;
            let item = if verify_video {
                items
                    .iter()
                    .filter(|m| m.kind == model::Kind::Video && m.size.is_some_and(|n| n > 0))
                    .min_by_key(|m| m.size)
                    .cloned()
                    .ok_or("No device video available")?
            } else {
                items
                    .iter()
                    .find(|m| m.name.eq_ignore_ascii_case("EJDJ9834.JPG"))
                    .or_else(|| {
                        items.iter().find(|m| {
                            m.name.to_ascii_lowercase().ends_with(".jpg")
                                && m.size.is_some_and(|n| n > 0 && n < 8 * 1024 * 1024)
                        })
                    })
                    .cloned()
                    .ok_or("No JPEG available")?
            };
            let video_preview = items
                .iter()
                .find(|m| m.kind == model::Kind::Video)
                .map(|video| {
                    source::thumbnail(video)
                        .and_then(|data| {
                            image::load_from_memory(&data)
                                .map(|i| [i.width() as usize, i.height() as usize])
                                .map_err(|e| e.to_string())
                        })
                        .or_else(|_| source::shell_thumbnail(video).map(|i| i.size))
                });
            let preview = source::thumbnail(&item).and_then(|data| {
                image::load_from_memory(&data)
                    .map(|i| [i.width(), i.height()])
                    .map_err(|e| e.to_string())
            });
            std::fs::create_dir_all(&destination).map_err(|e| e.to_string())?;
            let selected = std::collections::HashSet::from([item.key.clone()]);
            let companions = model::include_companions(&items, &selected);
            let run = export::export(
                companions,
                destination.clone(),
                export::Mode::Selected,
                cancel,
                |_| {},
            );
            let result = serde_json::json!({"device":device.name,"media_count":items.len(),"native_album_items":items.iter().filter(|m|!m.albums.is_empty()).count(),"thumbnail":preview,"video_thumbnail":video_preview,"outcomes":run.outcomes,"independent_original_comparison":false});
            std::fs::write(
                destination.join("device-check.json"),
                serde_json::to_vec_pretty(&result).unwrap(),
            )
            .map_err(|e| e.to_string())?;
            Ok(result)
        })();
        println!("{}", serde_json::to_string_pretty(&result).unwrap());
        return Ok(());
    }
    if diagnostic {
        let result = source::devices();
        let value = match result {
            Ok(devices) => {
                serde_json::json!({"adapter":"Windows Portable Devices (read only)","devices":devices.iter().map(|d|serde_json::json!({"id":d.id,"name":d.name,"manufacturer":d.manufacturer})).collect::<Vec<_>>(),"physical_workflows_verified":false})
            }
            Err(e) => serde_json::json!({"adapter_error":e,"physical_workflows_verified":false}),
        };
        println!("{value}");
        return Ok(());
    }
    let capture = screenshot.is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(format!(
            "iMazing Craft {VERSION} — your media, close to home"
        ))
        .with_icon(branding::icon())
        .with_inner_size(
            if capture_scene
                .as_ref()
                .is_some_and(|s| s.contains("compact"))
            {
                [920., 640.]
            } else {
                [1320., 860.]
            },
        )
        .with_min_inner_size([920., 640.])
        .with_active(!capture);
    #[cfg(windows)]
    if capture {
        viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    let mut options = options;
    #[cfg(target_os = "macos")]
    if capture {
        use eframe::winit::platform::macos::EventLoopBuilderExtMacOS;
        options.event_loop_builder = Some(Box::new(|builder| {
            builder.with_activate_ignoring_other_apps(false);
        }));
    }
    // Screenshot mode shows the ordinary initial state unless --sample was explicitly supplied.
    eframe::run_native(
        "iMazing Craft",
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::Stillport::new(
                cc,
                screenshot,
                sample,
                capture_scene,
            )))
        }),
    )
}
