use std::path::PathBuf;
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    // PATH'te olabilir; yoksa Windows SDK altındaki en güncel sürüm.
    if let Ok(out) = Command::new("rc").arg("/?").output() {
        let _ = out;
        return Some(PathBuf::from("rc"));
    }
    let base = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<PathBuf> = std::fs::read_dir(&base)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions.reverse();
    for version in versions {
        let candidate = version.join("x64").join("rc.exe");
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=icon.ico");
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(windows)]
    {
        let Some(rc) = find_rc() else {
            println!("cargo:warning=rc.exe bulunamadi, exe ikonu gommulmedi");
            return;
        };
        let out_dir = std::env::var("OUT_DIR").unwrap_or_else(|_| ".".to_owned());
        let rc_path = PathBuf::from(&out_dir).join("sideover.rc");
        let res_path = PathBuf::from(&out_dir).join("sideover.res");
        if std::fs::write(&rc_path, "1 ICON \"icon.ico\"\r\n").is_err() {
            return;
        }
        match Command::new(&rc)
            .args(["/nologo", "/fo"])
            .arg(&res_path)
            .arg(&rc_path)
            .status()
        {
            Ok(status) if status.success() => {
                println!("cargo:rustc-link-arg-bins={}", res_path.display());
            }
            other => {
                println!("cargo:warning=rc ikon derlenemedi: {other:?}");
            }
        }
    }
}
