//! Drain both output streams while feeding bounded input. The caller sets
//! the stdout budget and decides whether a truncated response is usable.
use std::{
    error::Error,
    io::{self, Read, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    process::{Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

type ProcessResult<T> = Result<T, Box<dyn Error>>;
pub(crate) struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// None only for a truncated response when explicitly requested.
    pub status: Option<ExitStatus>,
}

pub(crate) fn capture(
    cmd: &mut Command,
    input: Option<&[u8]>,
    limit: usize,
    allow_truncation: bool,
    cancelled: Option<&dyn Fn() -> bool>,
    timeout: Duration,
) -> ProcessResult<Output> {
    if cancelled.is_some_and(|check| check()) {
        return Err("已取消".into());
    }
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd
        .process_group(0)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let start = Instant::now();
    let mut output = Vec::new();
    let mut stderr = Vec::new();
    let mut truncated = false;
    let result = (|| -> ProcessResult<_> {
        let mut out = child.stdout.take().unwrap();
        let mut err = child.stderr.take().unwrap();
        let mut stdin = child.stdin.take();
        let mut remaining = input.unwrap_or_default();
        if remaining.is_empty() {
            stdin = None;
        }
        let fd = stdin.as_ref().map_or(-1, AsRawFd::as_raw_fd);
        if fd >= 0 {
            // SAFETY: fd is the write end of the private pipe owned by stdin.
            if unsafe { libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
                return Err(io::Error::last_os_error().into());
            }
        }
        let mut pipes = [out.as_raw_fd(), err.as_raw_fd(), fd].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        pipes[2].events = libc::POLLOUT;
        let mut buf = [0u8; 32768];
        loop {
            if let Some(check) = cancelled {
                if check() {
                    return Err("已取消".into());
                }
            }
            if start.elapsed() > timeout {
                return Err("命令执行超时。".into());
            }
            let drained = pipes.iter().all(|p| p.fd < 0);
            if drained {
                if let Some(status) = child.try_wait()? {
                    return Ok(status);
                }
            }
            // SAFETY: pollfd entries refer to the owned pipes. A
            // negative descriptor is ignored once its pipe has reached EOF.
            let n = unsafe {
                libc::poll(
                    pipes.as_mut_ptr(),
                    pipes.len() as _,
                    if drained { 1 } else { 50 },
                )
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e.into());
            }
            for (index, pipe) in pipes.iter_mut().enumerate() {
                if pipe.revents == 0 {
                    continue;
                }
                if index == 2 {
                    let Some(writer) = stdin.as_mut() else {
                        continue;
                    };
                    match writer.write(&remaining[..remaining.len().min(32768)]) {
                        Ok(0) => return Err("写入命令输入失败。".into()),
                        Ok(n) => remaining = &remaining[n..],
                        Err(e)
                            if matches!(
                                e.kind(),
                                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                            ) =>
                        {
                            continue
                        }
                        // A command that rejects input early may still have a
                        // useful diagnostic waiting on stderr.
                        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {
                            pipe.fd = -1;
                            stdin = None;
                            continue;
                        }
                        Err(e) => return Err(e.into()),
                    }
                    if remaining.is_empty() {
                        pipe.fd = -1;
                        stdin = None;
                    }
                    continue;
                }
                let (read, dst, cap) = if index == 0 {
                    (out.read(&mut buf), &mut output, limit)
                } else {
                    (err.read(&mut buf), &mut stderr, 64 * 1024)
                };
                let size = match read {
                    Ok(0) => {
                        pipe.fd = -1;
                        continue;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    other => other?,
                };
                let keep = size.min(cap - dst.len());
                dst.extend_from_slice(&buf[..keep]);
                if keep < size {
                    truncated = index == 0 && allow_truncation;
                    return Err("命令输出超过大小上限。".into());
                }
            }
        }
    })();
    let exit = match result {
        Ok(exit) => exit,
        Err(error) => {
            // SAFETY: this unreaped child leads a private process group. Stop
            // helpers holding inherited pipe ends as well, then reap the leader.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.kill();
            child.wait()?;
            if truncated {
                return Ok(Output {
                    stdout: output,
                    stderr,
                    status: None,
                });
            }
            return Err(error);
        }
    };
    Ok(Output {
        stdout: output,
        stderr,
        status: Some(exit),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simultaneous_input_output_and_early_exit() {
        let input = vec![b'x'; 1024 * 1024];
        let out = capture(
            &mut Command::new("/bin/cat"),
            Some(&input),
            input.len(),
            false,
            None,
            Duration::from_secs(4),
        )
        .unwrap();
        assert_eq!(out.stdout, input);
        let out = capture(
            &mut Command::new("/usr/bin/false"),
            Some(&input),
            1,
            false,
            None,
            Duration::from_secs(4),
        )
        .unwrap();
        assert!(!out.status.unwrap().success());
        let mut cmd = Command::new("/bin/sleep");
        cmd.arg("5");
        let start = Instant::now();
        assert!(capture(
            &mut cmd,
            Some(&input),
            1,
            false,
            None,
            Duration::from_millis(75)
        )
        .is_err());
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
