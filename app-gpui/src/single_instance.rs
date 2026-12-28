//! One LinX per desktop session. The first instance holds an exclusive lock
//! in the user's runtime directory and listens on a private socket next to
//! it. A later launch (application menu, terminal, a second login autostart)
//! asks that instance to show its window and exits before it touches
//! PipeWire or the Studio, so two copies never compete for the device.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::{
        fs::{FileTypeExt, OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant},
};

const LOCK: &str = "linx.lock";
const SOCKET: &str = "linx-instance.sock";
/// A starting first instance binds its socket right after taking the lock.
const CONNECT_WAIT: Duration = Duration::from_secs(3);
const MAX_PENDING: usize = 16;
const REQUEST_WAIT: Duration = Duration::from_millis(500);
const MAX_TOKEN: usize = 4095;

pub fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= MAX_TOKEN && !token.as_bytes().contains(&0)
}

/// What a launch should do.
pub enum Claim {
    /// This is the only LinX: keep the guard for the process lifetime.
    Primary(Instance),
    /// Another LinX is running; the result of asking it to show (or to stay
    /// hidden). Never start a second copy, even when it did not answer.
    Running(io::Result<()>),
}

/// Held by the running LinX.
pub struct Instance {
    _lock: File,
    listener: UnixListener,
    pending: Mutex<Vec<Incoming>>,
    socket: PathBuf,
}

/// A request from a later launch.
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub enum Request {
    /// Bring the window up (an ordinary launch), with the launcher's
    /// xdg-activation token when it gave one, so Wayland raises the window.
    Show(Option<String>),
    /// A hidden launch (login autostart): nothing to show.
    Hidden,
    /// `linx --map` (a keyboard shortcut): open or close the Sound map.
    Map(Option<String>),
}

fn runtime_dir() -> io::Result<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "XDG_RUNTIME_DIR is not set"))
}

