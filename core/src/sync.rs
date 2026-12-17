use crate::{
    Repository, archive,
    crypto::{Secret, Vault, random},
    model::{Book, Document, Entry, Id},
    reconcile::{self, Ancestors},
    transport::{self, Channel},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use qrcode::{Color, QrCode};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io::ErrorKind,
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

#[derive(Clone, Serialize, Deserialize)]
pub enum Connection {
    Listen {
        address: SocketAddr,
        space: Id,
        private: [u8; 32],
        public: [u8; 32],
        reader: [u8; 32],
        editor: [u8; 32],
        version: Id,
        #[serde(default)]
        devices: Vec<Device>,
    },
    Paired {
        invite: Invite,
        version: Id,
        base: Box<Manifest>,
        #[serde(default)]
        ancestors: Arc<Ancestors>,
    },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invite {
    address: SocketAddr,
    space: Id,
    public: [u8; 32],
    secret: [u8; 32],
    read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    device: Option<Id>,
}

const LEGACY_PREFIX: &str = "notatnik1.";
const PREFIX: &str = "notatnik2.";
const INVITE_TTL_MS: u64 = 10 * 60 * 1000;

#[derive(Clone, Serialize, Deserialize)]
pub struct Device {
    id: Id,
    secret: [u8; 32],
    read_only: bool,
    name: Option<String>,
    expires_at: u64,
}

impl Device {
    fn active(&self, now: u64) -> bool {
        self.name.is_some() || now < self.expires_at
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSummary<'a> {
    id: Id,
    read_only: bool,
    name: Option<&'a str>,
    expires_at: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    id: Id,
    code: String,
    qr: String,
    expires_at: u64,
}

fn qr_png(code: &str) -> Result<String> {
    let qr = QrCode::new(code)?;
    let width = qr.width();
    let colors = qr.into_colors();
    let scale = 6;
    let side = (width + 8) * scale;
    let mut pixels = vec![255; side * side];
    for (i, color) in colors.into_iter().enumerate() {
        if color == Color::Dark {
            let x = (i % width + 4) * scale;
            let y = (i / width + 4) * scale;
            for row in y..y + scale {
                pixels[row * side + x..row * side + x + scale].fill(0);
            }
        }
    }
    let mut bytes = Vec::new();
    {
        let mut png = png::Encoder::new(&mut bytes, side as u32, side as u32);
        png.set_color(png::ColorType::Grayscale);
        png.write_header()?.write_image_data(&pixels)?;
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

impl Invite {
    fn send(&self, req: Request) -> Result<Reply> {
        let mut header = [0; 17];
        header[..16].copy_from_slice(self.device.unwrap_or(self.space).as_bytes());
        header[16] = u8::from(self.read_only);
        let mut link = Channel::dial(self.address, &header, &self.public, &self.secret)?;
        link.send(&req)?;
        link.receive()
    }
    pub fn parse(text: &str) -> Result<Self> {
        ensure!(text.len() < 2048, "Invalid invitation");
        let text = text.trim();
        let invite: Self = if let Some(raw) = text.strip_prefix(PREFIX) {
            let (address, payload) = raw.rsplit_once('.').context("Invalid invitation")?;
            let bytes: [u8; 97] = B64
                .decode(payload)?
                .try_into()
                .map_err(|_| anyhow!("Invalid invitation"))?;
            ensure!(bytes[96] <= 1, "Invalid access level");
            Self {
                address: address.parse()?,
                space: Id::from_slice(&bytes[..16])?,
                device: Some(Id::from_slice(&bytes[16..32])?),
                public: bytes[32..64].try_into()?,
                secret: bytes[64..96].try_into()?,
                read_only: bytes[96] == 1,
            }
        } else {
            let raw = text
                .strip_prefix(LEGACY_PREFIX)
                .context("Not a Sputnik invitation")?;
            let invite: Self = serde_json::from_slice(&B64.decode(raw)?)?;
            ensure!(invite.device.is_none(), "Invalid invitation");
            invite
        };
        transport::validate(invite.address)?;
        Ok(invite)
    }
    pub fn space(&self) -> Id {
        self.space
    }
    pub fn device(&self) -> Option<Id> {
        self.device
    }
    pub fn join(mut self, claim: Option<([u8; 32], bool)>, name: String) -> Result<Book> {
        let reply = if let Some((secret, retry)) = claim {
            let mut paired = self.clone();
            paired.secret = secret;
            let reply = match retry.then(|| paired.send(Request::Pull(None))) {
                Some(Ok(reply)) => reply,
                _ => self.send(Request::Pair { name, secret })?,
            };
            self = paired;
            reply
        } else {
            self.send(Request::Pull(None))?
        };
        let Reply::Data { version, document } = reply else {
            bail!("Peer did not provide a notebook")
        };
        document.validate()?;
        let base = Box::new(Manifest::of(&document));
        let mut book = Book::local(document);
        book.connection = Some(Connection::Paired {
            invite: self,
            version,
            ancestors: Arc::new(reconcile::capture(&book.data.notes)),
            base,
        });
        Ok(book)
    }
}

impl Connection {
    pub fn listen(address: SocketAddr) -> Result<Self> {
        transport::validate(address)?;
        let (private, public) = transport::keypair()?;
        Ok(Self::Listen {
            address,
            space: Id::new_v4(),
            private,
            public,
            reader: random()?,
            editor: random()?,
            version: Id::new_v4(),
            devices: Vec::new(),
        })
    }
    pub fn shared_vault(&self) -> Result<Option<Vault>> {
        if let Self::Paired { invite, .. } = self {
            let Reply::Data { document, .. } = invite.send(Request::Pull(None))? else {
                bail!("Peer did not provide a notebook")
            };
            document.validate()?;
            Ok(document.vault)
        } else {
            Ok(None)
        }
    }
    pub fn address(&self) -> Option<SocketAddr> {
        match self {
            Self::Listen { address, .. } => Some(*address),
            _ => None,
        }
    }
    pub fn space(&self) -> Id {
        match self {
            Self::Listen { space, .. } => *space,
            Self::Paired { invite, .. } => invite.space,
        }
    }
    pub fn read_only(&self) -> bool {
        matches!(self,Self::Paired{invite,..} if invite.read_only)
    }
    pub fn changed(&mut self) {
        if let Self::Listen { version, .. } = self {
            *version = Id::new_v4()
        }
    }
    pub fn devices(&self) -> Vec<DeviceSummary<'_>> {
        let Self::Listen { devices, .. } = self else {
            return Vec::new();
        };
        let now = archive::now();
        devices
            .iter()
            .filter(|device| device.active(now))
            .map(|device| DeviceSummary {
                id: device.id,
                name: device.name.as_deref(),
                read_only: device.read_only,
                expires_at: device.name.is_none().then_some(device.expires_at),
            })
            .collect()
    }
    pub fn revoke(&mut self, id: Id) -> Result<()> {
        let Self::Listen { devices, .. } = self else {
            bail!("Only the inviting device can remove devices")
        };
        devices.retain(|device| device.id != id);
        Ok(())
    }
    pub fn invite(&mut self, read_only: bool) -> Result<Invitation> {
        let Self::Listen {
            address,
            space,
            public,
            devices,
            ..
        } = self
        else {
            bail!("Only the inviting device can share this notebook")
        };
        let now = archive::now();
        devices.retain(|device| device.active(now));
        let device = Device {
            id: Id::new_v4(),
            secret: random()?,
            read_only,
            name: None,
            expires_at: now + INVITE_TTL_MS,
        };
        let mut payload = [0; 97];
        payload[..16].copy_from_slice(space.as_bytes());
        payload[16..32].copy_from_slice(device.id.as_bytes());
        payload[32..64].copy_from_slice(public);
        payload[64..96].copy_from_slice(&device.secret);
        payload[96] = u8::from(read_only);
        let code = format!("{PREFIX}{address}.{}", B64.encode(payload));
        let invitation = Invitation {
            id: device.id,
            qr: qr_png(&code)?,
            code,
            expires_at: device.expires_at,
        };
        devices.push(device);
        Ok(invitation)
    }
}

// The baseline only keeps revision identifiers, never a second copy of
// plaintext (particularly important after hiding a previously public note).
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    name: String,
    color: String,
    vault: Option<Vault>,
    entries: Vec<(Id, Id)>,
}
impl Manifest {
    pub fn of(doc: &Document) -> Self {
        Self {
            name: doc.name.clone(),
            color: doc.color.clone(),
            vault: doc.vault.clone(),
            entries: doc.notes.iter().map(|n| (n.id, n.revision)).collect(),
        }
    }
}

fn merge_field<T: PartialEq + Clone>(base: &T, local: &T, remote: &mut T) -> Result<()> {
    if local != base {
        ensure!(
            remote == base || remote == local,
            "Both devices changed notebook settings. Resolve locally before syncing."
        );
        *remote = local.clone();
    }
    Ok(())
}

// Three-way merge, independent of device clocks. A delete only removes an
// unchanged item. Concurrent edits survive as separate notes. A later retry
// uses the same conflict ID, so loss of an acknowledgement is idempotent.
fn merge(
    key: Option<&Secret>,
    ancestors: &Ancestors,
    base: &Manifest,
    local: &Document,
    mut remote: Document,
) -> Result<Document> {
    merge_field(&base.name, &local.name, &mut remote.name)?;
    merge_field(&base.color, &local.color, &mut remote.color)?;
    merge_field(&base.vault, &local.vault, &mut remote.vault)?;
    let ancestor: HashMap<_, _> = base.entries.iter().copied().collect();
    let local_ids: HashSet<_> = local.notes.iter().map(|n| n.id).collect();
    remote
        .notes
        .retain(|n| local_ids.contains(&n.id) || ancestor.get(&n.id) != Some(&n.revision));
    let positions: HashMap<_, _> = remote
        .notes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id, i))
        .collect();
    for note in &local.notes {
        let old = ancestor.get(&note.id);
        if old == Some(&note.revision) {
            continue;
        }
        if let Some(&i) = positions.get(&note.id) {
            let other = &remote.notes[i];
            if other.revision == note.revision || other.merged_revision == Some(note.revision) {
                continue;
            }
            if old == Some(&other.revision) {
                remote.notes[i] = note.clone();
            } else {
                let private = note.hidden() || other.hidden();
                ensure!(
                    note.hidden() == other.hidden() || key.is_some(),
                    "Unlock the shared notebook to merge a privacy change"
                );
                if let (Some(base), Some(a), Some(b)) =
                    (ancestors.get(&note.id), note.read(key)?, other.read(key)?)
                    && let Some(content) = base.merge(
                        &a,
                        &b,
                        note.edit
                            .as_ref()
                            .zip(other.edit.as_ref())
                            .filter(|((x, _), (y, _))| x == y && Some(x) == old)
                            .map(|((_, x), (_, y))| (x, y)),
                        (note.modified, other.modified),
                    )
                {
                    if content != *b || private != other.hidden() {
                        let mut merged =
                            Entry::write(note.id, Arc::new(content), key.filter(|_| private))?;
                        merged.conflict_of = other.conflict_of;
                        merged.inbox = other.inbox;
                        merged.merged_revision = Some(note.revision);
                        remote.notes[i] = merged;
                    }
                    continue;
                }
                let mut conflict = note.clone();
                conflict.conflict_of = Some(other.conflict_of.unwrap_or(other.id));
                conflict.id = note.revision;
                if !positions.contains_key(&conflict.id) {
                    remote.notes.push(conflict)
                }
            }
        } else {
            remote.notes.push(note.clone())
        }
    }
    // A privacy change on one device also covers any concurrent variants.
    let private_groups: HashSet<_> = remote
        .notes
        .iter()
        .filter(|n| n.hidden())
        .map(|n| n.conflict_of.unwrap_or(n.id))
        .collect();
    for n in &mut remote.notes {
        if !n.hidden() && private_groups.contains(&n.conflict_of.unwrap_or(n.id)) {
            let key = key.context("Unlock the shared notebook to merge a privacy change")?;
            let mut hidden =
                Entry::write(n.id, n.read(None)?.context("Missing content")?, Some(key))?;
            hidden.conflict_of = n.conflict_of;
            hidden.inbox = n.inbox;
            *n = hidden;
        }
    }
    let prior = base
        .entries
        .iter()
        .map(|p| p.0)
        .filter(|id| local_ids.contains(id));
    let local_order = local
        .notes
        .iter()
        .map(|n| n.id)
        .filter(|id| ancestor.contains_key(id));
    if !local_order.eq(prior) {
        let ranks: HashMap<_, _> = local
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        remote
            .notes
            .sort_by_key(|n| ranks.get(&n.id).copied().unwrap_or(usize::MAX));
    }
    remote.validate()?;
    Ok(remote)
}

#[derive(Serialize, Deserialize)]
enum Request {
    Pull(Option<Id>),
    Push { expected: Id, document: Document },
    Pair { name: String, secret: [u8; 32] },
}
#[derive(Serialize, Deserialize)]
enum Reply {
    Current,
    Conflict,
    Saved(Id),
    Data { version: Id, document: Document },
}

pub fn exchange(book: &mut Book, key: Option<&Secret>) -> Result<bool> {
    let Some(Connection::Paired {
        invite,
        version,
        base,
        ancestors,
    }) = &mut book.connection
    else {
        bail!("Not a paired notebook")
    };
    let dirty = Manifest::of(&book.data) != **base;
    ensure!(
        !invite.read_only || !dirty,
        "Cannot upload to a read-only notebook"
    );
    for _ in 0..3 {
        let (new_version, mut data, upload) = match invite.send(Request::Pull(Some(*version)))? {
            Reply::Current if !dirty => return Ok(false),
            Reply::Current => (*version, book.data.clone(), true),
            Reply::Data {
                version: v,
                document,
            } => {
                document.validate()?;
                if dirty {
                    (v, merge(key, ancestors, base, &book.data, document)?, true)
                } else {
                    (v, document, false)
                }
            }
            _ => bail!("Unexpected peer response"),
        };
        *version = if upload {
            match invite.send(Request::Push {
                expected: new_version,
                document: data.clone(),
            })? {
                Reply::Conflict => continue,
                Reply::Saved(v) => v,
                _ => bail!("Peer did not acknowledge the update"),
            }
        } else {
            new_version
        };
        *ancestors = Arc::new(reconcile::capture(&data.notes));
        **base = Manifest::of(&data);
        std::mem::swap(&mut book.data, &mut data);
        return Ok(true);
    }
    bail!("Notebook is changing on the other device. Retry shortly.")
}

type Shared = Arc<Mutex<Repository>>;

struct Access<'a> {
    private: &'a [u8; 32],
    secret: &'a [u8; 32],
    version: Id,
    pending: bool,
}

