//! `cargo xtask android`: the Android app. The Rust app (crates/app, built
//! through crates/android as libbabutela.so) goes into the APK made by
//! Gradle in crates/android/apk, which only adds the small Java side
//! (MainActivity) and the manifest. The result is build/android/Babu Tela.apk.
//!
//! What it needs, found on its own: the Android SDK (ANDROID_HOME) with an
//! NDK in it, a JDK (JAVA_HOME, or a jdk-* folder next to the SDK), Gradle
//! (on PATH, or a gradle-* folder next to the SDK), and the Rust targets
//! (`rustup target add aarch64-linux-android x86_64-linux-android`). CMake
//! and Ninja come from the Visual Studio Build Tools, as for Windows.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::tools::{cargo, output, path_with_cmake, root, run};
use crate::{Result, fail};

/// The oldest Android the app runs on (8.0): AAudio, which the calls' sound
/// goes through, came in this one.
const API: u32 = 26;

/// The phone's (ARM) and the emulator's (x86_64) processors.
const TARGETS: [(&str, &str); 2] = [
    ("aarch64-linux-android", "arm64-v8a"),
    ("x86_64-linux-android", "x86_64"),
];

const HELP: &str = "\
Uso: cargo xtask android [--emulador | --celular] [--instalar] [--publicar]

  Gera build/android/Babu Tela.apk, para celulares (ARM) e para o emulador
  (x86_64).

  --emulador   só para o emulador (mais rápido de compilar)
  --celular    só para celulares
  --instalar   instala no aparelho conectado (ou no emulador aberto) pelo
               adb e abre o app
  --publicar   publica o APK (celular e emulador) na release \"android\" do
               GitHub do repositório origin: os apps instalados se
               atualizam sozinhos a partir dela
";

