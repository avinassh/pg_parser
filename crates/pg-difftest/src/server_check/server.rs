//! A throwaway PostgreSQL server, built from the same commit as the oracle.
//!
//! ```text
//!  install-pg.sh            make install of the oracle's tree, once per pin
//!       |                   (cache)/postgres/<tag>-<commit>/install
//!       v
//!  $TMPDIR/pg-difftest-server-<pid>-<n>/     removed by the guard
//!    install/   a copy of the installation, only with --user
//!    data/      initdb -U postgres --auth=trust --encoding=UTF8 --locale=C
//!    socket/    .s.PGSQL.5432; listen_addresses = '' (no TCP)
//!    initdb.log, server.log
//! ```
//!
//! The server is started through a small shell script, its lifeline: the
//! script starts `postgres` in the background and reads its own stdin, a
//! pipe from this process. When the pipe closes, because [`Server`] is
//! dropped or because this process ended in any way (an error, a panic, a
//! signal), the script sends SIGINT, PostgreSQL's fast shutdown, and waits
//! for the server to exit. The script and `postgres` form a process group
//! of their own; if they are still there 30 s after the pipe closed, the
//! guard kills the group. (Each child of the postmaster leads a session of
//! its own, `InitPostmasterChild`, and exits once the postmaster is gone.)
//! Only a process killed by a signal leaves its temporary directory
//! behind, `$TMPDIR/pg-difftest-server-<pid>-<n>`.
//!
//! ## Root
//!
//! `initdb` and `postgres` refuse to run as root. As root, pass `--user
//! NAME`, a user that exists (`useradd -m pgcheck` creates one): both then
//! run as that user through `setpriv` (util-linux), the data and socket
//! directories belong to it, and the installation is copied into the
//! temporary directory first, since the cache may be where the user cannot
//! read it (`/root` is usually mode 700).

use std::fmt::Write as _;
use std::fs::File;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use super::protocol::{Connection, Failure};
use crate::paths;

/// The port, which only names the socket file: the socket directory is the
/// server's own, so no other server can be in the way.
pub const PORT: u16 = 5432;

/// The superuser initdb creates, whatever the operating system user.
pub const SUPERUSER: &str = "postgres";

/// How long the server may take to accept connections, and to stop.
const START_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

/// The lifeline (module docs). `$@` is the server's command line. A
/// background job of a non-interactive shell starts with SIGINT ignored,
/// but the postmaster installs its own handler (postmaster.c L551 at the
/// pin), so SIGINT still asks it for a fast shutdown. Once the server has
/// exited and been waited for, its pid may be reused, so the reader that
/// would signal it goes too.
const LIFELINE: &str = r#"exec 3<&0 0</dev/null
"$@" 3<&- &
pid=$!
{ read -r line <&3; kill -INT "$pid" 2>/dev/null; } &
reader=$!
wait "$pid"
status=$?
kill "$reader" 2>/dev/null
exit "$status"
"#;

/// The user initdb and postgres run as, when it is not the current one.
#[derive(Clone, Debug)]
pub struct RunAs {
    pub name: String,
    uid: u32,
    gid: u32,
}

impl RunAs {
    /// Who runs the server, given `--user`: `None` for the current user.
    /// Fails for root without `--user`, since PostgreSQL refuses to run as
    /// root, and for `--user` without root, since only root can switch.
    pub fn choose(user: Option<&str>) -> Result<Option<RunAs>, String> {
        let me = id(&["-u"])?;
        let Some(name) = user else {
            if me == 0 {
                return Err(ROOT_HELP.into());
            }
            return Ok(None);
        };
        let uid = id(&["-u", name])?;
        if uid == me && me != 0 {
            return Ok(None);
        }
        if uid == 0 {
            return Err(format!(
                "--user {name}: PostgreSQL refuses to run as root; {ROOT_HELP_USER}"
            ));
        }
        if me != 0 {
            return Err(format!(
                "--user {name}: only root can run the server as another user"
            ));
        }
        let gid = id(&["-g", name])?;
        Ok(Some(RunAs {
            name: name.to_owned(),
            uid,
            gid,
        }))
    }
}

const ROOT_HELP: &str = "initdb and postgres refuse to run as root: pass --user NAME, \
     a user to run them as (`useradd -m pgcheck` creates one)";
const ROOT_HELP_USER: &str = "name another user (`useradd -m pgcheck` creates one)";

