//! Typing asides into agent sessions (a `deliver::plan`'s steps: `dirijor`, AppleScript, the
//! terminals' own commands, the clipboard), and starting new sessions: a script that runs the agent
//! with the aside as its first message, in a new window of Terminal (the default), Ghostty or iTerm,
//! typed into the user's own shell, run by a new window of WezTerm or kitty, or as a session of
//! Diri. Always off the main thread: an AppleScript waits for the user to say whether
//! asides may control that app (the first time), up to two minutes.
//!
//! The app is launched by Launch Services with a bare PATH, so the agents (installed with npm,
//! Homebrew, their own installers) are found through the user's login shell, which has the PATH
//! their terminal has.

use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use asides_core::agents::AgentKind;
use asides_core::deliver::{self, Step};
use asides_core::sessions::Host;

use crate::clipboard;

/// How long the login shell may take to say which agents are installed.
const SHELL_TIMEOUT: Duration = Duration::from_secs(15);
/// How long an AppleScript may run: the first, the user answers whether asides may control the app.
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(150);
/// How long Diri 2's daemon socket may take to accept input.
const DIRI_TIMEOUT: Duration = Duration::from_secs(5);
/// Diri 2's `Dterm_Frame::Input` tag (`dterm_wire.odin`).
const DTERM_INPUT: u8 = 10;
/// Largest initial frame accepted from Diri 2's daemon (64 MiB, matching its own client cap).
const DTERM_MAX_FRAME: u32 = 64 * 1024 * 1024;

/// The app sessions open in: the configured one, or Terminal.
pub fn app(configured: &str) -> String {
    match configured.trim() {
        "" => "Terminal".into(),
        name => deliver::TERMINALS
            .iter()
            .find(|t| t.eq_ignore_ascii_case(name))
            .map_or("Terminal".into(), |t| t.to_string()),
    }
}

/// Diri 1's command (`dirijor`), in its bundle.
pub fn dirijor() -> PathBuf {
    deliver::app_bundle("Diri")
        .map(|app| app.join("Contents/Resources/bin/dirijor"))
        .unwrap_or_else(|| "dirijor".into())
}

/// Diri 2's executable (`diri-odin`), in its bundle, when Diri 2 is installed.
fn diri_odin() -> Option<PathBuf> {
    deliver::app_bundle("Diri").map(|app| app.join("Contents/MacOS/diri-odin")).filter(|p| p.is_file())
}

/// Runs a delivery plan's steps, in order. The clipboard, if a step used it, is put back even when a
/// step fails.
pub fn run_steps(steps: &[Step]) -> Result<()> {
    let mut kept: Option<clipboard::Snapshot> = None;
    let result = steps.iter().try_for_each(|step| run_step(step, &mut kept));
    if let Some(snapshot) = kept {
        clipboard::restore(&snapshot);
    }
    result
}

fn run_step(step: &Step, kept: &mut Option<clipboard::Snapshot>) -> Result<()> {
    match step {
        Step::Pty { .. } | Step::Konsole { .. } => bail!("that's how Linux's terminals are typed into"),
        Step::Run { program, args, stdin } => {
            let mut child = Command::new(program)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .with_context(|| format!("could not run {}", program.display()))?;
            if let Some(text) = stdin {
                child.stdin.take().context("no stdin")?.write_all(text.as_bytes())?;
            }
            drop(child.stdin.take());
            let out = child.wait_with_output()?;
            if !out.status.success() {
                bail!("{}", last_line(&out.stderr, "it failed"));
            }
        }
        Step::Script(script) => applescript(script)?,
        Step::ClipboardImage(path) => {
            if kept.is_none() {
                *kept = Some(clipboard::snapshot());
            }
            clipboard::put_png(&fs::read(path).with_context(|| format!("could not read {}", path.display()))?);
        }
        Step::RestoreClipboard => {
            if let Some(snapshot) = kept.take() {
                clipboard::restore(&snapshot);
            }
        }
        Step::Wait(duration) => std::thread::sleep(*duration),
        Step::Console { .. } => bail!("consoles are typed into on Windows only"),
        Step::Diri { socket, session, text } => diri_input(socket, session, text)?,
    }
    Ok(())
}

