//! A client for PostgreSQL's frontend/backend protocol, version 3.0, with
//! no dependencies (decision D40's reasoning): what `server-check` needs
//! from a server it started itself, and nothing more.
//!
//! * A Unix-domain socket, a StartupMessage and trust authentication
//!   (AuthenticationOk); then ParameterStatus, BackendKeyData and
//!   ReadyForQuery. No TLS, no other authentication method, no TCP.
//! * [`Connection::parse`]: the extended protocol's Parse of an unnamed
//!   statement, then Sync. A Parse never executes anything:
//!   `exec_parse_message` (postgres.c at the pin) runs `raw_parser` on the
//!   whole string, refuses more than one statement ("cannot insert multiple
//!   commands into a prepared statement"), then runs parse analysis and
//!   the rewriter, and stops there.
//! * [`Connection::simple_query`], for `SET` and `SHOW`, which do execute.
//! * ErrorResponse and NoticeResponse, every field kept ([`Report`]).
//!
//! The message formats are those of protocol.sgml at the pin: a type byte,
//! a big-endian `Int32` length that counts itself, then the body; strings
//! end with a NUL.
//!
//! ```text
//!  client                                   server
//!  StartupMessage(user, database, GUCs) -->
//!                                       <-- AuthenticationOk
//!                                       <-- ParameterStatus ... BackendKeyData
//!                                       <-- ReadyForQuery
//!  Parse("", sql, no types), Sync      -->
//!                                       <-- NoticeResponse ...  (in order)
//!                                       <-- ParseComplete | ErrorResponse
//!                                       <-- ReadyForQuery
//! ```

use std::collections::BTreeMap;
use std::io::{self, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

/// Protocol version 3.0 (`PG_PROTOCOL(3, 0)`).
const PROTOCOL_3_0: u32 = 3 << 16;

/// The longest message accepted from the server: the protocol's own limit
/// for a message (`PQ_LARGE_MESSAGE_LIMIT`, 1 GB - 1).
const MAX_MESSAGE: usize = (1 << 30) - 1;

/// An ErrorResponse or a NoticeResponse: every field the server sent
/// (protocol.sgml, "Error and Notice Message Fields"; elog.c's
/// `send_message_to_frontend` at the pin).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// `V`, the severity that is never translated: ERROR, WARNING, NOTICE,
    /// ... (`S` where `V` is missing).
    pub severity: String,
    /// `C`.
    pub sqlstate: String,
    /// `M`.
    pub message: String,
    /// `D`.
    pub detail: Option<String>,
    /// `H`.
    pub hint: Option<String>,
    /// `P`: the 1-based character position in the statement, 0 when the
    /// field is missing (as `PgError::cursor` and the oracle count it).
    pub position: i32,
    /// `W`: the context lines.
    pub context: Option<String>,
    /// `F`: the C file of the `ereport`, such as `scan.l` or `gram.y`.
    pub file: Option<String>,
    /// `L`: its line.
    pub line: Option<String>,
    /// `R`: the C function, such as `scanner_yyerror`.
    pub routine: Option<String>,
    /// Fields this client does not name, as (code, value).
    pub other: Vec<(u8, String)>,
}

impl Report {
    fn read(body: &[u8]) -> Result<Report, String> {
        let mut r = Reader::new(body);
        let mut report = Report::default();
        let mut localized = None;
        loop {
            let code = r.u8()?;
            if code == 0 {
                break;
            }
            let value = r.string()?;
            match code {
                b'S' => localized = Some(value),
                b'V' => report.severity = value,
                b'C' => report.sqlstate = value,
                b'M' => report.message = value,
                b'D' => report.detail = Some(value),
                b'H' => report.hint = Some(value),
                b'P' => {
                    report.position = value
                        .parse()
                        .map_err(|_| format!("a P field of {value:?}"))?;
                }
                b'W' => report.context = Some(value),
                b'F' => report.file = Some(value),
                b'L' => report.line = Some(value),
                b'R' => report.routine = Some(value),
                code => report.other.push((code, value)),
            }
        }
        if report.severity.is_empty() {
            report.severity = localized.unwrap_or_default();
        }
        Ok(report)
    }

    /// `file:line routine`, where the server raised it.
    pub fn location(&self) -> String {
        format!(
            "{}:{} {}",
            self.file.as_deref().unwrap_or("?"),
            self.line.as_deref().unwrap_or("?"),
            self.routine.as_deref().unwrap_or("?")
        )
    }
}

