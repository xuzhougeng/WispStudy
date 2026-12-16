//! An unattended run never uses a plugin manifest, shell command, installer, or the app's environment.
//! Only disposable input copies and the work directory are visible apart from the runtimes. If confinement
//! is unavailable, fail the call. A local container image is also an option on machines without Seatbelt.
use super::*;
use std::{fs, process::Command};

pub(super) struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> Result<Self, String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let path = std::env::temp_dir().join(format!("wisp-{:032x}", u128::from_ne_bytes(bytes)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&path).map_err(|e| e.to_string())?;
        }
        #[cfg(not(unix))]
        fs::create_dir(&path).map_err(|e| e.to_string())?;
        path.canonicalize().map(Self).map_err(|e| e.to_string())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
}

#[cfg(target_os = "macos")]
fn command(runtime: &plugin::Runtime, python: bool, work: &Path) -> Result<Command, String> {
    let program = if python { runtime.python() } else { runtime.rscript() };
    let bin = if Path::new(&program).is_absolute() { PathBuf::from(program) } else {
        if program.contains('/') { return Err("请为解释器设置完整路径。".into()) }
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).filter(|p| p.is_absolute())
            .chain([PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin")])
            .map(|p| p.join(&program)).find(|p| p.is_file()).ok_or_else(|| format!("没有找到 {program}。"))?
    };
    let target = bin.canonicalize().map_err(|e| format!("解释器不可用，{e}"))?;
    let mut profile = String::from(r#"(version 1)
(deny default)
(allow sysctl-read process-exec file-map-executable)
(allow file-read-metadata)
(allow file-read* (literal "/") (subpath "/System/Library") (subpath "/System/Applications") (subpath "/System/Volumes/Preboot/Cryptexes") (subpath "/private/var/db/dyld") (subpath "/usr") (subpath "/bin") (subpath "/sbin")
    (subpath "/Library/Apple") (subpath "/Library/Developer") (subpath "/Library/Frameworks")
    (subpath "/Library/Fonts") (subpath "/opt/homebrew") (subpath "/private/var/db/timezone")
    (subpath "/private/etc") (literal "/dev/random") (literal "/dev/urandom"))
(allow file-read* file-write* (literal "/dev/null") (subpath (param "WORK")))
(allow mach-lookup (global-name "com.apple.system.logger") (global-name "com.apple.FontObjectsServer"))
"#);
    if Path::new("/System/Library/Sandbox/Profiles/dyld-support.sb").exists() {
        profile.push_str("(import \"dyld-support.sb\")\n");
    }
    // Rscript launches R through its own launcher. Python does not need subprocesses.
    if !python { profile.push_str("(allow process-fork)\n") }
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command.env_clear().arg("-D").arg(format!("WORK={}", work.display()));
    let library = runtime.r_library();
    let mut roots = vec![];
    for exe in [&bin, &target] {
        let root = exe.parent().and_then(Path::parent).ok_or("解释器路径无效。")?;
        if root.join("pyvenv.cfg").is_file() || root.join("lib").is_dir() { roots.push(root.to_path_buf()) }
    }
    if !python && !library.is_empty() {
        roots.push(Path::new(&library).canonicalize().map_err(|e| e.to_string())?);
        command.env("R_LIBS_USER", &library);
    }
    for (i, root) in roots.iter().enumerate() {
        if root.parent().is_none() || Some(root.as_os_str()) == std::env::var_os("HOME").as_deref() { return Err("请使用独立的解释器或包目录。".into()) }
        command.arg("-D").arg(format!("ROOT{i}={}", root.display()));
        profile.push_str(&format!("(allow file-read* (subpath (param \"ROOT{i}\")))\n"));
    }
    command.arg("-p").arg(profile).arg(bin).current_dir(work)
        .env("PATH", "/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin").env("HOME", work).env("TMPDIR", work)
        .env("LANG", "en_US.UTF-8").env("MPLBACKEND", "Agg").env("MPLCONFIGDIR", work).env("OPENBLAS_NUM_THREADS", "1");
    use std::os::unix::process::CommandExt;
    // SAFETY: only async-signal-safe resource limits between fork and exec.
    unsafe {
        command.pre_exec(|| {
            for (resource, max) in [(libc::RLIMIT_FSIZE, 64 << 20), (libc::RLIMIT_CPU, 90)] {
                let lim = libc::rlimit { rlim_cur: max, rlim_max: max };
                if libc::setrlimit(resource, &lim) != 0 { return Err(std::io::Error::last_os_error()) }
            }
            Ok(())
        });
    }
    Ok(command)
}

#[cfg(not(target_os = "macos"))]
fn command(_: &plugin::Runtime, python: bool, work: &Path) -> Result<Command, String> {
    let image = std::env::var("WISP_STUDY_REPLOT_IMAGE").ok().filter(|s| !s.is_empty() && !s.starts_with('-'))
        .ok_or("请先用 WISP_STUDY_REPLOT_IMAGE 指定含 Python 和 R 的本地 Docker 镜像。")?;
    let mut cmd = Command::new("docker");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.args(["run", "--rm", "--pull=never", "--network=none", "--read-only", "--cap-drop=ALL", "--security-opt=no-new-privileges",
        "--pids-limit=64", "--memory=2g", "--cpus=2", "--ulimit", "fsize=67108864:67108864", "--tmpfs", "/tmp:rw,nosuid,size=128m",
        "-e", "HOME=/tmp", "-e", "MPLBACKEND=Agg", "-v"]).arg(format!("{}:/work", work.display()))
        .args(["-i", "-w", "/work", "--entrypoint", "timeout"]).arg(image).args(["100", if python { "python3" } else { "Rscript" }]);
    Ok(cmd)
}

pub(super) fn run(runtime: &plugin::Runtime, work: &Path, language: &str, code: &str, stop: &dyn Fn() -> bool) -> Result<String, String> {
    let python = match language.to_ascii_lowercase().as_str() {
        "python" => true, "r" => false, _ => return Err("只能用 Python 或 R。".into()),
    };
    if code.trim().is_empty() || code.len() > 100_000 { return Err("代码为空或过长。".into()) }
    let mut cmd = command(runtime, python, work)?;
    let extra = if python {
        cmd.args(["-I", "-B", "-"]);
        "\nimport sys\nprint('Python', sys.version.split()[0], {k: str(getattr(v, '__version__', '')) for k,v in list(sys.modules.items()) if k in ('numpy','pandas','statsmodels','scipy','matplotlib','openpyxl','PIL')})\n"
    } else {
        cmd.args(["--vanilla", "-"]);
        "\nprint(sessionInfo())\n"
    };
    crate::plugin::supervise(cmd, language, format!("{code}\n{extra}"), 110, stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_interpreters() {
        let work = Scratch::new().unwrap();
        assert!(run(&plugin::Runtime::default(), &work.0, "shell", "echo nope", &|| false).is_err());
    }

    #[test]
    #[ignore = "local isolated Python and R runtimes"]
    fn local_runtimes() {
        let runtime = plugin::Runtime { python: std::env::var("TEST_PYTHON").unwrap_or_default(), ..Default::default() };
        let work = Scratch::new().unwrap();
        let other = Scratch::new().unwrap();
        fs::write(other.0.join("private"), "unavailable").unwrap();
        let code = format!(r#"import os, socket
assert 'TEST_PYTHON' not in os.environ
try:
    open({:?}).read()
except OSError: pass
else: raise AssertionError("outside read")
try:
    socket.socket().bind(('127.0.0.1', 0))
except OSError: pass
else: raise AssertionError("network")
from matplotlib import pyplot as plt
import pandas, scipy
plt.plot([0,1])
plt.savefig("replot_b.png")
"#, other.0.join("private"));
        let output = run(&runtime, &work.0, "python", &code, &|| false).unwrap();
        assert!(output.contains("Python") && work.0.join("replot_b.png").is_file());
        let output = run(&runtime, &work.0, "r", "print(mean(c(1,2,3)))", &|| false).unwrap();
        assert!(output.contains("[1] 2"));
    }
}