/// Types `text` into a Diri 2 terminal (`session`) over its daemon's terminal socket
/// (`{socket}.term`): attaches with `keep_size: true` so the pane keeps its dimensions, sends a
/// `Dterm_Frame::Input` frame, and waits for the daemon to drain and close after half-closing.
fn diri_input(socket: &Path, session: &str, text: &str) -> Result<()> {
    let mut term = socket.as_os_str().to_os_string();
    term.push(".term");
    let mut stream = UnixStream::connect(&term).context("could not reach Diri")?;
    let _ = stream.set_read_timeout(Some(DIRI_TIMEOUT));
    let _ = stream.set_write_timeout(Some(DIRI_TIMEOUT));
    let attach = serde_json::json!({ "op": "term_attach", "id": session, "keep_size": true });
    stream.write_all(format!("{attach}\n").as_bytes()).context("could not attach to the Diri session")?;
    // The daemon sends an initial frame (Snapshot/Info, kinds 1..=6) if the session exists, and
    // closes the connection otherwise.
    let mut hdr = [0u8; 5];
    stream.read_exact(&mut hdr).map_err(|_| anyhow::anyhow!("Couldn't find that session in Diri."))?;
    let kind = hdr[0];
    let len = u32::from_le_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]);
    if !(1..=6).contains(&kind) || len > DTERM_MAX_FRAME {
        bail!("Diri gave an unexpected reply.");
    }
    io::copy(&mut (&mut stream).take(u64::from(len)), &mut io::sink())
        .context("Diri closed the connection before taking the message")?;
    let payload_len = u32::try_from(text.len()).context("aside is too large for Diri")?;
    let mut frame = Vec::with_capacity(5 + text.len());
    frame.push(DTERM_INPUT);
    frame.extend_from_slice(&payload_len.to_le_bytes());
    frame.extend_from_slice(text.as_bytes());
    stream.write_all(&frame).context("could not type into the Diri session")?;
    stream.flush().context("could not flush input to Diri")?;
    let _ = stream.shutdown(Shutdown::Write);
    // Wait for the daemon to finish reading our input frame and close the socket.
    let mut sink = [0u8; 4096];
    while matches!(stream.read(&mut sink), Ok(n) if n > 0) {}
    Ok(())
}

/// Runs an AppleScript (its source on standard input), and says what went wrong.
fn applescript(script: &str) -> Result<()> {
    let mut child = Command::new("/usr/bin/osascript")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not run osascript")?;
    child.stdin.take().context("no stdin")?.write_all(script.as_bytes())?;
    let Some(out) = finished(child, SCRIPT_TIMEOUT)? else {
        bail!("macOS didn't let asides control the app in time (System Settings → Privacy & Security → Automation)");
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("-1743") || err.contains("Not authorized") {
            bail!("asides may not control that app: allow it in System Settings → Privacy & Security → Automation");
        }
        // `… execution error: Couldn't find its tab in Terminal. (-2700)`
        let line = last_line(&out.stderr, "the AppleScript failed");
        let message = line.split("execution error: ").nth(1).unwrap_or(&line);
        bail!("{}", message.split(" (-").next().unwrap_or(message).trim());
    }
    Ok(())
}

fn last_line(bytes: &[u8], otherwise: &str) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or(otherwise).trim().to_string()
}

