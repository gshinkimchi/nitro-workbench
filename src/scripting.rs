//! Executes an explicitly started Python script in its own process.

use roadrunner_nitro::rr::Matrix;
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

pub const EXAMPLE: &str = r#"# rr starts with the current model state and Nitro’s default solver settings.
print("Species:", ", ".join(rr.model.getFloatingSpeciesIds()))
rr.reset()
result = rr.simulate(0, 24, 121)
print("Final row:", result[-1])
publish(result)
"#;

pub struct ScriptRequest {
    pub source: String,
    pub sbml: String,
    pub state: Option<Vec<u8>>,
    pub base: Option<PathBuf>,
    pub script_path: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptStream {
    Stdout,
    Stderr,
}

#[derive(Debug)]
pub struct ScriptOutput {
    pub stream: ScriptStream,
    pub text: String,
}

pub struct ScriptResult {
    pub published: Option<Matrix>,
    pub state: Option<Vec<u8>>,
}

struct Python {
    executable: PathBuf,
    dependencies: Option<PathBuf>,
    capi: Option<PathBuf>,
}

fn bundled_python(runtime: PathBuf) -> Option<Python> {
    let runtime = runtime.canonicalize().ok()?;
    #[cfg(not(windows))]
    let executable = runtime.join("python/bin/python3.12");
    #[cfg(windows)]
    let executable = runtime.join("python/python.exe");
    let dependencies = runtime.join("site-packages");
    if !executable.is_file() || !dependencies.join("roadrunner_nitro").is_dir() {
        return None;
    }

    let capi = runtime.join(format!(
        "{}roadrunner_nitro_c_api{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    ));
    Some(Python {
        executable,
        dependencies: Some(dependencies),
        capi: capi.is_file().then_some(capi),
    })
}

fn locate_python() -> Option<Python> {
    if let Some(executable) = std::env::var_os("NITRO_WORKBENCH_PYTHON") {
        return Some(Python {
            executable: executable.into(),
            dependencies: None,
            capi: std::env::var_os("NITRO_C_API").map(PathBuf::from),
        });
    }

    if let Some(runtime) = std::env::var_os("NITRO_WORKBENCH_RUNTIME") {
        return bundled_python(runtime.into());
    }

    let executable = std::env::current_exe().ok()?;
    let directory = executable.parent()?;
    bundled_python(directory.join("../Resources/nitro-runtime"))
        .or_else(|| bundled_python(directory.join("../nitro-runtime")))
        .or_else(|| bundled_python(directory.join("nitro-runtime")))
}

pub fn python_available() -> bool {
    locate_python().is_some()
}

pub fn run(
    request: ScriptRequest,
    cancel: Arc<AtomicBool>,
    mut on_output: impl FnMut(ScriptOutput),
) -> Result<ScriptResult, String> {
    let python = locate_python().ok_or_else(|| {
        "Python runtime is missing. Open the packaged Nitro Workbench app or run scripts/prepare-runtime.sh from the source checkout."
            .to_owned()
    })?;
    let job = tempfile::Builder::new()
        .prefix("nitro-script-")
        .tempdir()
        .map_err(|error| format!("Could not create a script workspace. {error}"))?;
    let path = job.path();
    let bootstrap = path.join("python_runner.py");
    let source_path = path.join("script.py");
    fs::write(&bootstrap, include_bytes!("python_runner.py")).map_err(io_error)?;
    fs::write(&source_path, request.source).map_err(io_error)?;
    fs::write(path.join("model.xml"), request.sbml).map_err(io_error)?;
    if let Some(state) = request.state {
        fs::write(path.join("input.state"), state).map_err(io_error)?;
    }
    let script_path = request.script_path.as_deref();
    let home = std::env::home_dir();
    let working_dir = script_path
        .and_then(Path::parent)
        .filter(|parent| parent.is_dir())
        .or(request.base.as_deref().filter(|base| base.is_dir()))
        .or(home.as_deref())
        .unwrap_or(path);

    let mut command = Command::new(python.executable);
    command
        .args(["-E", "-B", "-s", "-u"])
        .arg(&bootstrap)
        .arg(path)
        .arg(script_path.unwrap_or(&source_path))
        .arg(python.dependencies.unwrap_or_default())
        .arg(request.base.as_deref().unwrap_or_else(|| Path::new("")))
        .current_dir(working_dir)
        .env("MPLBACKEND", "Agg")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(capi) = python.capi {
        command.env("NITRO_C_API", capi);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start the bundled Python runtime. {error}"))?;
    let (sender, receiver) = mpsc::sync_channel(24);
    let stdout = child.stdout.take().expect("Python stdout was piped");
    let stderr = child.stderr.take().expect("Python stderr was piped");
    let stdout_reader = collect(stdout, ScriptStream::Stdout, sender.clone());
    let stderr_reader = collect(stderr, ScriptStream::Stderr, sender);
    let mut bytes = 0;
    let mut forward = |output: ScriptOutput| {
        const MAX_OUTPUT: usize = 384 * 1024;
        if bytes <= MAX_OUTPUT {
            bytes += output.text.len();
            if bytes <= MAX_OUTPUT {
                on_output(output);
            } else {
                on_output(ScriptOutput {
                    stream: ScriptStream::Stderr,
                    text: "\nConsole output exceeded 384 KiB.\n".into(),
                });
            }
        }
    };

    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            stop_process_group(&mut child);
            let _ = child.wait();
            return Err("Script stopped.".into());
        }
        match receiver.recv_timeout(Duration::from_millis(20)) {
            Ok(output) => forward(output),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => thread::sleep(Duration::from_millis(20)),
        }
        if let Some(status) = child.try_wait().map_err(io_error)? {
            break status;
        }
    };

    // A subprocess started by a script may inherit its streams. Give ordinary
    // output a chance to drain, then close the process group so the run can end.
    let deadline = Instant::now() + Duration::from_millis(250);
    while Instant::now() < deadline {
        match receiver.recv_timeout(Duration::from_millis(10)) {
            Ok(output) => forward(output),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if !stdout_reader.is_finished() || !stderr_reader.is_finished() {
        stop_process_group(&mut child);
    }
    for output in receiver.try_iter() {
        forward(output);
    }
    if !status.success() {
        return Err(format!(
            "Python exited with {status}. See the console output."
        ));
    }

    let result_path = path.join("result.csv");
    let state_path = path.join("output.state");
    Ok(ScriptResult {
        published: result_path
            .is_file()
            .then(|| read_published(&result_path))
            .transpose()?,
        state: state_path
            .is_file()
            .then(|| fs::read(state_path).map_err(io_error))
            .transpose()?,
    })
}

fn io_error(error: io::Error) -> String {
    format!("Script workspace error. {error}")
}

fn stop_process_group(child: &mut Child) {
    #[cfg(unix)]
    {
        // The child leads a new process group, so a negative PID does not
        // signal Nitro Workbench or any process outside this script run.
        unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    }
    let _ = child.kill();
}

fn collect(
    mut reader: impl Read + Send + 'static,
    stream: ScriptStream,
    sender: SyncSender<ScriptOutput>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buffer = [0; 8192];
        let mut remaining = Vec::with_capacity(buffer.len() + 4);
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => {
                    if !remaining.is_empty() {
                        let _ = sender.send(ScriptOutput {
                            stream,
                            text: String::from_utf8_lossy(&remaining).into_owned(),
                        });
                    }
                    break;
                }
                Ok(read) => {
                    remaining.extend_from_slice(&buffer[..read]);
                    let mut end = remaining.len();
                    if let Err(error) = std::str::from_utf8(&remaining)
                        && error.error_len().is_none()
                    {
                        end = error.valid_up_to();
                    }
                    if end > 0 {
                        let text = String::from_utf8_lossy(&remaining[..end]).into_owned();
                        if sender.send(ScriptOutput { stream, text }).is_err() {
                            break;
                        }
                        remaining.drain(..end);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    })
}

fn read_published(path: &Path) -> Result<Matrix, String> {
    let invalid = |error| format!("Could not read the published table. {error}");
    let mut reader = csv::Reader::from_path(path).map_err(invalid)?;
    let cols: Vec<String> = reader
        .headers()
        .map_err(invalid)?
        .iter()
        .map(str::to_owned)
        .collect();
    let mut matrix = Matrix {
        nc: cols.len(),
        cols,
        ..Matrix::default()
    };
    for row in reader.records() {
        let row = row.map_err(invalid)?;
        for field in &row {
            matrix.data.push(field.parse::<f64>().map_err(|error| {
                format!("The published table contains an invalid number. {error}")
            })?);
        }
        matrix.nr += 1;
    }
    Ok(matrix)
}
