//! Only the shell's command-accepted hook populates history. Raw PTY input
//! (including keystrokes handled by an interactive child) never enters it.
use super::activity::Activity;
use anyhow::Result;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use portable_pty::CommandBuilder;
use std::{collections::VecDeque, path::Path};
use tempfile::TempDir;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct History {
    token: Option<String>,
    pub entries: VecDeque<String>,
    bytes: usize,
    pub activity: Activity,
    pub run_version: u64,
    pub app: Option<&'static str>,
    pub status_query: bool,
}

impl History {
    pub fn new(token: Option<Uuid>) -> Self {
        Self {
            token: token.map(|id| id.to_string()),
            ..Self::default()
        }
    }
    pub fn push(&mut self, line: String) {
        if line.trim().is_empty() || line.len() > 32768 || line.contains('\0') {
            return;
        }
        self.bytes += line.len();
        self.entries.push_back(line);
        while self.entries.len() > 500 || self.bytes > 1024 * 1024 {
            self.bytes -= self.entries.pop_front().unwrap().len();
        }
    }
}

impl vt100::Callbacks for History {
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if let [b"7501", payload] = params
            && let Some(app) = self.app
        {
            if *payload == b"?" {
                self.status_query = true;
            } else if payload.len() <= 1024
                && let Ok(value) = std::str::from_utf8(payload)
                && let Some(state) = Activity::program(app, value)
            {
                if state == Activity::Running && self.activity != state {
                    self.run_version = self.run_version.saturating_add(1);
                }
                self.activity = state;
            }
            return;
        }
        let [b"777", kind, id, payload] = params else {
            return;
        };
        if !self.token.as_ref().is_some_and(|t| t.as_bytes() == *id) {
            return;
        }
        match (*kind, *payload) {
            (b"ST", b"working") => self.activity = Activity::Running,
            (b"ST", b"ready") => self.activity = Activity::Ready,
            (b"WB", data) if data.len() <= 44000 => {
                if let Ok(bytes) = STANDARD.decode(data)
                    && let Ok(command) = String::from_utf8(bytes)
                {
                    self.push(command);
                }
            }
            _ => {}
        }
    }
}

// Keep the same startup sequence as ToolTerminal. The private directory
// belongs to the PTY worker and is removed after it reaps the shell.
pub(super) fn configure(
    command: &mut CommandBuilder,
    exe: &Path,
    token: Uuid,
) -> Result<Option<TempDir>> {
    let shell = exe.file_name().and_then(|n| n.to_str());
    if !matches!(shell, Some("bash" | "zsh")) {
        command.arg("-l");
        return Ok(None);
    }
    let dir = tempfile::Builder::new()
        .prefix("nullwave-shell-")
        .tempdir()?;
    command.env("WORKBENCH_TERMINAL_ID", token.to_string());
    if shell == Some("bash") {
        let rc = dir.path().join("rc");
        std::fs::write(&rc, include_str!("../../../mac/Resources/Terminal/bash/rc"))?;
        command.env("WORKBENCH_SHELL_LOGIN", "1");
        command.arg("--rcfile");
        command.arg(rc);
        command.arg("-i");
    } else {
        for (file, contents) in [
            (
                ".zshenv",
                include_str!("../../../mac/Resources/Terminal/zsh/.zshenv"),
            ),
            (
                ".zprofile",
                include_str!("../../../mac/Resources/Terminal/zsh/.zprofile"),
            ),
            (
                ".zshrc",
                include_str!("../../../mac/Resources/Terminal/zsh/.zshrc"),
            ),
        ] {
            std::fs::write(dir.path().join(file), contents)?;
        }
        if let Some(previous) = command.get_env("ZDOTDIR").map(ToOwned::to_owned) {
            command.env("WORKBENCH_REAL_ZDOTDIR", previous);
            command.env("WORKBENCH_HAD_ZDOTDIR", "1");
        } else {
            command.env_remove("WORKBENCH_REAL_ZDOTDIR");
            command.env_remove("WORKBENCH_HAD_ZDOTDIR");
        }
        command.env("WORKBENCH_SHELL_INIT", dir.path());
        command.env("ZDOTDIR", dir.path());
        command.arg("-il");
    }
    Ok(Some(dir))
}

