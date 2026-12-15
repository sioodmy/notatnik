//! Direct TCP only. There is no DNS resolver, bootstrap host, proxy or relay.
//! A Noise NKpsk0 handshake authenticates both the pinned inviting device
//! and the capability (reader or writer) before any library bytes are sent.
use anyhow::{Context, Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
use snow::{Builder, HandshakeState, TransportState};
use std::{
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpStream},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const SCHEME: &str = "Noise_NKpsk0_25519_ChaChaPoly_BLAKE2s";
const MAX: usize = 64 * 1024 * 1024;
const CHUNK: usize = 32 * 1024;
const TIMEOUT: Duration = Duration::from_secs(8);

pub fn local(ip: IpAddr) -> bool {
    if cfg!(test) && ip.is_loopback() {
        return true;
    }
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, _, _] = ip.octets();
            ip.is_private() || a == 100 && (64..=127).contains(&b)
        }
        IpAddr::V6(ip) => ip.is_unique_local(),
    }
}

pub fn validate(address: SocketAddr) -> Result<()> {
    ensure!(
        local(address.ip()) && address.port() >= 1024,
        "Choose a LAN or Tailscale IP with port 1024–65535"
    );
    Ok(())
}

pub fn addresses() -> Result<Vec<SocketAddr>> {
    let mut addresses: Vec<_> = if_addrs::get_if_addrs()?
        .into_iter()
        .filter(|i| !i.is_loopback() && local(i.ip()))
        .map(|i| {
            let ip = i.ip();
            let lan = matches!(ip, IpAddr::V4(v4) if v4.is_private());
            (!i.is_oper_up(), !lan, SocketAddr::new(ip, 43797))
        })
        .collect();
    addresses.sort_unstable();
    let mut addresses: Vec<_> = addresses
        .into_iter()
        .map(|(_, _, address)| address)
        .collect();
    let mut seen = std::collections::HashSet::new();
    addresses.retain(|address| seen.insert(*address));
    Ok(addresses)
}

pub fn keypair() -> Result<([u8; 32], [u8; 32])> {
    let pair = Builder::new(SCHEME.parse()?).generate_keypair()?;
    Ok((
        pair.private.as_slice().try_into()?,
        pair.public.as_slice().try_into()?,
    ))
}

pub struct Channel {
    stream: TcpStream,
    noise: TransportState,
    deadline: Instant,
}

fn configure(stream: &TcpStream) -> Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.set_nodelay(true)?;
    Ok(())
}

fn handshake(mut stream: TcpStream, mut state: HandshakeState) -> Result<Channel> {
    // NKpsk0 with empty payloads has two fixed-size messages: e + MAC.
    for _ in 0..2 {
        let mut msg = [0; 48];
        if state.is_my_turn() {
            let size = state.write_message(&[], &mut msg)?;
            ensure!(size == msg.len(), "Invalid Noise message length");
            stream.write_all(&msg)?;
        } else {
            stream.read_exact(&mut msg)?;
            state.read_message(&msg, &mut [])?;
        }
    }
    Ok(Channel {
        stream,
        noise: state.into_transport_mode()?,
        deadline: Instant::now() + Duration::from_secs(75),
    })
}

impl Channel {
    pub fn dial(
        addr: SocketAddr,
        header: &[u8; 17],
        pin: &[u8; 32],
        psk: &[u8; 32],
    ) -> Result<Self> {
        validate(addr)?;
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
            .context("Peer unavailable. Check the address and open the app on both devices.")?;
        configure(&stream)?;
        stream.write_all(header)?;
        let state = Builder::new(SCHEME.parse()?)
            .prologue(header)?
            .psk(0, psk)?
            .remote_public_key(pin)?
            .build_initiator()?;
        handshake(stream, state).context("Peer authentication failed")
    }

    pub fn header(stream: &mut TcpStream) -> Result<[u8; 17]> {
        ensure!(local(stream.peer_addr()?.ip()), "Not a local peer");
        configure(stream)?;
        let mut header = [0; 17];
        stream.read_exact(&mut header)?;
        ensure!(header[16] <= 1, "Unsupported capability");
        Ok(header)
    }

    pub fn accept(
        stream: TcpStream,
        header: &[u8; 17],
        private: &[u8; 32],
        psk: &[u8; 32],
    ) -> Result<Self> {
        let state = Builder::new(SCHEME.parse()?)
            .prologue(header)?
            .psk(0, psk)?
            .local_private_key(private)?
            .build_responder()?;
        handshake(stream, state)
    }

    fn send_frame(&mut self, plain: &[u8], buffer: &mut [u8]) -> Result<()> {
        ensure!(Instant::now() < self.deadline, "Transfer timed out");
        let len = self.noise.write_message(plain, buffer)?;
        self.stream.write_all(&buffer[..len])?;
        Ok(())
    }
    pub fn send(&mut self, value: &impl Serialize) -> Result<()> {
        let bytes = Zeroizing::new(serde_json::to_vec(value)?);
        ensure!(bytes.len() <= MAX, "Transfer too large");
        let mut buffer = vec![0; CHUNK + 16];
        self.send_frame(&(bytes.len() as u32).to_be_bytes(), &mut buffer)?;
        for chunk in bytes.chunks(CHUNK) {
            self.send_frame(chunk, &mut buffer)?
        }
        Ok(())
    }
    fn read_frame(&mut self, output: &mut [u8], buffer: &mut [u8]) -> Result<()> {
        ensure!(Instant::now() < self.deadline, "Transfer timed out");
        let frame = &mut buffer[..output.len() + 16];
        self.stream.read_exact(frame)?;
        self.noise.read_message(frame, output)?;
        Ok(())
    }
    pub fn receive<T: DeserializeOwned>(&mut self) -> Result<T> {
        let mut buffer = vec![0; CHUNK + 16];
        let mut len = [0; 4];
        self.read_frame(&mut len, &mut buffer)?;
        let size = u32::from_be_bytes(len) as usize;
        ensure!(size <= MAX, "Transfer too large");
        let mut bytes = Zeroizing::new(vec![0; size]);
        for chunk in bytes.chunks_mut(CHUNK) {
            self.read_frame(chunk, &mut buffer)?
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
}
