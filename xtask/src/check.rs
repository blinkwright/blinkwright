//! Everything that must pass before a commit.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The window needs a real Windows or Linux computer to be built.
const OTHERS: [(&str, &str); 2] = [
    ("x86_64-pc-windows-gnu", "x86_64-windows-gnu"),
    ("x86_64-unknown-linux-gnu", "x86_64-linux-gnu"),
];

pub fn run(root: &Path) -> Result<String, String> {
    cargo(root, &["fmt", "--all", "--check"], &[])?;
    let warnings = ["--", "-D", "warnings"];
    let lint = ["clippy", "--workspace", "--all-targets"];
    cargo(root, &[&lint[..], &warnings].concat(), &[])?;
    let lint = ["clippy", "-p", "gui", "--features", "measure"];
    cargo(root, &[&lint[..], &warnings].concat(), &[])?;

    let threads = root.join("firmware/freertos");
    let has_threads = threads.join("build/tasks.elf").exists();
    let threads = [("BLINKWRIGHT_THREADS", threads)];
    let test = ["test", "--workspace", "--no-fail-fast"];
    cargo(root, &test, if has_threads { &threads } else { &[] })?;

    let mut left = Vec::new();
    if !has_threads {
        left.push("threads in the window (build firmware/freertos)".to_owned());
    }
    for (target, zig) in OTHERS {
        if target.contains(std::env::consts::OS) {
            continue;
        }
        if !has_target(target) || !cfg!(unix) || !starts("zig", "version") {
            left.push(format!(
                "{target} (needs zig, and `rustup target add {target}`)"
            ));
            continue;
        }
        let name = target.replace('-', "_");
        let variables = [
            (format!("CC_{name}"), wrapper(root, zig, "cc")?),
            (format!("AR_{name}"), wrapper(root, zig, "ar")?),
            ("AWS_LC_SYS_PREBUILT_NASM".into(), "1".into()),
        ];
        let variables = variables.each_ref().map(|(k, v)| (k.as_str(), v.clone()));
        let check = ["check", "--workspace", "--exclude", "gui", "--tests"];
        cargo(
            root,
            &[&check[..], &["--target", target]].concat(),
            &variables,
        )?;
    }
    Ok(match left.as_slice() {
        [] => "everything is right".into(),
        left => format!("right, but not checked: {}", left.join(", ")),
    })
}

fn cargo(root: &Path, arguments: &[&str], variables: &[(&str, PathBuf)]) -> Result<(), String> {
    println!("> cargo {}", arguments.join(" "));
    let mut command = Command::new("cargo");
    command.current_dir(root).args(arguments);
    command.envs(variables.iter().map(|(name, value)| (name, value)));
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err(format!("cargo {} failed", arguments.join(" "))),
        Err(error) => Err(format!("cargo: {error}")),
    }
}

fn starts(program: &str, argument: &str) -> bool {
    let mut command = Command::new(program);
    command
        .arg(argument)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.status().is_ok_and(|status| status.success())
}

fn has_target(target: &str) -> bool {
    let output = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output();
    output.is_ok_and(|output| {
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines().any(|line| line == target)
    })
}

/// A compiler for C code in our dependencies. Zig does not know the names that
/// Rust gives to targets, so they are left out.
fn wrapper(root: &Path, target: &str, tool: &str) -> Result<PathBuf, String> {
    let folder = root.join("target/xtask");
    let path = folder.join(format!("{target}-{tool}"));
    let text = match tool {
        "cc" => format!(
            "#!/bin/sh\nfor a; do shift; case \"$a\" in --target=*) ;; *) set -- \"$@\" \"$a\";; \
             esac; done\nexec zig cc -target {target} \"$@\"\n"
        ),
        _ => format!("#!/bin/sh\nexec zig {tool} \"$@\"\n"),
    };
    let problem = |error: std::io::Error| format!("{}: {error}", path.display());
    fs::create_dir_all(&folder).map_err(problem)?;
    fs::write(&path, text).map_err(problem)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let allowed = fs::Permissions::from_mode(0o755);
        fs::set_permissions(&path, allowed).map_err(problem)?;
    }
    Ok(path)
}