pub(super) fn paste(text: &str, single_line: bool) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' | '\u{85}' | '\u{2028}' | '\u{2029}' if single_line => Some(' '),
            '\r' | '\n' | '\t' => Some(c),
            _ if c.is_control() => None,
            _ => Some(c),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_events_are_scoped_bounded_and_fragment_safe() {
        let id = Uuid::new_v4();
        let mut parser = vt100::Parser::new_with_callbacks(24, 80, 0, History::new(Some(id)));
        parser.process(b"ordinary output\r\n\x1b]777;WB;other;YWJj\x07");
        assert!(parser.callbacks().entries.is_empty());
        let frame = format!(
            "\x1b]777;ST;{id};working\x07\x1b]777;WB;{id};{}\x07",
            STANDARD.encode("echo 中文")
        );
        for chunk in frame.as_bytes().chunks(3) {
            parser.process(chunk);
        }
        assert_eq!(parser.callbacks().entries[0], "echo 中文");
        assert_eq!(parser.callbacks().activity, Activity::Running);
        for data in ["?".to_string(), STANDARD.encode([0xff]), "a".repeat(44004)] {
            parser.process(format!("\x1b]777;WB;{id};{data}\x07").as_bytes());
        }
        parser.process(format!("\x1b]777;ST;{id};ready\x07").as_bytes());
        assert_eq!(parser.callbacks().activity, Activity::Ready);
        assert_eq!(parser.callbacks().entries.len(), 1);
        for i in 0..550 {
            parser.callbacks_mut().push(i.to_string());
        }
        assert_eq!(parser.callbacks().entries.len(), 500);
        assert_eq!(parser.callbacks().entries[0], "50");
        for _ in 0..100 {
            parser.callbacks_mut().push("a".repeat(32000));
        }
        assert!(parser.callbacks().bytes <= 1024 * 1024);
    }
    #[test]
    fn recalled_command_is_never_submitted() {
        assert_eq!(paste("echo 一\n二\t三\r\x1b\x03", true), "echo 一 二 三 ");
        assert_eq!(paste("one\ntwo\x1b", false), "one\ntwo");
    }
    #[test]
    fn startup_preserves_custom_zdotdir() -> Result<()> {
        let mut command = CommandBuilder::new("/bin/zsh");
        command.env("ZDOTDIR", "/example/custom");
        let dir = configure(&mut command, Path::new("/bin/zsh"), Uuid::new_v4())?.unwrap();
        assert_eq!(
            command.get_env("WORKBENCH_REAL_ZDOTDIR").unwrap(),
            "/example/custom"
        );
        assert_eq!(command.get_env("ZDOTDIR").unwrap(), dir.path().as_os_str());
        assert!(dir.path().join(".zshrc").is_file());
        Ok(())
    }
}

#[test]
fn cli_status_is_scoped_to_the_program_and_top_level() {
    let mut history = History::new(None);
    history.app = Some("codex");
    let mut parser = vt100::Parser::new_with_callbacks(24, 80, 0, history);
    parser.process(b"\x1b]7501;?\x1b\\");
    assert!(parser.callbacks().status_query);
    for (payload, expected) in [
        ("state=working:app=codex", Activity::Running),
        (
            "state=blocked:app=claude:kind=permission",
            Activity::Running,
        ),
        ("state=idle:app=codex:id=child", Activity::Running),
        (
            "state=blocked:app=codex:kind=permission",
            Activity::Approval,
        ),
        ("state=blocked:app=codex:kind=question", Activity::Response),
        ("state=blocked:app=codex:kind=auth", Activity::Login),
        ("state=error:app=codex", Activity::Failed),
        ("state=done:app=codex", Activity::Completed),
        ("state=clear", Activity::Ready),
    ] {
        for part in format!("\x1b]7501;{payload}\x1b\\").as_bytes().chunks(2) {
            parser.process(part);
        }
        assert_eq!(parser.callbacks().activity, expected);
    }
    assert!(parser.callbacks().entries.is_empty());
}