/// Become the running LinX, or hand this launch to the one already running.
pub fn claim(hidden: bool, map: bool) -> io::Result<Claim> {
    let dir = runtime_dir()?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join(LOCK))?;
    let socket = dir.join(SOCKET);
    match lock.try_lock() {
        Ok(()) => {
            // Holding the lock, any socket left at this path is stale.
            if fs::symlink_metadata(&socket).is_ok_and(|m| m.file_type().is_socket()) {
                fs::remove_file(&socket)?;
            }
            let listener = UnixListener::bind(&socket)?;
            fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
            listener.set_nonblocking(true)?;
            Ok(Claim::Primary(Instance {
                _lock: lock,
                listener,
                pending: Mutex::default(),
                socket,
            }))
        }
        Err(fs::TryLockError::WouldBlock) => Ok(Claim::Running(forward(&socket, {
            let token = std::env::var("XDG_ACTIVATION_TOKEN")
                .ok()
                .filter(|t| valid_token(t));
            if map {
                Request::Map(token)
            } else if hidden {
                Request::Hidden
            } else {
                Request::Show(token)
            }
        }))),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

fn forward(socket: &PathBuf, request: Request) -> io::Result<()> {
    let started = Instant::now();
    let mut stream = loop {
        match UnixStream::connect(socket) {
            Ok(stream) => break stream,
            Err(_) if started.elapsed() < CONNECT_WAIT => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Err(error),
        }
    };
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    write_request(&mut stream, request)?;
    // Wait for the acknowledgement so the request is never lost.
    let mut reply = [0u8; 3];
    stream.read_exact(&mut reply)?;
    if &reply != b"ok\n" {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

// Keep the ordinary line protocol for existing launchers. A UTF-8
// token can itself contain spaces or newlines. Frame those bytes with a
// leading zero, destination and little-endian length instead of escaping.
fn write_request(out: &mut impl Write, request: Request) -> io::Result<()> {
    let (verb, target, token) = match request {
        Request::Show(t) => ("show", 1, t),
        Request::Map(t) => ("map", 2, t),
        Request::Hidden => return out.write_all(b"hidden\n"),
    };
    let Some(token) = token else {
        return writeln!(out, "{verb}");
    };
    if !valid_token(&token) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if token.bytes().all(|b| b.is_ascii_graphic()) {
        return writeln!(out, "{verb} {token}");
    }
    let [lo, hi] = (token.len() as u16).to_le_bytes();
    out.write_all(&[0, target, lo, hi])?;
    out.write_all(token.as_bytes())
}

// UnixStream is a byte stream. Keep a partial request across UI ticks,
// without delaying another launcher, the tray or the guarded window.
struct Incoming {
    stream: UnixStream,
    deadline: Instant,
    bytes: [u8; MAX_TOKEN + 6], // "show " plus token and newline
    used: usize,
}

fn parse_request(line: &[u8]) -> Option<Request> {
    if let [0, target, lo, hi, data @ ..] = line {
        if data.len() != u16::from_le_bytes([*lo, *hi]) as usize {
            return None;
        }
        let token = std::str::from_utf8(data).ok()?;
        if !valid_token(token) {
            return None;
        }
        return match *target {
            1 => Some(Request::Show(Some(token.to_owned()))),
            2 => Some(Request::Map(Some(token.to_owned()))),
            _ => None,
        };
    }
    let text = std::str::from_utf8(line).ok()?.strip_suffix('\n')?;
    let (verb, token) = match text.split_once(' ') {
        Some((verb, token))
            if valid_token(token) && token.bytes().all(|b| b.is_ascii_graphic()) =>
        {
            (verb, Some(token.to_owned()))
        }
        Some(_) => return None,
        None => (text, None),
    };
    match verb {
        "hidden" if token.is_none() => Some(Request::Hidden),
        "map" => Some(Request::Map(token)),
        "show" => Some(Request::Show(token)),
        _ => None,
    }
}

impl Incoming {
    fn new(stream: UnixStream, now: Instant) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            deadline: now + REQUEST_WAIT,
            bytes: [0; MAX_TOKEN + 6],
            used: 0,
        })
    }

    fn poll(&mut self, now: Instant) -> io::Result<Option<Request>> {
        if now >= self.deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        while self.used < self.bytes.len() {
            let tail = &mut self.bytes[self.used..];
            let count = match self.stream.read(tail) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => n,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    return Ok(None);
                }
                Err(e) => return Err(e),
            };
            self.used += count;
            let newline = tail[..count].contains(&b'\n');
            let complete = if self.bytes[0] == 0 {
                if self.used < 4 {
                    continue;
                }
                let len = u16::from_le_bytes([self.bytes[2], self.bytes[3]]) as usize;
                if !(1..=MAX_TOKEN).contains(&len) {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                self.used >= len + 4
            } else {
                newline
            };
            if complete {
                let request =
                    parse_request(&self.bytes[..self.used]).ok_or(io::ErrorKind::InvalidData)?;
                self.stream.write_all(b"ok\n")?;
                return Ok(Some(request));
            }
        }
        Err(io::ErrorKind::InvalidData.into())
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        self.bytes[..self.used].fill(0);
    }
}

