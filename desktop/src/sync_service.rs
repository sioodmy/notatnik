//! Per-user desktop service. Only this process holds the library lock.
use anyhow::{Context, Result, anyhow, bail, ensure};
use directories::ProjectDirs;
use hmac::{Hmac, Mac};
use notatnik_core::Engine;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::Sha256;
use std::{
    collections::VecDeque,
    ffi::OsStr,
    fs::{self, File, OpenOptions, TryLockError},
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;
use uuid::Uuid;
use zeroize::Zeroizing;

const PROTOCOL: &[u8] = b"sputnik/desktop-ipc/v1";
const ENDPOINT: &str = "sync-endpoint.v1";
/// Bump when command or media schema changes so an older running service is
/// replaced instead of rejecting new data.
const IPC_VERSION: u32 = 2;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(20);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);
const STOP_TIMEOUT: Duration = Duration::from_secs(90);
const SYNC_INTERVAL: Duration = Duration::from_secs(30);

fn data_dir() -> Result<PathBuf> {
    let dirs = ProjectDirs::from("", "", "Notatnik").context("Brak katalogu danych")?;
    Ok(dirs.data_local_dir().to_owned())
}

fn instance_lock(dir: &Path) -> Result<Option<File>> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("sync.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

// Discover the dynamic loopback port using a user-private file. NamedTempFile
// creates it with mode 0600 on Unix; Windows inherits the user's LocalAppData ACL.
fn publish_endpoint(dir: &Path, port: u16, key: &[u8; 32]) -> Result<()> {
    let mut file = NamedTempFile::new_in(dir)?;
    file.write_all(&port.to_be_bytes())?;
    file.write_all(key)?;
    file.persist(dir.join(ENDPOINT))?;
    Ok(())
}

fn proof(key: &[u8; 32], role: &[u8], challenges: &[u8; 32]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts a 32-byte key");
    mac.update(PROTOCOL);
    mac.update(role);
    mac.update(challenges);
    mac
}

fn authenticate(mut stream: TcpStream, key: &[u8; 32], server: bool) -> Result<Link> {
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let nonce = Uuid::new_v4();
    let mut challenges = [0; 32];
    let (client_nonce, server_nonce) = challenges.split_at_mut(16);
    if server {
        stream.read_exact(client_nonce)?;
        server_nonce.copy_from_slice(nonce.as_bytes());
        stream.write_all(server_nonce)?;
    } else {
        client_nonce.copy_from_slice(nonce.as_bytes());
        stream.write_all(client_nonce)?;
        stream.read_exact(server_nonce)?;
    }
    let mut received = [0; 32];
    if server {
        stream.write_all(&proof(key, b"server", &challenges).finalize().into_bytes())?;
        stream.read_exact(&mut received)?;
        proof(key, b"client", &challenges)
            .verify_slice(&received)
            .context("Invalid Sputnik client")?;
    } else {
        stream.read_exact(&mut received)?;
        proof(key, b"server", &challenges)
            .verify_slice(&received)
            .context("Invalid Sputnik sync service")?;
        stream.write_all(&proof(key, b"client", &challenges).finalize().into_bytes())?;
    }
    stream.set_read_timeout(None)?;
    stream.set_write_timeout(None)?;
    Ok(Link(BufReader::new(stream)))
}

struct Link(BufReader<TcpStream>);

impl Link {
    fn connect(dir: &Path) -> Result<Self> {
        let mut file = File::open(dir.join(ENDPOINT))?;
        let mut port = [0; 2];
        let mut key = Zeroizing::new([0; 32]);
        file.read_exact(&mut port)?;
        file.read_exact(key.as_mut())?;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, u16::from_be_bytes(port)));
        authenticate(
            TcpStream::connect_timeout(&address, HANDSHAKE_TIMEOUT)?,
            &key,
            false,
        )
    }

    fn send(&mut self, value: &impl Serialize) -> Result<()> {
        let mut output = std::io::BufWriter::new(self.0.get_mut());
        serde_json::to_writer(&mut output, value)?;
        output.write_all(b"\n")?;
        output.flush()?;
        Ok(())
    }

    fn receive<T: DeserializeOwned>(&mut self) -> Result<Option<T>> {
        let mut line = Zeroizing::new(Vec::new());
        if self.0.read_until(b'\n', &mut line)? == 0 {
            return Ok(None);
        }
        ensure!(line.last() == Some(&b'\n'), "Incomplete Sputnik message");
        Ok(Some(serde_json::from_slice(&line)?))
    }

    fn request<T: DeserializeOwned>(
        &mut self,
        value: &impl Serialize,
    ) -> Result<Result<T, String>> {
        self.send(value)?;
        self.receive()?
            .context("Proces synchronizacji zakończył połączenie")
    }
}