/// The answer to a Parse: the notices in the order they came, then
/// ParseComplete (`Ok`) or the ErrorResponse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseReply {
    pub notices: Vec<Report>,
    pub result: Result<(), Box<Report>>,
}

/// The answer to a simple query: the first column of each row, then the
/// ErrorResponse if there was one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryReply {
    pub rows: Vec<Option<String>>,
    pub notices: Vec<Report>,
    pub error: Option<Report>,
}

/// Why a call has no answer.
#[derive(Debug)]
pub enum Failure {
    /// The connection failed: the socket is gone or refused, the backend
    /// ended (a crash closes the connection), or the read timed out.
    Io(io::Error),
    /// The server said something this client does not understand.
    Protocol(String),
    /// The server refused the connection with this ErrorResponse, such as
    /// FATAL 57P03 while it starts up, or ended the session with it.
    Refused(Box<Report>),
}

/// Whether an I/O error is a read or write that timed out.
pub fn timed_out(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Io(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                write!(f, "the server closed the connection")
            }
            Failure::Io(e) if timed_out(e) => write!(f, "no answer from the server in time"),
            Failure::Io(e) => write!(f, "{e}"),
            Failure::Protocol(e) => write!(f, "protocol error: {e}"),
            Failure::Refused(r) => write!(f, "{} {} {}", r.severity, r.sqlstate, r.message),
        }
    }
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Failure {
        Failure::Io(e)
    }
}

/// One session with a server.
pub struct Connection {
    stream: BufReader<UnixStream>,
    /// What ParameterStatus messages reported, last value wins.
    pub parameters: BTreeMap<String, String>,
    /// The backend's process id, from BackendKeyData.
    pub backend_pid: u32,
}