#[cfg(test)]
#[test]
fn real_shell_hooks_record_only_accepted_commands() -> Result<()> {
    use portable_pty::{PtySize, native_pty_system};
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    use std::{
        io::{ErrorKind, Read, Write},
        os::fd::BorrowedFd,
        time::{Duration, Instant},
    };
    for (exe, profile) in [("/bin/bash", ".bash_profile"), ("/bin/zsh", ".zshrc")] {
        let home = tempfile::tempdir()?;
        std::fs::write(
            home.path().join(profile),
            "export NW_TEST_PROFILE=loaded\nPS1='test> '\n",
        )?;
        let id = Uuid::new_v4();
        let pair = native_pty_system().openpty(PtySize {
            rows: 24,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        let mut command = CommandBuilder::new(exe);
        command.cwd(home.path());
        command.env_clear();
        command.env("HOME", home.path());
        command.env("TERM", "xterm-256color");
        command.env("PATH", "/usr/bin:/bin");
        command.env("ZDOTDIR", home.path());
        let _hooks = configure(&mut command, Path::new(exe), id)?;
        let raw = pair.master.as_raw_fd().unwrap();
        // SAFETY: master is alive while this test reads the descriptor.
        let fd = unsafe { BorrowedFd::borrow_raw(raw) };
        fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)?;
        let mut reader = pair.master.try_clone_reader()?;
        let mut writer = pair.master.take_writer()?;
        let mut child = pair.slave.spawn_command(command)?;
        drop(pair.slave);
        let mut parser = vt100::Parser::new_with_callbacks(24, 120, 0, History::new(Some(id)));
        let result = (|| -> Result<()> {
            let mut read_until = |marker: &str| -> Result<(Activity, Vec<String>)> {
                let deadline = Instant::now() + Duration::from_secs(5);
                let mut bytes = Vec::new();
                while Instant::now() < deadline && bytes.len() < 65536 {
                    let mut buf = [0; 4096];
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            parser.process(&buf[..n]);
                            bytes.extend_from_slice(&buf[..n]);
                            let text = String::from_utf8_lossy(&bytes);
                            if text.contains(marker) {
                                return Ok((
                                    parser.callbacks().activity,
                                    parser.callbacks().entries.iter().cloned().collect(),
                                ));
                            }
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                ErrorKind::WouldBlock | ErrorKind::Interrupted
                            ) =>
                        {
                            std::thread::sleep(Duration::from_millis(10))
                        }
                        Err(e) => return Err(e.into()),
                    }
                }
                anyhow::bail!("{} did not emit {}", exe, marker)
            };
            let ready = format!(";{id};ready");
            let (_, initial) = read_until(&ready)?;
            anyhow::ensure!(initial.is_empty());
            let line = "printf 'profile=%s\\n' \"$NW_TEST_PROFILE\"; /usr/bin/tee /dev/null";
            writer.write_all(format!("{line}\r").as_bytes())?;
            let (status, _) = read_until("profile=loaded")?;
            anyhow::ensure!(status == Activity::Running, "{exe} did not report working");
            writer.write_all(b"interactive-data\r")?;
            let (_, intermediate) = read_until("interactive-data")?;
            anyhow::ensure!(intermediate.iter().all(|entry| entry == line));
            writer.write_all(b"\x04")?;
            let (_, entries) = read_until("test> ")?;
            anyhow::ensure!(
                entries == [line],
                "{exe} returned unexpected entries: {entries:?}"
            );
            writer.write_all(b"exit\r")?;
            Ok(())
        })();
        drop(writer);
        drop(reader);
        drop(pair.master);
        let _ = child.kill();
        child.wait()?;
        result?;
    }
    Ok(())
}