#[derive(Serialize, Deserialize)]
enum Session {
    Version,
    Desktop,
    Stop,
}

enum Event {
    Command(Value, mpsc::SyncSender<Result<Value, String>>),
    Closed,
    Stop(Link),
}

fn handle_client(
    stream: TcpStream,
    key: &[u8; 32],
    session: &Mutex<()>,
    events: &mpsc::Sender<Event>,
) -> Result<()> {
    let mut link = authenticate(stream, key, true)?;
    loop {
        // Bound each handshake read even for an authenticated client.
        link.0.get_ref().set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
        let Some(request) = link.receive::<Session>()? else {
            return Ok(());
        };
        match request {
            Session::Version => {
                link.send(&Ok::<u32, String>(IPC_VERSION))?;
            }
            Session::Desktop => {
                link.0.get_ref().set_read_timeout(None)?;
                let Ok(_session) = session.try_lock() else {
                    return link.send(&Err::<(), _>("Sputnik jest już otwarty."));
                };
                let result = (|| {
                    link.send(&Ok::<_, String>(()))?;
                    while let Some(command) = link.receive()? {
                        let (reply, result) = mpsc::sync_channel(1);
                        events.send(Event::Command(command, reply))?;
                        link.send(&result.recv()?)?;
                    }
                    Ok(())
                })();
                // Enqueue the reset before another desktop session can submit commands.
                let _ = events.send(Event::Closed);
                return result;
            }
            Session::Stop => {
                events.send(Event::Stop(link))?;
                return Ok(());
            }
        }
    }
}

fn serve(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir)?;
    let Some(_instance) = instance_lock(dir)? else {
        return Ok(());
    };
    let mut engine = Engine::open(dir)?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let mut key = Zeroizing::new([0; 32]);
    key[..16].copy_from_slice(Uuid::new_v4().as_bytes());
    key[16..].copy_from_slice(Uuid::new_v4().as_bytes());
    publish_endpoint(dir, listener.local_addr()?.port(), &key)?;

    let (events, rx) = mpsc::channel();
    thread::spawn(move || {
        let session = Arc::new(Mutex::new(()));
        let key = Arc::new(key);
        let mut workers = Vec::<thread::JoinHandle<()>>::new();
        for stream in listener.incoming().flatten() {
            workers.retain(|worker| !worker.is_finished());
            if workers.len() < 4 {
                let (session, events, key) = (session.clone(), events.clone(), key.clone());
                workers.push(thread::spawn(move || {
                    let _ = handle_client(stream, &key, &session, &events);
                }));
            }
        }
    });

    let mut pending = VecDeque::new();
    let mut next_pass = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(Event::Command(command, reply)) => {
                let result = engine
                    .execute(command)
                    .map_err(|error| format!("{error:#}"));
                let _ = reply.send(result);
            }
            Ok(Event::Closed) => engine.close_session(),
            Ok(Event::Stop(mut link)) => {
                // Commit any command already in flight and release the library before
                // confirming shutdown to the installer or caller.
                drop(engine);
                let _ = fs::remove_file(dir.join(ENDPOINT));
                link.send(&Ok::<_, String>(()))?;
                break;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => bail!("Sputnik IPC listener stopped"),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if pending.is_empty() && Instant::now() >= next_pass {
                    pending = engine.connected_books()?.into();
                    next_pass = Instant::now() + SYNC_INTERVAL;
                }
                if let Some(id) = pending.pop_front() {
                    let _ = engine.sync_book(id);
                }
            }
        }
    }
    Ok(())
}

fn start_daemon() -> Result<()> {
    let current = std::env::current_exe()?;
    let daemon = current.with_file_name(if cfg!(windows) {
        "sputnik-sync.exe"
    } else {
        "sputnik-sync"
    });
    let mut command = if daemon.is_file() {
        Command::new(daemon)
    } else {
        // cargo run only builds the selected binary.
        let mut command = Command::new(current);
        command.arg("--sync-daemon");
        command
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0000_0008); // DETACHED_PROCESS
    }
    let mut child = command
        .spawn()
        .context("Nie można uruchomić procesu synchronizacji")?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

