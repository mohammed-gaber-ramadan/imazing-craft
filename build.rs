use std::path::PathBuf;

// Craft Anything may build without a Visual Studio developer shell on PATH.
fn resource_compiler() -> PathBuf {
    let roots = [
        std::env::var_os("WindowsSdkDir").map(PathBuf::from),
        std::env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join("Windows Kits/10")),
    ];
    for root in roots.into_iter().flatten() {
        let bin = root.join("bin");
        let mut versions: Vec<_> = std::fs::read_dir(&bin)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name();
                let numbers: Option<Vec<u32>> = name
                    .to_str()?
                    .split('.')
                    .map(|part| part.parse().ok())
                    .collect();
                Some((numbers?, entry.path()))
            })
            .collect();
        versions.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, version) in versions {
            let compiler = version.join("x64/rc.exe");
            if compiler.is_file() {
                return compiler;
            }
        }
        let compiler = bin.join("x64/rc.exe");
        if compiler.is_file() {
            return compiler;
        }
    }
    PathBuf::from("rc.exe")
}

fn main() {
    println!("cargo:rerun-if-changed=assets/imazing-craft.ico");
    println!("cargo:rerun-if-changed=assets/windows.rc");
    println!("cargo:rerun-if-env-changed=WindowsSdkDir");
    println!("cargo:rerun-if-env-changed=ProgramFiles(x86)");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let res = out.join("imazing-craft.res");
    // The version shown in Windows file properties comes from Cargo.toml.
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let mut parts: Vec<String> = version
        .split(['.', '-'])
        .take(3)
        .map(|p| p.parse::<u32>().unwrap_or(0).to_string())
        .collect();
    parts.resize(3, "0".into());
    let rc = std::fs::read_to_string(root.join("assets/windows.rc"))
        .unwrap()
        .replace("@VERSION_COMMAS@", &format!("{},0", parts.join(",")))
        .replace("@VERSION@", &version)
        .replace(
            "assets/imazing-craft.ico",
            &root
                .join("assets/imazing-craft.ico")
                .display()
                .to_string()
                .replace('\\', "/"),
        );
    let generated = out.join("windows.rc");
    std::fs::write(&generated, rc).unwrap();
    let status = std::process::Command::new(resource_compiler())
        .current_dir(&root)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg(&generated)
        .status()
        .expect("Windows SDK rc.exe is required to embed the app icon");
    assert!(status.success(), "Windows icon resource compilation failed");
    println!("cargo:rustc-link-arg={}", res.display());
}