fn access(
    connection: &Connection,
    address: SocketAddr,
    route: Id,
    read_only: bool,
) -> Option<Access<'_>> {
    let Connection::Listen {
        address: listen_address,
        space,
        private,
        reader,
        editor,
        version,
        devices,
        ..
    } = connection
    else {
        return None;
    };
    if *listen_address != address {
        return None;
    }
    let (secret, pending) = if *space == route {
        (if read_only { reader } else { editor }, false)
    } else {
        let device = devices
            .iter()
            .find(|d| d.id == route && d.read_only == read_only)?;
        if !device.active(archive::now()) {
            return None;
        }
        (&device.secret, device.name.is_none())
    };
    Some(Access {
        private,
        secret,
        version: *version,
        pending,
    })
}

fn serve(mut stream: TcpStream, address: SocketAddr, repo: Weak<Mutex<Repository>>) -> Result<()> {
    let header = Channel::header(&mut stream)?;
    let route = Id::from_slice(&header[..16])?;
    let reader_only = header[16] == 1;
    let (private, secret) = {
        let shared = repo.upgrade().context("Peer closed")?;
        let db = shared.lock().map_err(|_| anyhow!("Storage unavailable"))?;
        db.library
            .books
            .iter()
            .find_map(|b| access(b.connection.as_ref()?, address, route, reader_only))
            .map(|access| (*access.private, *access.secret))
            .context("Unknown invitation")?
    };
    let mut link = Channel::accept(stream, &header, &private, &secret)?;
    let req = link.receive::<Request>()?;
    let reply = {
        let shared = repo.upgrade().context("Peer closed")?;
        let mut db = shared.lock().map_err(|_| anyhow!("Storage unavailable"))?;
        // Recheck after I/O: disconnect may have revoked the invitation.
        let (i, access) = db
            .library
            .books
            .iter()
            .enumerate()
            .find_map(|(i, b)| {
                Some((
                    i,
                    access(b.connection.as_ref()?, address, route, reader_only)?,
                ))
            })
            .context("Pairing revoked")?;
        ensure!(access.secret == &secret, "Pairing revoked or already used");
        let version = access.version;
        ensure!(
            access.pending == matches!(&req, Request::Pair { .. }),
            "Pairing required"
        );
        match req {
            Request::Pull(Some(v)) if version == v => Reply::Current,
            Request::Pull(_) => Reply::Data {
                version,
                document: db.library.books[i].data.clone(),
            },
            Request::Pair {
                name,
                secret: new_secret,
            } => {
                let name = name.trim();
                ensure!(
                    !name.is_empty()
                        && name.chars().count() <= 60
                        && !name.chars().any(char::is_control),
                    "Invalid device name"
                );
                ensure!(
                    secret != new_secret,
                    "Pairing must rotate the invitation secret"
                );
                let mut next = (*db.library).clone();
                let Some(Connection::Listen { devices, .. }) = &mut next.books[i].connection else {
                    bail!("Pairing revoked")
                };
                let device = devices
                    .iter_mut()
                    .find(|device| device.id == route)
                    .context("Pairing revoked")?;
                device.name = Some(name.to_owned());
                device.secret = new_secret;
                let document = next.books[i].data.clone();
                db.commit(next)?;
                Reply::Data { version, document }
            }
            Request::Push { expected, document } => {
                ensure!(!reader_only, "Read-only peer");
                if expected != version {
                    Reply::Conflict
                } else {
                    let prior = &db.library.books[i].data;
                    ensure!(
                        prior.vault.is_none() || prior.vault == document.vault,
                        "Cannot replace existing vault"
                    );
                    reject_reused_revisions(prior, &document)?;
                    let mut next = (*db.library).clone();
                    if next.books[i].data.vault != document.vault {
                        next.books[i].pin_length = None;
                    }
                    next.books[i].data = document;
                    let new_version = Id::new_v4();
                    if let Some(Connection::Listen { version, .. }) = &mut next.books[i].connection
                    {
                        *version = new_version
                    }
                    db.commit(next)?;
                    Reply::Saved(new_version)
                }
            }
        }
    };
    link.send(&reply)
}