enum Connect {
    Ready(Link),
    Incompatible,
    Unavailable,
}

fn connect_checked(dir: &Path) -> Connect {
    let Ok(mut link) = Link::connect(dir) else {
        return Connect::Unavailable;
    };
    match link.request::<u32>(&Session::Version) {
        Ok(Ok(version)) if version == IPC_VERSION => Connect::Ready(link),
        _ => Connect::Incompatible,
    }
}

fn connect_or_start(dir: &Path) -> Result<Link> {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    let mut started = false;
    let mut replaced = false;
    loop {
        match connect_checked(dir) {
            Connect::Ready(link) => return Ok(link),
            Connect::Incompatible if !replaced => {
                // An older build can leave its service running with the same
                // endpoint protocol but an outdated command/table schema.
                replaced = true;
                stop(dir)?;
                start_daemon()?;
                started = true;
            }
            Connect::Incompatible => {
                if Instant::now() >= deadline {
                    bail!("Proces synchronizacji ma niezgodną wersję");
                }
                thread::sleep(Duration::from_millis(100));
            }
            Connect::Unavailable => {
                if !started {
                    start_daemon()?;
                    started = true;
                }
                if Instant::now() >= deadline {
                    bail!("Nie można połączyć się z procesem synchronizacji");
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

pub struct Client {
    dir: PathBuf,
    link: Option<Link>,
}

impl Client {
    pub fn new() -> Result<Self> {
        Ok(Self {
            dir: data_dir()?,
            link: None,
        })
    }

    pub fn execute(&mut self, command: Value) -> Result<Value> {
        if self.link.is_none() {
            let mut link = connect_or_start(&self.dir)?;
            link.request::<()>(&Session::Desktop)?
                .map_err(|error| anyhow!(error))?;
            self.link = Some(link);
        }
        let mut link = self.link.take().expect("connected above");
        let result = link.request(&command)?;
        // Application errors leave the session usable. Transport failures leave
        // it disconnected and a subsequent command reconnects without replaying writes.
        self.link = Some(link);
        result.map_err(|error| anyhow!(error))
    }
}

fn stop(dir: &Path) -> Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut deadline = Instant::now() + STARTUP_TIMEOUT;
    let mut requested = false;
    loop {
        if instance_lock(dir)?.is_some() {
            return Ok(());
        }
        // The daemon may still be opening the library or releasing its lock.
        if !requested && let Ok(mut link) = Link::connect(dir) {
            link.0.get_ref().set_read_timeout(Some(STOP_TIMEOUT))?;
            link.request::<()>(&Session::Stop)?
                .map_err(|error| anyhow!(error))?;
            requested = true;
            deadline = Instant::now() + STARTUP_TIMEOUT;
        }
        ensure!(
            Instant::now() < deadline,
            "Nie można zatrzymać procesu synchronizacji"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

pub fn run(arg: Option<&OsStr>) -> Result<()> {
    let dir = data_dir()?;
    match arg.and_then(OsStr::to_str) {
        None | Some("--sync-daemon") => serve(&dir),
        Some("--stop") => stop(&dir),
        _ => bail!("Usage: sputnik-sync [--stop]"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_handshake_rejects_a_legacy_service() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let key = [7u8; 32];
        publish_endpoint(dir.path(), listener.local_addr()?.port(), &key)?;
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut link = authenticate(stream, &key, true).unwrap();
            // A legacy service only knows Desktop/Stop and closes on Version.
            let _ = link.receive::<serde_json::Value>();
        });
        assert!(matches!(connect_checked(dir.path()), Connect::Incompatible));
        server.join().expect("legacy server panicked");
        Ok(())
    }

    #[test]
    fn version_handshake_accepts_current_service_and_stop_works() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().to_owned();
        let server = thread::spawn(move || serve(&path));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match connect_checked(dir.path()) {
                Connect::Ready(link) => {
                    drop(link);
                    break;
                }
                _ if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                _ => bail!("service did not start"),
            }
        }
        stop(dir.path())?;
        server.join().expect("service thread panicked")?;
        Ok(())
    }
}