/// Starts `agent` in `dir` in `terminal` (one of `deliver::TERMINALS`) with `message` as its
/// first message; `readable`: folders it may read without asking (the aside's screenshots).
/// Returns the launch's id (`ASIDES_LAUNCH` in the agent's environment).
pub fn start_session(
    terminal: &str,
    agent: AgentKind,
    dir: &Path,
    message: &str,
    extra: &[String],
    readable: &[PathBuf],
) -> Result<String> {
    let scripts = asides_core::paths::launch_dir();
    fs::create_dir_all(&scripts)?;
    let launch = format!("{}-{}", agent.program(), now_ms());
    let script = scripts.join(format!("{launch}.sh"));
    let source = deliver::launch_script(agent, dir, message, extra, &launch, readable).map_err(anyhow::Error::msg)?;
    fs::write(&script, source)?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
    let line = deliver::launch_line(&script);
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match app(terminal).as_str() {
        "Diri" => {
            if let Some(odin) = diri_odin() {
                let _ = fs::remove_file(&script);
                let Some(kind) = deliver::diri_kind(agent) else {
                    bail!("Diri can't start {} directly; pick another terminal in Settings → Sessions", agent.name());
                };
                let mut cmd = Command::new(&odin);
                cmd.args(["--open-session", "--kind", kind, "--cwd"]).arg(dir).args([
                    "--title",
                    &format!("{} ({name})", agent.name()),
                    "--prompt",
                    message,
                ]);
                let extra_args = deliver::diri_extra_args(agent, extra, readable);
                if !extra_args.is_empty() {
                    let joined = extra_args
                        .iter()
                        .map(|a| if a.contains(char::is_whitespace) { deliver::sh_quote(a) } else { a.clone() })
                        .collect::<Vec<_>>()
                        .join(" ");
                    cmd.args(["--extra-args", &joined]);
                }
                let out = cmd.output().context("could not run Diri")?;
                if !out.status.success() {
                    bail!("Diri didn't start the session: {}", last_line(&out.stderr, "it failed"));
                }
            } else {
                let out = Command::new(dirijor())
                    .args(["session", "run", "--title", &format!("{} ({name})", agent.name()), "--cwd"])
                    .arg(dir)
                    .args(["--", "/bin/sh"])
                    .arg(&script)
                    .output()
                    .context("could not run Diri's dirijor")?;
                if !out.status.success() {
                    let _ = fs::remove_file(&script);
                    bail!("Diri didn't start the session: {}", last_line(&out.stderr, "it failed"));
                }
            }
            let _ = Command::new("open").args(["-a", "Diri"]).status();
        }
        app @ ("WezTerm" | "kitty") => {
            let program = ["/bin/sh".to_string(), script.to_string_lossy().into_owned()];
            let args = deliver::open_terminal_args(app, dir, &program).context("no way to open it")?;
            let out = Command::new("/usr/bin/open").args(&args).output().context("could not run open")?;
            if !out.status.success() {
                let _ = fs::remove_file(&script);
                bail!("{app} didn't open: {}", last_line(&out.stderr, "it failed"));
            }
        }
        other => {
            let host = match other {
                "Ghostty" => Host::Ghostty,
                "iTerm" => Host::ITerm,
                _ => Host::Terminal,
            };
            let script_source = deliver::open_terminal_script(&host, dir, &line).context("no way to open it")?;
            if let Err(err) = applescript(&script_source) {
                let _ = fs::remove_file(&script);
                return Err(err);
            }
            let _ = Command::new("open").args(["-a", other]).status();
        }
    }
    Ok(launch)
}

/// What `child` wrote, once it ends (it's waited on, on a thread of its own), or `None` when it
/// takes longer than `timeout`: it's stopped then.
fn finished(child: Child, timeout: Duration) -> Result<Option<Output>> {
    let pid = child.id() as libc::pid_t;
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(child.wait_with_output());
    });
    match ended.recv_timeout(timeout) {
        Ok(out) => Ok(Some(out?)),
        Err(_) => {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            Ok(None)
        }
    }
}

/// The agents installed for the user that new sessions start with: programs on their login
/// shell's PATH.
pub fn installed_agents() -> Vec<AgentKind> {
    let child = match login_shell("printf '%s' \"$PATH\"").stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
        Ok(child) => child,
        Err(_) => return Vec::new(),
    };
    let Ok(Some(out)) = finished(child, SHELL_TIMEOUT) else { return Vec::new() };
    let path = String::from_utf8_lossy(&out.stdout);
    // Interactive shells may print a banner first: the PATH is the last line.
    let path = path.lines().last().unwrap_or_default();
    AgentKind::ALL.into_iter().filter(|kind| kind.launches() && on_path(path, kind.program())).collect()
}