impl Connection {
    /// Connects to the socket file `socket` (`<dir>/.s.PGSQL.<port>`) and
    /// starts a session with `params` (`user`, `database` and any GUC),
    /// with `timeout` for each read and write.
    pub fn connect(
        socket: &Path,
        params: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<Connection, Failure> {
        let stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let mut conn = Connection {
            stream: BufReader::new(stream),
            parameters: BTreeMap::new(),
            backend_pid: 0,
        };
        let mut body = Vec::new();
        body.extend_from_slice(&PROTOCOL_3_0.to_be_bytes());
        for (name, value) in params {
            put_string(&mut body, name)?;
            put_string(&mut body, value)?;
        }
        body.push(0);
        // The StartupMessage alone has no type byte.
        let len = u32::try_from(body.len() + 4).map_err(|_| proto("startup packet too long"))?;
        let stream = conn.stream.get_mut();
        stream.write_all(&len.to_be_bytes())?;
        stream.write_all(&body)?;
        stream.flush()?;
        loop {
            let (kind, body) = conn.read_message()?;
            match kind {
                b'R' => {
                    let mut r = Reader::new(&body);
                    let code = r.u32().map_err(proto)?;
                    if code != 0 {
                        return Err(proto(format!(
                            "the server asks for authentication method {code}; \
                             only trust (AuthenticationOk) is supported"
                        )));
                    }
                }
                b'K' => {
                    let mut r = Reader::new(&body);
                    conn.backend_pid = r.u32().map_err(proto)?;
                }
                b'E' => {
                    let report = Report::read(&body).map_err(proto)?;
                    return Err(Failure::Refused(Box::new(report)));
                }
                b'Z' => return Ok(conn),
                // NegotiateProtocolVersion: only for options this client
                // does not send; the session goes on at 3.0.
                b'v' => {}
                _ => conn.common(kind, &body, &mut Vec::new())?,
            }
        }
    }

    /// Parses `sql` as an unnamed prepared statement, with no parameter
    /// types: Parse, then Sync. `sql` must not hold a NUL; PostgreSQL
    /// reads up to the first one (decision D6).
    pub fn parse(&mut self, sql: &str) -> Result<ParseReply, Failure> {
        if sql.contains('\0') {
            return Err(proto("a statement cannot hold a NUL"));
        }
        let mut body = Vec::with_capacity(sql.len() + 8);
        body.push(0); // the unnamed statement
        put_string(&mut body, sql)?;
        body.extend_from_slice(&0u16.to_be_bytes()); // no parameter types
        self.send(b'P', &body)?;
        self.send(b'S', &[])?;
        self.flush()?;
        let mut notices = Vec::new();
        let mut result = None;
        loop {
            let (kind, body) = self.read_message()?;
            match kind {
                b'1' => result = Some(Ok(())),
                b'E' => {
                    let report = Box::new(Report::read(&body).map_err(proto)?);
                    // The server closes the connection after these.
                    if matches!(report.severity.as_str(), "FATAL" | "PANIC") {
                        return Err(Failure::Refused(report));
                    }
                    result = Some(Err(report));
                }
                b'Z' => {
                    let result = result.ok_or_else(|| {
                        proto("ReadyForQuery came before ParseComplete or ErrorResponse")
                    })?;
                    return Ok(ParseReply { notices, result });
                }
                _ => self.common(kind, &body, &mut notices)?,
            }
        }
    }

    /// Runs `sql` with the simple query protocol. It executes: use it only
    /// for `SET` and `SHOW`.
    pub fn simple_query(&mut self, sql: &str) -> Result<QueryReply, Failure> {
        let mut body = Vec::new();
        put_string(&mut body, sql)?;
        self.send(b'Q', &body)?;
        self.flush()?;
        let mut reply = QueryReply {
            rows: Vec::new(),
            notices: Vec::new(),
            error: None,
        };
        loop {
            let (kind, body) = self.read_message()?;
            match kind {
                b'T' | b'C' | b'I' => {}
                b'D' => {
                    let mut r = Reader::new(&body);
                    let columns = r.u16().map_err(proto)?;
                    let first = if columns == 0 {
                        None
                    } else {
                        match r.u32().map_err(proto)? {
                            u32::MAX => None,
                            len => Some(r.bytes(len as usize).map_err(proto)?),
                        }
                    };
                    reply
                        .rows
                        .push(first.map(|b| String::from_utf8_lossy(b).into_owned()));
                }
                b'E' => reply.error = Some(Report::read(&body).map_err(proto)?),
                b'Z' => return Ok(reply),
                _ => self.common(kind, &body, &mut reply.notices)?,
            }
        }
    }

    /// Ends the session with Terminate.
    pub fn terminate(mut self) {
        if self.send(b'X', &[]).is_ok() {
            let _ = self.flush();
        }
    }

    /// Messages that can come at any time: NoticeResponse (kept in
    /// `notices`), ParameterStatus and NotificationResponse.
    fn common(&mut self, kind: u8, body: &[u8], notices: &mut Vec<Report>) -> Result<(), Failure> {
        match kind {
            b'N' => notices.push(Report::read(body).map_err(proto)?),
            b'S' => {
                let mut r = Reader::new(body);
                let name = r.string().map_err(proto)?;
                let value = r.string().map_err(proto)?;
                self.parameters.insert(name, value);
            }
            b'A' => {}
            other => {
                return Err(proto(format!(
                    "unexpected message {:?} ({} bytes)",
                    char::from(other),
                    body.len()
                )));
            }
        }
        Ok(())
    }

    fn send(&mut self, kind: u8, body: &[u8]) -> Result<(), Failure> {
        let len = u32::try_from(body.len() + 4).map_err(|_| proto("message too long"))?;
        let stream = self.stream.get_mut();
        stream.write_all(&[kind])?;
        stream.write_all(&len.to_be_bytes())?;
        stream.write_all(body)?;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Failure> {
        Ok(self.stream.get_mut().flush()?)
    }

    fn read_message(&mut self) -> Result<(u8, Vec<u8>), Failure> {
        let mut head = [0u8; 5];
        self.stream.read_exact(&mut head)?;
        let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        if !(4..=MAX_MESSAGE).contains(&len) {
            return Err(proto(format!(
                "message {:?} has length {len}",
                char::from(head[0])
            )));
        }
        let mut body = vec![0u8; len - 4];
        self.stream.read_exact(&mut body)?;
        Ok((head[0], body))
    }
}

fn proto(e: impl Into<String>) -> Failure {
    Failure::Protocol(e.into())
}

fn put_string(out: &mut Vec<u8>, s: &str) -> Result<(), Failure> {
    if s.contains('\0') {
        return Err(proto("a string cannot hold a NUL"));
    }
    out.extend_from_slice(s.as_bytes());
    out.push(0);
    Ok(())
}

/// Reads a message body.
struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Reader { buf, at: 0 }
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&end| end <= self.buf.len())
            .ok_or("message ends early")?;
        let bytes = &self.buf[self.at..end];
        self.at = end;
        Ok(bytes)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        let b = self.bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A NUL-terminated string. Messages are UTF-8 (client_encoding), but
    /// a message can quote bytes of the input that are not; those are
    /// replaced, as the oracle replaces them (`pg_oracle`'s `text`).
    fn string(&mut self) -> Result<String, String> {
        let rest = &self.buf[self.at..];
        let len = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or("unterminated string")?;
        self.at += len + 1;
        Ok(String::from_utf8_lossy(&rest[..len]).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn message(kind: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![kind];
        out.extend_from_slice(&u32::try_from(body.len() + 4).unwrap().to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    fn fields(fields: &[(u8, &str)]) -> Vec<u8> {
        let mut body = Vec::new();
        for (code, value) in fields {
            body.push(*code);
            body.extend_from_slice(value.as_bytes());
            body.push(0);
        }
        body.push(0);
        body
    }

    #[test]
    fn reports_keep_every_field() {
        let body = fields(&[
            (b'S', "FEHLER"),
            (b'V', "ERROR"),
            (b'C', "42601"),
            (b'M', "syntax error at end of input"),
            (b'H', "a hint"),
            (b'P', "14"),
            (b'F', "scan.l"),
            (b'L', "1228"),
            (b'R', "scanner_yyerror"),
            (b'q', "internal"),
        ]);
        let r = Report::read(&body).unwrap();
        assert_eq!(r.severity, "ERROR");
        assert_eq!(r.sqlstate, "42601");
        assert_eq!(r.message, "syntax error at end of input");
        assert_eq!(r.detail, None);
        assert_eq!(r.hint.as_deref(), Some("a hint"));
        assert_eq!(r.position, 14);
        assert_eq!(r.location(), "scan.l:1228 scanner_yyerror");
        assert_eq!(r.other, [(b'q', "internal".to_owned())]);
        // Without V, the localized S stands in; without P, the cursor is 0.
        let r = Report::read(&fields(&[(b'S', "WARNING"), (b'M', "m")])).unwrap();
        assert_eq!((r.severity.as_str(), r.position), ("WARNING", 0));
        assert!(Report::read(&fields(&[(b'P', "x")])).is_err());
        assert!(Report::read(b"Mno terminator").is_err());
    }

    /// A fake server on a socket pair: the client's startup and Parse,
    /// byte for byte, and its reading of the replies.
    #[test]
    fn startup_then_parse() {
        let dir = std::env::temp_dir().join(format!("pg-difftest-protocol-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join(".s.PGSQL.5432");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut len = [0u8; 4];
            s.read_exact(&mut len).unwrap();
            let mut startup = vec![0u8; u32::from_be_bytes(len) as usize - 4];
            s.read_exact(&mut startup).unwrap();
            let mut reply = message(b'R', &0u32.to_be_bytes());
            reply.extend(message(b'S', b"server_version\x0018.7\x00"));
            reply.extend(message(b'K', &[0, 0, 0, 42, 1, 2, 3, 4]));
            reply.extend(message(b'Z', b"I"));
            s.write_all(&reply).unwrap();
            // Parse and Sync.
            let mut parse = vec![0u8; 1 + 4 + 1 + 9 + 2 + 5];
            s.read_exact(&mut parse).unwrap();
            let mut reply = message(
                b'N',
                &fields(&[(b'V', "WARNING"), (b'C', "01000"), (b'M', "w")]),
            );
            reply.extend(message(
                b'E',
                &fields(&[(b'V', "ERROR"), (b'C', "42601"), (b'M', "e"), (b'P', "3")]),
            ));
            reply.extend(message(b'Z', b"I"));
            s.write_all(&reply).unwrap();
            (startup, parse)
        });
        let mut conn = Connection::connect(
            &socket,
            &[("user", "postgres"), ("database", "postgres")],
            Duration::from_secs(10),
        )
        .unwrap();
        assert_eq!(
            conn.parameters.get("server_version").map(String::as_str),
            Some("18.7")
        );
        assert_eq!(conn.backend_pid, 42);
        let reply = conn.parse("SELECT 1").unwrap();
        assert_eq!(reply.notices.len(), 1);
        assert_eq!(reply.notices[0].severity, "WARNING");
        let error = reply.result.unwrap_err();
        assert_eq!((error.sqlstate.as_str(), error.position), ("42601", 3));
        let (startup, parse) = server.join().unwrap();
        assert_eq!(
            startup,
            b"\x00\x03\x00\x00user\x00postgres\x00database\x00postgres\x00\x00"
        );
        assert_eq!(
            parse,
            b"P\x00\x00\x00\x10\x00SELECT 1\x00\x00\x00S\x00\x00\x00\x04"
        );
        assert!(conn.parse("SELECT 1\0").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