pub fn run_cmd(args: &[String]) -> Result {
    let mut targets: Vec<(&str, &str)> = TARGETS.to_vec();
    let mut install = false;
    let mut publish = false;
    for a in args {
        match a.as_str() {
            "--emulador" => targets.retain(|(_, abi)| *abi == "x86_64"),
            "--celular" => targets.retain(|(_, abi)| *abi == "arm64-v8a"),
            "--instalar" => install = true,
            "--publicar" => publish = true,
            "-h" | "--help" | "ajuda" => {
                print!("{HELP}");
                return Ok(());
            }
            other => fail!("opção desconhecida: {other}\n\n{HELP}"),
        }
    }
    if publish && targets.len() != TARGETS.len() {
        fail!("--publicar leva o APK inteiro (celular e emulador): tire --emulador/--celular.");
    }
    let sdk = sdk()?;
    let ndk = ndk(&sdk)?;
    let java = java_home(&sdk)?;
    let gradle = gradle(&sdk)?;
    let path = path_with_ninja()?;
    let version = env!("CARGO_PKG_VERSION");
    // Where the app looks for its updates, and which build this is: the
    // one published for this version (a local build is the same build),
    // or the next one when publishing.
    let repo = github_repo();
    let published = repo.as_deref().and_then(published_build);
    let build = match published {
        Some((v, b)) if v == version => b + u64::from(publish),
        _ => u64::from(publish),
    };
    if publish && repo.is_none() {
        fail!("--publicar precisa do remoto git \"origin\" no GitHub.");
    }
    let keystore = keystore(&java)?;
    let apk_dir = root().join("crates/android/apk");
    let libs = apk_dir.join("app/src/main/jniLibs");
    let _ = std::fs::remove_dir_all(&libs);

    let bin = ndk.join("toolchains/llvm/prebuilt/windows-x86_64/bin");
    for (target, abi) in &targets {
        println!("== libbabutela.so para {abi}");
        let under = target.replace('-', "_");
        let upper = under.to_uppercase();
        let clang = bin.join(format!("{target}{API}-clang.cmd"));
        let mut cmd = cargo();
        match &repo {
            Some(r) => cmd.env("BABUTELA_APK_REPO", r),
            None => cmd.env_remove("BABUTELA_APK_REPO"),
        };
        cmd.current_dir(root())
            .env("PATH", &path)
            .env("ANDROID_NDK_HOME", &ndk)
            .env("ANDROID_NDK_ROOT", &ndk)
            .env("ANDROID_NDK", &ndk)
            .env("ANDROID_PLATFORM", API.to_string())
            .env("CMAKE_GENERATOR", "Ninja")
            .env(format!("CC_{under}"), &clang)
            .env(
                format!("CXX_{under}"),
                bin.join(format!("{target}{API}-clang++.cmd")),
            )
            .env(format!("AR_{under}"), bin.join("llvm-ar.exe"))
            .env(format!("CARGO_TARGET_{upper}_LINKER"), &clang)
            .env(
                format!("CMAKE_TOOLCHAIN_FILE_{under}"),
                ndk.join("build/cmake/android.toolchain.cmake"),
            )
            .args([
                "build",
                "--release",
                "--locked",
                "-p",
                "babutela-android",
                "--target",
                target,
            ]);
        run(&mut cmd, &format!("a biblioteca para {abi}"))?;
        let so = root().join(format!("target/{target}/release/libbabutela.so"));
        let dest = libs.join(abi);
        std::fs::create_dir_all(&dest)?;
        std::fs::copy(&so, dest.join("libbabutela.so"))
            .map_err(|e| format!("copiando {}: {e}", so.display()))?;
        // The C++ runtime the codecs written in C++ (OpenH264) link to.
        let cxx = ndk.join(format!(
            "toolchains/llvm/prebuilt/windows-x86_64/sysroot/usr/lib/{target}/libc++_shared.so"
        ));
        std::fs::copy(&cxx, dest.join("libc++_shared.so"))
            .map_err(|e| format!("copiando {}: {e}", cxx.display()))?;
    }

    firebase(&apk_dir)?;
    println!("== APK {version} (build {build})");
    let mut cmd = Command::new(&gradle);
    cmd.current_dir(&apk_dir)
        .env("JAVA_HOME", &java)
        .env("ANDROID_HOME", &sdk)
        .args([
            "--no-daemon",
            "-q",
            "assembleRelease",
            &format!("-PbabuVersion={version}"),
            &format!("-PbabuBuild={build}"),
            &format!(
                "-PbabuKeystore={}",
                keystore.display().to_string().replace('\\', "/")
            ),
            &format!("-PbabuKeystorePass={KEYSTORE_PASS}"),
            &format!("-PbabuKeyAlias={KEY_ALIAS}"),
        ]);
    run(&mut cmd, "o Gradle")?;
    let built = apk_dir.join("app/build/outputs/apk/release/app-release.apk");
    let out_dir = root().join("build/android");
    std::fs::create_dir_all(&out_dir)?;
    let apk = out_dir.join("Babu Tela.apk");
    std::fs::copy(&built, &apk).map_err(|e| format!("copiando o APK: {e}"))?;
    let size = std::fs::metadata(&apk).map_or(0, |m| m.len());
    println!("{} ({})", apk.display(), crate::tools::mb(size));

    if install {
        let adb = sdk.join("platform-tools/adb.exe");
        run(
            Command::new(&adb).arg("install").arg("-r").arg(&apk),
            "instalar pelo adb (o emulador está aberto, ou o celular conectado com depuração USB?)",
        )?;
        run(
            Command::new(&adb).args([
                "shell",
                "am",
                "start",
                "-n",
                "com.babutela.app/.MainActivity",
            ]),
            "abrir o app",
        )?;
    }
    if publish && let Some(repo) = &repo {
        publish_apk(repo, &apk, version, build)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- updates

/// The key every APK is signed with, kept with the update key in
/// %USERPROFILE%\.babutela. The first time it is a copy of the SDK's debug
/// key, the one the APKs made before had: the apps already installed keep
/// updating. Lost, no installed app takes an update again (Android wants
/// the same key): keep a copy of that folder.
const KEYSTORE_PASS: &str = "android";
const KEY_ALIAS: &str = "androiddebugkey";

fn keystore(java: &Path) -> Result<PathBuf> {
    let home = std::env::var_os("USERPROFILE").map_or_else(|| PathBuf::from("."), PathBuf::from);
    let ours = home.join(".babutela").join("android.keystore");
    if ours.exists() {
        return Ok(ours);
    }
    std::fs::create_dir_all(ours.parent().unwrap_or(&home))?;
    let debug = home.join(".android").join("debug.keystore");
    if debug.exists() {
        std::fs::copy(&debug, &ours)?;
        println!(
            "== chave do APK: {} (cópia da chave de depuração do SDK)",
            ours.display()
        );
        return Ok(ours);
    }
    run(
        Command::new(java.join("bin/keytool.exe")).args([
            "-genkeypair",
            "-keystore",
            &ours.to_string_lossy(),
            "-storepass",
            KEYSTORE_PASS,
            "-keypass",
            KEYSTORE_PASS,
            "-alias",
            KEY_ALIAS,
            "-keyalg",
            "RSA",
            "-keysize",
            "2048",
            "-validity",
            "10000",
            "-dname",
            "CN=Babu Tela",
        ]),
        "criar a chave do APK",
    )?;
    println!("== chave do APK criada: {}", ours.display());
    Ok(ours)
}

/// "owner/repo" of the git remote `origin`, when it is on GitHub.
fn github_repo() -> Option<String> {
    let url = output(
        Command::new("git")
            .current_dir(root())
            .args(["remote", "get-url", "origin"]),
    )?;
    let url = url.trim();
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    let repo = rest.trim_end_matches('/').trim_end_matches(".git");
    (repo.split('/').count() == 2).then(|| repo.to_owned())
}

/// The version and build of the APK published now, from its apk.json.
fn published_build(repo: &str) -> Option<(String, u64)> {
    let text = output(Command::new("gh").args([
        "release", "download", "android", "-R", repo, "-p", "apk.json", "-O", "-",
    ]))?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some((v["version"].as_str()?.to_owned(), v["build"].as_u64()?))
}

/// Puts the APK and its apk.json in the release `android` (made the first
/// time), the APK first: an apk.json never names a file not there yet.
fn publish_apk(repo: &str, apk: &Path, version: &str, build: u64) -> Result {
    const FILE: &str = "Babu-Tela.apk";
    let dir = apk.parent().unwrap_or(Path::new("."));
    let upload = dir.join(FILE);
    std::fs::copy(apk, &upload)?;
    let sha = crate::sigv4::sha256_hex(&std::fs::read(&upload)?);
    let info = dir.join("apk.json");
    std::fs::write(
        &info,
        serde_json::json!({ "version": version, "build": build, "file": FILE, "sha256": sha })
            .to_string(),
    )?;
    println!("== Publicando {version} (build {build}) em github.com/{repo}");
    let exists =
        output(Command::new("gh").args(["release", "view", "android", "-R", repo])).is_some();
    if !exists {
        run(
            Command::new("gh").args([
                "release",
                "create",
                "android",
                "-R",
                repo,
                "--title",
                "Babu Tela para Android",
                "--notes",
                "O APK mais novo do Babu Tela. Os apps instalados se atualizam sozinhos a \
                 partir daqui (cargo xtask android --publicar).",
                "--latest=false",
            ]),
            "criar a release android no GitHub",
        )?;
    }
    for file in [&upload, &info] {
        run(
            Command::new("gh")
                .args(["release", "upload", "android", "-R", repo, "--clobber"])
                .arg(file),
            "enviar o APK para o GitHub",
        )?;
    }
    println!("Publicado: os celulares se atualizam ao abrir o app.");
    Ok(())
}

/// Where Firebase's settings for the app go: the strings the Firebase SDK
/// reads at start, written from build/google-services.json (the file the
/// Firebase console gives for the Android app com.babutela.app), the same
/// way Google's Gradle plugin would. Without that file the APK is made
/// without them, and the app simply gets no notifications with it closed.
fn firebase(apk_dir: &Path) -> Result {
    let out = apk_dir.join("app/src/main/res/values/firebase.xml");
    let src = root().join("build/google-services.json");
    let Ok(text) = std::fs::read_to_string(&src) else {
        let _ = std::fs::remove_file(&out);
        println!(
            "(sem build/google-services.json: o APK sai sem as notificações com o app fechado)"
        );
        return Ok(());
    };
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| format!("build/google-services.json não é um JSON: {e}"))?;
    let project = &v["project_info"];
    let client = v["client"]
        .as_array()
        .and_then(|list| {
            list.iter().find(|c| {
                c["client_info"]["android_client_info"]["package_name"] == "com.babutela.app"
            })
        })
        .ok_or(
            "build/google-services.json não tem o app com.babutela.app \
             (no Firebase, adicione um app Android com esse nome de pacote)",
        )?;
    let strings = [
        ("google_app_id", &client["client_info"]["mobilesdk_app_id"]),
        ("gcm_defaultSenderId", &project["project_number"]),
        ("google_api_key", &client["api_key"][0]["current_key"]),
        ("project_id", &project["project_id"]),
    ];
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <!-- Gerado por `cargo xtask android` a partir de build/google-services.json. -->\n\
         <resources>\n",
    );
    for (name, value) in strings {
        let Some(value) = value.as_str() else {
            fail!("build/google-services.json não tem {name}");
        };
        let value = value
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        xml.push_str(&format!(
            "    <string name=\"{name}\" translatable=\"false\">{value}</string>\n"
        ));
    }
    xml.push_str("</resources>\n");
    std::fs::write(&out, xml)?;
    println!("== Firebase: notificações com o app fechado ligadas");
    Ok(())
}
/// The Android SDK: ANDROID_HOME (or ANDROID_SDK_ROOT).
fn sdk() -> Result<PathBuf> {
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(dir) = std::env::var_os(var).map(PathBuf::from)
            && dir.join("platform-tools").is_dir()
        {
            return Ok(dir);
        }
    }
    fail!("Não achei o SDK do Android: defina ANDROID_HOME com a pasta dele.")
}