/// `id <args>`, as a number.
fn id(args: &[&str]) -> Result<u32, String> {
    let out = Command::new("id")
        .args(args)
        .output()
        .map_err(|e| format!("cannot run id: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "id {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.trim()
        .parse()
        .map_err(|_| format!("id {} printed {text:?}", args.join(" ")))
}

/// Runs `crates/pg-oracle/scripts/install-pg.sh` for the pin, which
/// installs the oracle's PostgreSQL build into its prefix in the cache the
/// first time (building it first if needed), and returns the installation.
pub fn install() -> Result<PathBuf, String> {
    let script = paths::workspace_root()?.join("crates/pg-oracle/scripts/install-pg.sh");
    let (_, tag, commit) = paths::pin()?;
    let out = Command::new("bash")
        .arg(&script)
        .arg(&tag)
        .arg(&commit)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cannot run {}: {e}", script.display()))?;
    if !out.status.success() {
        return Err(format!(
            "{} failed ({}); its messages are above",
            script.display(),
            out.status
        ));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let prefix = PathBuf::from(stdout.lines().last().unwrap_or_default());
    if !prefix.join(".done").exists() || !prefix.join("bin/postgres").exists() {
        return Err(format!(
            "{} printed {prefix:?}, which is not a finished installation",
            script.display()
        ));
    }
    Ok(prefix)
}

/// How long each step of [`Server::start`] took.
#[derive(Clone, Copy, Debug, Default)]
pub struct StartTimes {
    pub copy: Duration,
    pub initdb: Duration,
    pub start: Duration,
}

/// A running server; dropping it stops the server and removes its files.
pub struct Server {
    dir: PathBuf,
    socket: PathBuf,
    /// The lifeline script, the leader of the server's process group.
    script: Option<Child>,
    lifeline: Option<ChildStdin>,
    pub times: StartTimes,
}

impl Server {
    /// Creates a cluster from the installation `prefix` in a new temporary
    /// directory and starts a server on it, as `run_as` if given.
    /// `options` are more `name=value` settings for the server (`-c`).
    pub fn start(
        prefix: &Path,
        run_as: Option<&RunAs>,
        options: &[&str],
    ) -> Result<Server, String> {
        let dir = temp_dir(run_as.is_some())?;
        // From here on, dropping `server` removes `dir`.
        let mut server = Server {
            socket: dir.join("socket").join(format!(".s.PGSQL.{PORT}")),
            dir,
            script: None,
            lifeline: None,
            times: StartTimes::default(),
        };
        if server.socket.as_os_str().len() > 107 {
            return Err(format!(
                "the socket path {} is longer than a Unix socket's 107 bytes; \
                 set TMPDIR to a shorter directory",
                server.socket.display()
            ));
        }
        let started = Instant::now();
        let prefix = match run_as {
            // The user may not be able to read the cache (module docs).
            Some(_) => {
                let copy = server.dir.join("install");
                run(Command::new("cp")
                    .arg("-R")
                    .arg("-p")
                    .arg(prefix)
                    .arg(&copy))?;
                copy
            }
            None => prefix.to_path_buf(),
        };
        server.times.copy = started.elapsed();

        let data = server.dir.join("data");
        let socket_dir = server.dir.join("socket");
        for dir in [&data, &socket_dir] {
            std::fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                .map_err(|e| format!("{}: {e}", dir.display()))?;
            if let Some(user) = run_as {
                std::os::unix::fs::chown(dir, Some(user.uid), Some(user.gid))
                    .map_err(|e| format!("chown {}: {e}", dir.display()))?;
            }
        }

        let started = Instant::now();
        let log = server.dir.join("initdb.log");
        let status = command(run_as, &prefix.join("bin/initdb"))
            .arg("-D")
            .arg(&data)
            .args([
                "-U",
                SUPERUSER,
                "--auth=trust",
                "--encoding=UTF8",
                "--locale=C",
            ])
            .args(["--no-sync", "--no-instructions"])
            // initdb links libpq, whose rpath is the original prefix.
            .env("LD_LIBRARY_PATH", prefix.join("lib"))
            .stdin(Stdio::null())
            .stdout(log_file(&log)?)
            .stderr(log_file(&log)?)
            .status()
            .map_err(|e| format!("cannot run initdb: {e}"))?;
        if !status.success() {
            return Err(format!("initdb failed ({status}):\n{}", tail(&log)));
        }
        server.times.initdb = started.elapsed();

        let started = Instant::now();
        let log = server.dir.join("server.log");
        let mut script = command(run_as, Path::new("sh"));
        script
            .arg("-c")
            .arg(LIFELINE)
            .arg("sh")
            .arg(prefix.join("bin/postgres"))
            .arg("-D")
            .arg(&data)
            .arg("-k")
            .arg(&socket_dir)
            .args(["-p", &PORT.to_string(), "-c", "listen_addresses="]);
        for option in options {
            script.args(["-c", option]);
        }
        let mut child = script
            .stdin(Stdio::piped())
            .stdout(log_file(&log)?)
            .stderr(log_file(&log)?)
            .process_group(0)
            .spawn()
            .map_err(|e| format!("cannot start the server: {e}"))?;
        server.lifeline = child.stdin.take();
        server.script = Some(child);
        server.wait_until_ready(&log)?;
        server.times.start = started.elapsed();
        Ok(server)
    }

    /// The socket file to connect to.
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// The last lines of the server's log, for a report.
    pub fn log_tail(&self) -> String {
        tail(&self.dir.join("server.log"))
    }

    /// The server's log from byte `offset` on, and its length now.
    pub fn log_from(&self, offset: u64) -> (String, u64) {
        let bytes = std::fs::read(self.dir.join("server.log")).unwrap_or_default();
        let start = usize::try_from(offset).map_or(bytes.len(), |o| o.min(bytes.len()));
        let text = String::from_utf8_lossy(&bytes[start..]).into_owned();
        (text, u64::try_from(bytes.len()).unwrap_or(u64::MAX))
    }

    /// Whether the server is still running.
    pub fn is_running(&mut self) -> bool {
        matches!(self.script.as_mut().map(Child::try_wait), Some(Ok(None)))
    }

    fn wait_until_ready(&mut self, log: &Path) -> Result<(), String> {
        let started = Instant::now();
        loop {
            if !self.is_running() {
                return Err(format!("the server did not start:\n{}", tail(log)));
            }
            match Connection::connect(
                &self.socket,
                &[("user", SUPERUSER), ("database", "postgres")],
                Duration::from_secs(10),
            ) {
                Ok(conn) => {
                    conn.terminate();
                    return Ok(());
                }
                // Not listening yet, or still starting up (57P03).
                Err(Failure::Io(_)) | Err(Failure::Refused(_))
                    if started.elapsed() < START_TIMEOUT =>
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => {
                    return Err(format!(
                        "the server does not accept connections ({e}):\n{}",
                        tail(log)
                    ));
                }
            }
        }
    }

    /// Stops the server (module docs), removes the temporary directory and
    /// says how the server stopped. Stopping it again does nothing.
    pub fn stop(&mut self) -> String {
        self.lifeline = None;
        let mut how = String::from("not running");
        if let Some(mut script) = self.script.take() {
            let started = Instant::now();
            while matches!(script.try_wait(), Ok(None)) && started.elapsed() < STOP_TIMEOUT {
                std::thread::sleep(Duration::from_millis(20));
            }
            how = if matches!(script.try_wait(), Ok(None)) {
                // The script leads the group; `postgres` is in it.
                let group = format!("-{}", script.id());
                let _ = Command::new("kill")
                    .args(["-s", "KILL", "--", &group])
                    .status();
                let _ = script.wait();
                format!("killed, {STOP_TIMEOUT:?} after asking it to stop")
            } else {
                format!("stopped (fast shutdown) in {:.1?}", started.elapsed())
            };
        }
        // The postmaster's children may still be exiting and writing.
        for _ in 0..50 {
            match std::fs::remove_dir_all(&self.dir) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                _ => return how,
            }
        }
        eprintln!(
            "server-check: could not remove {}; remove it by hand",
            self.dir.display()
        );
        how
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A new directory under the system's temporary directory, readable by
/// others when another user has to reach into it.
fn temp_dir(shared: bool) -> Result<PathBuf, String> {
    let base = std::env::temp_dir();
    for n in 0..1000 {
        let dir = base.join(format!("pg-difftest-server-{}-{n}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                let mode = if shared { 0o755 } else { 0o700 };
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode))
                    .map_err(|e| format!("{}: {e}", dir.display()))?;
                return Ok(dir);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err(format!("cannot create a directory in {}", base.display()))
}

/// `program`, as `run_as` if given, with an environment that names nothing
/// PostgreSQL would read (`PGDATA`, `PGPORT`, `LANG`, ...).
fn command(run_as: Option<&RunAs>, program: &Path) -> Command {
    let mut cmd = match run_as {
        Some(user) => {
            let mut cmd = Command::new("setpriv");
            cmd.arg(format!("--reuid={}", user.uid))
                .arg(format!("--regid={}", user.gid))
                .arg("--init-groups")
                .arg("--")
                .arg(program);
            cmd
        }
        None => Command::new(program),
    };
    cmd.env_clear().env(
        "PATH",
        std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into()),
    );
    cmd
}

fn log_file(path: &Path) -> Result<File, String> {
    File::options()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn run(cmd: &mut Command) -> Result<(), String> {
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {cmd:?}: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{cmd:?} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// The last lines of a log file.
fn tail(path: &Path) -> String {
    let text = std::fs::read(path).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::new();
    for line in &lines[lines.len().saturating_sub(30)..] {
        let _ = writeln!(out, "  {line}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_and_unknown_users_cannot_run_the_server() {
        assert!(RunAs::choose(Some("root")).is_err());
        assert!(RunAs::choose(Some("no-such-user-for-pg-difftest")).is_err());
        // Root has to name a user; anyone else runs it as themselves.
        let root = id(&["-u"]).expect("id -u") == 0;
        assert_eq!(RunAs::choose(None).is_err(), root);
    }

    #[test]
    fn tail_keeps_the_last_thirty_lines_indented() {
        let dir = temp_dir(false).expect("a temporary directory");
        let log = dir.join("server.log");
        let text: String = (1..=40).map(|n| format!("line {n}\n")).collect();
        std::fs::write(&log, text).expect("write the log");
        let tail = tail(&log);
        assert!(tail.starts_with("  line 11\n"), "{tail}");
        assert!(tail.ends_with("  line 40\n"), "{tail}");
        std::fs::remove_dir_all(&dir).expect("remove the directory");
    }
}
