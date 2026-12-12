// SPDX-License-Identifier: MIT OR Apache-2.0
//! Background install/uninstall jobs with live terminal logs and progress.
use crate::system::{argv_to_shell, which};
use std::io::{BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Running,
    Done,
    Failed(String),
}

pub struct Shared {
    pub log: Vec<String>,
    pub status: Status,
    pub progress: Option<u8>,
    prev_temp: bool,
    /// A command to run in the real terminal once the job succeeds (needs sudo): (title, cmd).
    pub followup: Option<(String, String)>,
}

impl Shared {
    fn push_line(&mut self, line: String, temp: bool) {
        if let Some(p) = parse_percent(&line) {
            self.progress = Some(p);
        }
        if self.prev_temp && !self.log.is_empty() {
            *self.log.last_mut().unwrap() = line;
        } else {
            self.log.push(line);
        }
        self.prev_temp = temp;
        if self.log.len() > 5000 {
            self.log.drain(..1000);
        }
    }
}

/// The last percentage in a line: `45%`, `45.2%` (curl's progress bar).
fn parse_percent(s: &str) -> Option<u8> {
    let b = s.as_bytes();
    let mut found = None;
    for (i, &c) in b.iter().enumerate() {
        if c == b'%' {
            let mut j = i;
            while j > 0 && (b[j - 1].is_ascii_digit() || b[j - 1] == b'.') {
                j -= 1;
            }
            if j < i {
                if let Ok(v) = s[j..i].trim_start_matches('.').parse::<f64>() {
                    if (0.0..=100.0).contains(&v) {
                        found = Some(v as u8);
                    }
                }
            }
        }
    }
    found
}

#[derive(Clone)]
pub struct Ctx {
    shared: Arc<Mutex<Shared>>,
}

impl Ctx {
    /// After the job succeeds, pause the UI and run `cmd` in the terminal.
    pub fn set_followup(&self, title: impl Into<String>, cmd: impl Into<String>) {
        self.shared.lock().unwrap().followup = Some((title.into(), cmd.into()));
    }

    pub fn log(&self, s: impl Into<String>) {
        let mut sh = self.shared.lock().unwrap();
        sh.prev_temp = false;
        sh.push_line(s.into(), false);
    }

    /// Run a command, streaming its output into the job log.
    /// When `script` is available the command gets a pseudo-terminal so tools
    /// like flatpak print their real progress bars.
    pub fn run(&self, argv: &[String], env: &[(String, String)]) -> Result<(), String> {
        if which(&argv[0]).is_none() {
            let m = format!("{} is not installed", argv[0]);
            self.log(format!("error: {m}"));
            return Err(m);
        }
        let shown: String = env.iter().map(|(k, v)| format!("{k}={v} ")).collect();
        self.log(format!("$ {}{}", shown, argv_to_shell(argv)));
        let mut cmd = if which("script").is_some() {
            let mut c = Command::new("script");
            c.args(["-qefc", &argv_to_shell(argv), "/dev/null"]);
            c
        } else {
            let mut c = Command::new(&argv[0]);
            c.args(&argv[1..]);
            c
        };
        cmd.envs(env.iter().cloned())
            .env("COLUMNS", "100")
            .env("LINES", "40")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let _stdin = child.stdin.take(); // keep open so `script` never sees EOF
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let s1 = self.shared.clone();
        let s2 = self.shared.clone();
        let t1 = std::thread::spawn(move || pump(out, s1));
        let t2 = std::thread::spawn(move || pump(err, s2));
        let status = child.wait().map_err(|e| e.to_string())?;
        drop(_stdin);
        let _ = t1.join();
        let _ = t2.join();
        if status.success() {
            Ok(())
        } else {
            let m = format!(
                "command exited with {}",
                status
                    .code()
                    .map(|c| c.to_string())
                    .unwrap_or("signal".into())
            );
            self.log(m.clone());
            Err(m)
        }
    }
}