impl Instance {
    /// Pending requests from later launches. Bound both work and storage.
    pub fn requests(&self) -> Vec<Request> {
        let now = Instant::now();
        let mut pending = self.pending.lock().unwrap();
        for _ in pending.len()..MAX_PENDING {
            let Ok((stream, _)) = self.listener.accept() else {
                break;
            };
            if let Ok(client) = Incoming::new(stream, now) {
                pending.push(client);
            }
        }
        let mut out = Vec::new();
        pending.retain_mut(|client| match client.poll(now) {
            Ok(None) => true,
            Ok(Some(request)) => {
                out.push(request);
                false
            }
            Err(_) => false,
        });
        out
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragmented_map_waits_for_a_complete_token_and_acknowledges_once() {
        let now = Instant::now();
        let (client, mut writer) = UnixStream::pair().unwrap();
        let mut reader = Incoming::new(client, now).unwrap();
        writer.set_nonblocking(true).unwrap();
        for part in [b"ma".as_slice(), b"p syn", b"thetic"] {
            writer.write_all(part).unwrap();
            assert_eq!(reader.poll(now).unwrap(), None);
            assert_eq!(
                writer.read(&mut [0; 3]).unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
        }
        writer.write_all(b"\n").unwrap();
        assert_eq!(
            reader.poll(now).unwrap(),
            Some(Request::Map(Some("synthetic".into())))
        );
        let mut ack = [0; 3];
        writer.read_exact(&mut ack).unwrap();
        assert_eq!(&ack, b"ok\n");
    }

    #[test]
    fn partial_or_invalid_requests_never_turn_into_show() {
        assert_eq!(parse_request(b"hidden\n"), Some(Request::Hidden));
        assert_eq!(parse_request(b"map\n"), Some(Request::Map(None)));
        assert_eq!(parse_request(b"show\n"), Some(Request::Show(None)));
        let token = "x".repeat(MAX_TOKEN);
        assert_eq!(
            parse_request(format!("show {token}\n").as_bytes()),
            Some(Request::Show(Some(token.clone())))
        );
        assert_eq!(parse_request(format!("map {token}x\n").as_bytes()), None);
        for bad in [
            "",
            "ma",
            "map token",
            "map a b\n",
            "hidden x\n",
            "unknown\n",
            "map\nshow\n",
        ] {
            assert_eq!(parse_request(bad.as_bytes()), None);
        }
    }

    #[test]
    fn extended_tokens_preserve_exact_bytes_across_fragmented_writes() {
        let now = Instant::now();
        let (client, mut writer) = UnixStream::pair().unwrap();
        let mut reader = Incoming::new(client, now).unwrap();
        let token = format!("λ \n{}", "x".repeat(MAX_TOKEN - 4));
        let mut frame = Vec::new();
        write_request(&mut frame, Request::Show(Some(token.clone()))).unwrap();
        for chunk in [&frame[..2], &frame[2..8]] {
            writer.write_all(chunk).unwrap();
            assert_eq!(reader.poll(now).unwrap(), None);
        }
        writer.write_all(&frame[8..]).unwrap();
        assert_eq!(reader.poll(now).unwrap(), Some(Request::Show(Some(token))));
        assert_eq!(
            parse_request(&[0, 2, 1, 0, b' ']),
            Some(Request::Map(Some(" ".into())))
        );
    }

    #[test]
    fn malformed_extended_frames_never_become_console_requests() {
        for frame in [
            &[0, 1, 0, 0][..],
            &[0, 1, 1, 0, 0],
            &[0, 2, 1, 0, 255],
            &[0, 3, 1, 0, b'x'],
            &[0, 1, 1, 0, b'x', b'y'],
        ] {
            assert_eq!(parse_request(frame), None);
        }
        assert!(
            write_request(
                &mut Vec::new(),
                Request::Map(Some("x".repeat(MAX_TOKEN + 1)))
            )
            .is_err()
        );
    }

    #[test]
    fn stale_clients_expire_without_blocking_another_request() {
        let now = Instant::now();
        let (a, mut slow) = UnixStream::pair().unwrap();
        let (b, mut fast) = UnixStream::pair().unwrap();
        let mut first = Incoming::new(a, now).unwrap();
        let mut second = Incoming::new(b, now).unwrap();
        slow.write_all(b"map part").unwrap();
        fast.write_all(b"show synthetic\n").unwrap();
        assert_eq!(first.poll(now).unwrap(), None);
        assert_eq!(
            second.poll(now).unwrap(),
            Some(Request::Show(Some("synthetic".into())))
        );
        assert_eq!(
            first.poll(now + REQUEST_WAIT).unwrap_err().kind(),
            io::ErrorKind::TimedOut
        );
    }
}