/// The newest NDK in the SDK.
fn ndk(sdk: &Path) -> Result<PathBuf> {
    newest(&sdk.join("ndk"), "")
        .ok_or_else(|| "Não achei um NDK em ANDROID_HOME\\ndk (sdkmanager \"ndk;...\").".into())
}

/// A JDK: JAVA_HOME, or a jdk-* folder next to the SDK.
fn java_home(sdk: &Path) -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("JAVA_HOME").map(PathBuf::from)
        && dir.join("bin/java.exe").exists()
    {
        return Ok(dir);
    }
    sdk.parent()
        .and_then(|p| newest(p, "jdk-"))
        .ok_or_else(|| "Não achei o Java (JDK 17 ou mais novo): defina JAVA_HOME.".into())
}

/// Gradle: on PATH, or a gradle-* folder next to the SDK.
fn gradle(sdk: &Path) -> Result<PathBuf> {
    if output(Command::new("gradle.bat").arg("--version")).is_some() {
        return Ok("gradle.bat".into());
    }
    sdk.parent()
        .and_then(|p| newest(p, "gradle-"))
        .map(|d| d.join("bin/gradle.bat"))
        .filter(|g| g.exists())
        .ok_or_else(|| "Não achei o Gradle: ponha ele no PATH.".into())
}