/// Byte pump that strips ANSI escapes and treats `\r` as "overwrite this line".
fn pump(r: impl Read, shared: Arc<Mutex<Shared>>) {
    let mut cur: Vec<u8> = Vec::new();
    let mut esc = 0u8; // 0 none, 1 after ESC, 2 in CSI, 3 in OSC
    let mut cr_pending = false;
    let flush = |cur: &mut Vec<u8>, temp: bool| {
        let line = String::from_utf8_lossy(cur).trim_end().to_string();
        cur.clear();
        if !line.trim().is_empty() {
            shared.lock().unwrap().push_line(line, temp);
        }
    };
    for b in BufReader::new(r).bytes() {
        let Ok(b) = b else { break };
        match esc {
            1 => {
                esc = match b {
                    b'[' => 2,
                    b']' => 3,
                    _ => 0,
                };
                continue;
            }
            2 => {
                if (0x40..=0x7e).contains(&b) {
                    esc = 0;
                }
                continue;
            }
            3 => {
                if b == 0x07 || b == 0x1b {
                    esc = 0;
                }
                continue;
            }
            _ => {}
        }
        match b {
            0x1b => esc = 1,
            b'\r' => cr_pending = true,
            b'\n' => {
                cr_pending = false;
                flush(&mut cur, false);
            }
            _ => {
                if cr_pending {
                    cr_pending = false;
                    flush(&mut cur, true);
                }
                if b >= 0x20 || b == b'\t' || b >= 0x80 {
                    cur.push(b);
                }
            }
        }
    }
    flush(&mut cur, false);
}

pub struct Job {
    pub id: usize,
    pub title: String,
    pub app_id: Option<String>,
    pub verb: &'static str,
    pub shared: Arc<Mutex<Shared>>,
    pub notified: bool,
}

impl Job {
    pub fn status(&self) -> Status {
        self.shared.lock().unwrap().status.clone()
    }
    pub fn progress(&self) -> Option<u8> {
        self.shared.lock().unwrap().progress
    }
}

#[derive(Default)]
pub struct Jobs {
    pub list: Vec<Job>,
    next: usize,
}

impl Jobs {
    pub fn spawn<F>(
        &mut self,
        title: String,
        app_id: Option<String>,
        verb: &'static str,
        f: F,
    ) -> usize
    where
        F: FnOnce(&Ctx) -> Result<(), String> + Send + 'static,
    {
        let shared = Arc::new(Mutex::new(Shared {
            log: Vec::new(),
            status: Status::Running,
            progress: None,
            prev_temp: false,
            followup: None,
        }));
        let ctx = Ctx {
            shared: shared.clone(),
        };
        std::thread::spawn(move || {
            let r = f(&ctx);
            let mut sh = ctx.shared.lock().unwrap();
            match r {
                Ok(()) => {
                    sh.progress = Some(100);
                    sh.prev_temp = false;
                    sh.push_line("✔ finished successfully".into(), false);
                    sh.status = Status::Done;
                }
                Err(e) => {
                    sh.prev_temp = false;
                    sh.push_line(format!("✘ failed: {e}"), false);
                    sh.status = Status::Failed(e);
                }
            }
        });
        self.next += 1;
        let id = self.next;
        self.list.push(Job {
            id,
            title,
            app_id,
            verb,
            shared,
            notified: false,
        });
        id
    }

    pub fn get(&self, id: usize) -> Option<&Job> {
        self.list.iter().find(|j| j.id == id)
    }

    pub fn active_for(&self, app_id: &str) -> Option<&Job> {
        self.list
            .iter()
            .rev()
            .find(|j| j.app_id.as_deref() == Some(app_id) && j.status() == Status::Running)
    }

    pub fn running(&self) -> usize {
        self.list
            .iter()
            .filter(|j| j.status() == Status::Running)
            .count()
    }

    pub fn clear_finished(&mut self) {
        self.list.retain(|j| j.status() == Status::Running);
    }
}

#[cfg(test)]
mod tests {
    use super::parse_percent;

    #[test]
    fn percentages() {
        assert_eq!(parse_percent("Downloading 12% then 45%"), Some(45));
        assert_eq!(parse_percent("no progress"), None);
        assert_eq!(parse_percent("bogus 250%"), None);
        assert_eq!(parse_percent("######## 45.2%"), Some(45));
    }
}
