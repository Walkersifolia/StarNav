use std::{env, path::PathBuf, process::Command};

const ORT_INCLUDE: &str = "third_party/onnxruntime-1.23.2/include";

fn compile_reader() {
    let profile = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let output = profile.ancestors().find(|p|p.ends_with("build")).unwrap().parent().unwrap();
    let directory = output.join("capture");
    std::fs::create_dir_all(&directory).unwrap();
    let csc = PathBuf::from(env::var_os("SystemRoot").unwrap())
        .join(r"Microsoft.NET\Framework64\v4.0.30319\csc.exe");
    let mut command = Command::new(csc);
    command.args(["/nologo", "/target:exe", "/platform:x64", "/optimize+", "/codepage:65001", "/utf8output",
        "/reference:System.Drawing.dll", "/reference:System.Web.Extensions.dll"]);
    command.arg(format!("/out:{}", directory.join("PanelReader.exe").display()));
    for src in ["capture/Frames.cs", "capture/Reader.cs", "native/PanelHost.cs"] {
        println!("cargo:rerun-if-changed={src}");
        command.arg(PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(src.replace('/', "\\")));
    }
    let result=command.output().unwrap();
    if !result.status.success(){
        panic!("无法编译 PanelReader：{}{}",String::from_utf8_lossy(&result.stdout),String::from_utf8_lossy(&result.stderr));
    }
}

fn main() {
    compile_reader();
    let out=PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("StarNav.res");
    let rc=Command::new("rc.exe").args(["/nologo","/fo"]).arg(&out)
        .arg("native/StarNav.rc").status().unwrap();
    if !rc.success(){panic!("无法编译 StarNav 窗口资源");}
    println!("cargo:rustc-link-arg={}",out.display());
    slint_build::compile("ui/navigation.slint").unwrap();
    cc::Build::new().cpp(true).std("c++17").flag_if_supported("/utf-8")
        .include(ORT_INCLUDE)
        .files(["native/window.cpp", "native/canvas.cpp", "native/ocr.cpp", "native/storage.cpp", "native/releases.cpp"])
        .compile("starnav_desktop");
    for lib in ["comctl32", "user32", "gdiplus", "gdi32", "dwmapi", "shell32", "winsqlite3", "winhttp", "wintrust", "crypt32", "bcrypt"] {
        println!("cargo:rustc-link-lib={lib}");
    }
    if std::env::var("PROFILE").unwrap()=="release" {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTUAC:level='requireAdministrator' uiAccess='false'");
    }
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed={ORT_INCLUDE}/onnxruntime_c_api.h");
    println!("cargo:rerun-if-changed={ORT_INCLUDE}/onnxruntime_ep_c_api.h");
}