/// The folder in `dir` starting with `prefix` whose name sorts last (the
/// newest version).
fn newest(dir: &Path, prefix: &str) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(prefix))
        })
        .collect();
    found.sort_by_key(|p| version_key(&p.file_name().unwrap_or_default().to_string_lossy()));
    found.pop()
}

/// "29.0.14206865" or "jdk-21.0.13" as numbers, so 10 sorts after 9.
fn version_key(name: &str) -> Vec<u64> {
    name.split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect()
}

/// The build's PATH (CMake and NASM, as for Windows) with Ninja, which
/// builds libopus for Android: the Visual Studio generator only makes
/// Windows programs. The Build Tools carry it next to their CMake.
fn path_with_ninja() -> Result<std::ffi::OsString> {
    let path = path_with_cmake()?;
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if output(Command::new("ninja").arg("--version")).is_none() {
        let ninja = dirs
            .iter()
            .filter(|d| d.join("cmake.exe").exists())
            .filter_map(|d| Some(d.parent()?.parent()?.join("Ninja")))
            .find(|d| d.join("ninja.exe").exists());
        match ninja {
            Some(dir) => dirs.push(dir),
            None => fail!(
                "Não achei o Ninja, com que o CMake compila a libopus para Android. Ele vem \
                 com as \"Ferramentas do CMake para Windows\" do Visual Studio Build Tools."
            ),
        }
    }
    Ok(std::env::join_paths(dirs)?)
}