fn reject_reused_revisions(prior: &Document, next: &Document) -> Result<()> {
    let old: HashMap<Id, &Entry> = prior.notes.iter().map(|n| (n.id, n)).collect();
    for n in &next.notes {
        if let Some(before) = old.get(&n.id) {
            ensure!(
                n.revision != before.revision
                    || serde_json::to_vec(n)? == serde_json::to_vec(before)?,
                "Changed record reused revision"
            );
        }
    }
    Ok(())
}

// No listener exists until the user explicitly selects a local interface.
// Stop accepting connections when the last book on that address disconnects.
pub struct Listener {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}
impl Listener {
    pub fn start(addr: SocketAddr, repo: &Shared) -> Result<Self> {
        transport::validate(addr)?;
        let socket =
            TcpListener::bind(addr).context("Cannot listen on the selected local address")?;
        socket.set_nonblocking(true)?;
        let repo = Arc::downgrade(repo);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let handle = thread::Builder::new()
            .name("notatnik-peer".into())
            .spawn(move || {
                let mut workers = Vec::<thread::JoinHandle<()>>::new();
                while !stopped.load(Ordering::Acquire) {
                    workers.retain(|w| !w.is_finished());
                    match socket.accept() {
                        Ok((stream, peer)) if workers.len() < 4 && transport::local(peer.ip()) => {
                            let db = repo.clone();
                            if let Ok(worker) = thread::Builder::new().spawn(move || {
                                let _ = serve(stream, addr, db);
                            }) {
                                workers.push(worker);
                            }
                        }
                        Ok(_) => (),
                        Err(e) if e.kind() == ErrorKind::WouldBlock => {
                            thread::park_timeout(Duration::from_millis(60))
                        }
                        Err(_) => thread::park_timeout(Duration::from_millis(400)),
                    }
                }
            })?;
        Ok(Self {
            stop,
            handle: Some(handle),
        })
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            handle.thread().unpark();
            let _ = handle.join();
        }
    }
}