/// Whether `program` is an executable file in one of `path`'s directories.
fn on_path(path: &str, program: &str) -> bool {
    std::env::split_paths(path)
        .any(|dir| fs::metadata(dir.join(program)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
}

/// `$SHELL -ilc command`: interactive too, since many people set their PATH in `.zshrc`.
fn login_shell(command: &str) -> Command {
    let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
    let mut process = Command::new(shell);
    process.args(["-ilc", command]).stdin(Stdio::null());
    process
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_terminal_apps() {
        assert_eq!(app(" ghostty "), "Ghostty");
        assert_eq!(app(""), "Terminal");
        assert_eq!(app("Warp"), "Terminal", "only apps asides can type into");
        assert!(deliver::installed_terminals().contains(&"Terminal"));
    }

    #[test]
    fn runs_steps_and_says_what_failed() {
        let ok = Step::Run {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "cat >/dev/null".into()],
            stdin: Some("hi".into()),
        };
        run_steps(&[ok, Step::Wait(Duration::from_millis(1))]).unwrap();
        let fail = Step::Run {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), "echo nope >&2; exit 3".into()],
            stdin: None,
        };
        assert_eq!(run_steps(&[fail]).unwrap_err().to_string(), "nope");
    }

    /// Types an aside into a Diri session of your own (its agent found as the app finds it), as the
    /// app does: `ASIDES_DELIVER=<aside folder> ASIDES_DELIVER_TO=<Diri session id> cargo test -p
    /// asides-app types_into_diri -- --ignored`.
    #[test]
    #[ignore]
    fn types_into_diri() {
        let aside = asides_core::history::read(Path::new(&std::env::var("ASIDES_DELIVER").unwrap())).unwrap();
        let to = std::env::var("ASIDES_DELIVER_TO").unwrap();
        let session = asides_core::sessions::discover()
            .into_iter()
            .find(|s| matches!(&s.host, Host::Diri { session, .. } if *session == to))
            .expect("no agent in that Diri session");
        run_steps(&deliver::plan(&session, &aside.parts(), &dirijor()).unwrap()).unwrap();
    }

    /// Starts Claude Code in Diri with a first message, as the app does, in a folder of your own:
    /// `ASIDES_START_IN=<scratch repo> cargo test -p asides-app starts_in_diri -- --ignored`. It
    /// answers in one word.
    #[test]
    #[ignore]
    fn starts_in_diri() {
        let dir = PathBuf::from(std::env::var("ASIDES_START_IN").unwrap());
        let message = "Reply with one word, received, and run no tools.";
        start_session("Diri", AgentKind::Claude, &dir, message, &[], &[std::env::temp_dir()]).unwrap();
    }

    #[test]
    fn types_into_diri_2_socket() {
        use std::io::BufRead;
        use std::os::unix::net::UnixListener;

        let tmp = tempfile::tempdir().unwrap();
        let sock = tmp.path().join("daemon.sock");
        let term = tmp.path().join("daemon.sock.term");
        let listener = UnixListener::bind(&term).unwrap();

        let server = std::thread::spawn(move || {
            // 1. Existing session: read attach JSON, send Snapshot frame, read Input frame.
            let (mut conn, _) = listener.accept().unwrap();
            let mut line = String::new();
            let mut reader = io::BufReader::new(conn.try_clone().unwrap());
            reader.read_line(&mut line).unwrap();
            let attach: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(attach["op"], "term_attach");
            assert_eq!(attach["id"], "dt_42");
            assert_eq!(attach["keep_size"], true);
            // Send a small Snapshot (kind 1) frame.
            let snap = b"DTS2";
            let mut reply = vec![1u8];
            reply.extend_from_slice(&(snap.len() as u32).to_le_bytes());
            reply.extend_from_slice(snap);
            conn.write_all(&reply).unwrap();
            let mut hdr = [0u8; 5];
            reader.read_exact(&mut hdr).unwrap();
            assert_eq!(hdr[0], DTERM_INPUT);
            let len = u32::from_le_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]) as usize;
            let mut payload = vec![0u8; len];
            reader.read_exact(&mut payload).unwrap();
            drop(conn);

            // 2. Missing session: close immediately after reading attach.
            let (conn, _) = listener.accept().unwrap();
            let mut line = String::new();
            io::BufReader::new(&conn).read_line(&mut line).unwrap();
            drop(conn);

            String::from_utf8(payload).unwrap()
        });

        let text = "\x1b[200~hello\rworld\x1b[201~";
        run_steps(&[Step::Diri { socket: sock.clone(), session: "dt_42".into(), text: text.into() }]).unwrap();
        let err = run_steps(&[Step::Diri { socket: sock, session: "dt_missing".into(), text: "hi".into() }])
            .unwrap_err()
            .to_string();
        assert!(err.contains("Couldn't find that session in Diri"), "{err}");
        assert_eq!(server.join().unwrap(), text);
    }

    #[test]
    fn finds_programs_on_a_path() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("codex"), "#!/bin/sh\n").unwrap();
        fs::write(bin.join("claude"), "not executable").unwrap();
        fs::set_permissions(bin.join("codex"), fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("/nonexistent:{}", bin.display());
        assert!(on_path(&path, "codex"));
        assert!(!on_path(&path, "claude"));
        assert!(!on_path(&path, "opencode"));
    }
}
