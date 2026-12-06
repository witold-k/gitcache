// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Witold Kaminski

//! Generic subprocess execution with bounded capture and optional streaming.
use crate::{CaptureOptions, CapturedOutput, CommandOptions, CommandResult, OutputStream};
use std::{ffi::OsStr, io::{self, Read}, process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread, time::{Duration, Instant}};

impl Default for CaptureOptions<'_> {
    fn default() -> Self {
        Self { max_bytes_per_stream: 16 * 1024 * 1024, on_output: None }
    }
}

pub fn run(program: &OsStr, args: &[&OsStr], env: &[(&OsStr, &OsStr)])
    -> io::Result<CommandResult> {
    run_with_options(program, args, env, CommandOptions::default())
}

pub fn run_with_options(program: &OsStr, args: &[&OsStr], env: &[(&OsStr, &OsStr)],
    options: CommandOptions<'_>) -> io::Result<CommandResult> {
    run_with_capture(program, args, env, options, CaptureOptions::default())
}

/// Capture both streams concurrently. On Unix, nonblocking pipes allow readers
/// to stop even if a detached descendant retains a pipe descriptor.
#[cfg(unix)]
pub fn run_with_capture(program: &OsStr, args: &[&OsStr], env: &[(&OsStr, &OsStr)],
    options: CommandOptions<'_>, capture: CaptureOptions<'_>) -> io::Result<CommandResult> {
    run_with_removed_env(program, args, env, &[], options, capture)
}

#[cfg(unix)]
pub fn run_with_removed_env(program: &OsStr, args: &[&OsStr], env: &[(&OsStr, &OsStr)],
    remove: &[&str], options: CommandOptions<'_>, capture: CaptureOptions<'_>) -> io::Result<CommandResult> {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(program);
    for key in remove { command.env_remove(key); }
    command.args(args).envs(env.iter().copied()).stdin(Stdio::null())
        .stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0);
    if let Some(cwd) = options.cwd { command.current_dir(cwd); }
    let start = Instant::now();
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    if let Err(e) = nonblocking(&stdout).and_then(|_| nonblocking(&stderr)) {
        terminate(&mut child);
        let _ = child.wait();
        return Err(e);
    }
    let stop = AtomicBool::new(false);
    let (status, timed_out, stdout, stderr) = thread::scope(|scope| -> io::Result<_> {
        let out = scope.spawn(|| drain(stdout, OutputStream::Stdout, capture, &stop));
        let err = scope.spawn(|| drain(stderr, OutputStream::Stderr, capture, &stop));
        let waited = (|| -> io::Result<_> {
            loop {
                if let Some(status) = child.try_wait()? { return Ok((status, false)); }
                if options.timeout.is_some_and(|t| start.elapsed() >= t) {
                    terminate(&mut child);
                    return Ok((child.wait()?, true));
                }
                thread::sleep(Duration::from_millis(5));
            }
        })();
        if waited.is_err() { terminate(&mut child); let _ = child.wait(); }
        stop.store(true, Ordering::Release);
        let stdout = out.join().map_err(|_| io::Error::other("stdout reader panicked"))??;
        let stderr = err.join().map_err(|_| io::Error::other("stderr reader panicked"))??;
        let (status, timed_out) = waited?;
        Ok((status, timed_out, stdout, stderr))
    })?;
    Ok(CommandResult { status, timed_out, duration: start.elapsed(),
        stdout: stdout.bytes, stderr: stderr.bytes,
        stdout_truncated: stdout.truncated, stderr_truncated: stderr.truncated })
}

// Linux uses F_GETFL=3, F_SETFL=4 and O_NONBLOCK=2048.
// Other Unix platforms are not silently assumed to share these constants.
#[cfg(target_os = "linux")]
fn nonblocking(fd: &impl std::os::fd::AsRawFd) -> io::Result<()> {
    unsafe extern "C" { fn fcntl(fd: std::ffi::c_int, cmd: std::ffi::c_int, ...) -> std::ffi::c_int; }
    let fd = fd.as_raw_fd();
    // SAFETY: fd is borrowed and valid; these fcntl operations use integer flags.
    let flags = unsafe { fcntl(fd, 3) };
    if flags < 0 || unsafe { fcntl(fd, 4, flags | 2048) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "linux")))]
fn nonblocking(_: &impl std::os::fd::AsRawFd) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "bounded pipe capture currently requires Linux"))
}

#[cfg(unix)]
fn drain(mut pipe: impl Read, stream: OutputStream, capture: CaptureOptions<'_>,
    stop: &AtomicBool) -> io::Result<CapturedOutput> {
    let mut result = CapturedOutput { bytes: Vec::new(), truncated: false };
    let mut buf = [0u8; 8192];
    let mut after_stop = 0usize;
    loop {
        match pipe.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let keep = n.min(capture.max_bytes_per_stream.saturating_sub(result.bytes.len()));
                result.bytes.extend_from_slice(&buf[..keep]);
                result.truncated |= keep < n;
                if let Some(callback) = capture.on_output { callback(stream, &buf[..n]); }
                if stop.load(Ordering::Acquire) {
                    after_stop += n;
                    // Bound draining if a detached descendant keeps writing.
                    if after_stop >= 1024 * 1024 { result.truncated = true; break; }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if stop.load(Ordering::Acquire) { break; }
                thread::sleep(Duration::from_millis(2));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(result)
}

#[cfg(not(unix))]
pub fn run_with_capture(_: &OsStr, _: &[&OsStr], _: &[(&OsStr, &OsStr)],
    _: CommandOptions<'_>, _: CaptureOptions<'_>) -> io::Result<CommandResult> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "bounded pipe capture currently requires Linux"))
}

fn terminate(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn kill(pid: std::ffi::c_int, sig: std::ffi::c_int) -> std::ffi::c_int;
        }
        // SAFETY: child is an unreaped process group leader created by process_group(0).
        // SIGKILL is 9 on supported Unix targets.
        if let Ok(pid) = std::ffi::c_int::try_from(child.id()) {
            // A negative PID targets the entire group, not the caller's group.
            if pid > 0 { unsafe { kill(-pid, 9); } }
        }
    }
    // Fallback, and the portable direct-child cleanup path.
    let _ = child.kill();
}

#[cfg(not(unix))]
pub fn run_with_removed_env(_: &OsStr, _: &[&OsStr], _: &[(&OsStr, &OsStr)],
    _: &[&str], _: CommandOptions<'_>, _: CaptureOptions<'_>) -> io::Result<CommandResult> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "bounded pipe capture currently requires Linux"))
}
