//! Reports how the connection receive window affects throughput and unread streams.
//!
//! An in-process UDP proxy adds bandwidth, delay, and a tail-drop queue, so no privileges
//! or `tc netem` are needed. This only reports numbers; nothing here passes or fails.
//!
//! `cargo run --release -p web-transport-quinn --example receive-window`

use std::{
    fmt,
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc, Arc, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::Context as _;
use bytes::Bytes;
use clap::Parser;
use quinn::VarInt;
use rustls::pki_types::PrivatePkcs8KeyDer;
use web_transport_quinn::{quinn, ClientBuilder, RecvStream, ServerBuilder, Session};

/// Quinn's default per-stream receive window, which every run keeps.
const STREAM_WINDOW: u64 = 1_250_000;

/// Give up looking for a stall after this many unread streams.
const MAX_UNREAD: usize = 64;

#[derive(Parser)]
struct Args {
    /// Runs of each throughput case; 0 only counts unread streams.
    #[arg(long, default_value_t = 1)]
    repeats: usize,

    /// Milliseconds to let congestion control settle before measuring.
    #[arg(long, default_value_t = 4000)]
    warmup: u64,

    /// Milliseconds to measure for.
    #[arg(long, default_value_t = 1000)]
    measure: u64,

    /// Connection receive windows in bytes. 0 leaves the connection unbounded, as Quinn does.
    #[arg(long, value_delimiter = ',', default_values_t = [1_250_000, 4_194_304, 10_000_000, 16_000_000, 32_000_000, 0])]
    windows: Vec<u64>,

    /// The sender's window in bytes. The default is above every finite candidate, so it never
    /// binds first. Quinn's own default is 10000000.
    #[arg(long, default_value_t = 128_000_000)]
    send_window: u64,

    /// Concurrent streams.
    #[arg(long, value_delimiter = ',', default_values_t = [1, 32])]
    streams: Vec<usize>,

    /// Links as MbpsxRTT, with the RTT in milliseconds.
    #[arg(long, value_delimiter = ',', default_values = ["100x50", "100x100", "500x50", "500x100", "1000x20", "1000x100"])]
    links: Vec<Link>,
}

#[derive(Clone, Copy)]
struct Link {
    mbps: u64,
    rtt: Duration,
}

impl Link {
    /// Bytes in flight that fill the link.
    fn bdp(&self) -> u64 {
        (self.mbps as f64 * 1e6 / 8.0 * self.rtt.as_secs_f64()) as u64
    }
}

impl std::str::FromStr for Link {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<Self> {
        let (mbps, rtt) = s.split_once('x').context("expected MbpsxRTT")?;
        Ok(Self {
            mbps: mbps.parse()?,
            rtt: Duration::from_millis(rtt.parse()?),
        })
    }
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Mbps x {} ms", self.mbps, self.rtt.as_millis())
    }
}

/// Bytes as decimal megabytes.
fn mb(bytes: u64) -> String {
    format!("{:.2}", bytes as f64 / 1e6)
}

fn window_name(window: u64) -> String {
    match window {
        0 => "unbounded".into(),
        window => mb(window),
    }
}

/// A socket whose kernel buffer absorbs scheduling hiccups, so losses come from the shaper.
fn socket() -> anyhow::Result<UdpSocket> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    let options = socket2::SockRef::from(&socket);
    options.set_recv_buffer_size(16 << 20)?;
    options.set_send_buffer_size(16 << 20)?;
    Ok(socket)
}

/// Shapes both directions between one client and the server. Dropping it stops the threads.
struct Proxy {
    addr: SocketAddr,
    /// Client-to-server datagrams dropped by the full queue.
    dropped: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Proxy {
    fn new(server: SocketAddr, link: Link) -> anyhow::Result<Self> {
        let front = Arc::new(socket()?);
        let back = Arc::new(socket()?);
        back.connect(server)?;

        let mut proxy = Self {
            addr: front.local_addr()?,
            dropped: Default::default(),
            stop: Default::default(),
            threads: Vec::new(),
        };
        let client = Arc::new(OnceLock::new());
        let dropped = proxy.dropped.clone();
        proxy.direction(
            front.clone(),
            back.clone(),
            None,
            client.clone(),
            link,
            dropped,
        )?;
        proxy.direction(
            back,
            front,
            Some(client.clone()),
            client,
            link,
            Default::default(),
        )?;
        Ok(proxy)
    }

    /// Forward `from` to `to`: serialize at the link rate behind a one-BDP queue, then delay
    /// by half the RTT. `reply` holds the client's address when `to` is unconnected.
    fn direction(
        &mut self,
        from: Arc<UdpSocket>,
        to: Arc<UdpSocket>,
        reply: Option<Arc<OnceLock<SocketAddr>>>,
        client: Arc<OnceLock<SocketAddr>>,
        link: Link,
        dropped: Arc<AtomicU64>,
    ) -> anyhow::Result<()> {
        from.set_read_timeout(Some(Duration::from_millis(50)))?;
        let learn = reply.is_none();
        let (tx, rx) = mpsc::channel::<(Instant, Vec<u8>)>();
        let stop = self.stop.clone();

        self.threads.push(thread::spawn(move || {
            // A small link still needs room for one of Quinn's paced bursts.
            let queue = link.bdp().max(128 * 1024) as f64;
            let rate = link.mbps as f64 * 1e6 / 8.0;
            let mut buf = [0; 2048];
            let mut free_at = Instant::now();
            while !stop.load(Relaxed) {
                let Ok((len, source)) = from.recv_from(&mut buf) else {
                    continue;
                };
                if learn {
                    client.get_or_init(|| source);
                }
                let now = Instant::now();
                let start = free_at.max(now);
                if (start - now).as_secs_f64() * rate > queue {
                    dropped.fetch_add(1, Relaxed);
                    continue;
                }
                free_at = start + Duration::from_secs_f64(len as f64 / rate);
                if tx
                    .send((free_at + link.rtt / 2, buf[..len].to_vec()))
                    .is_err()
                {
                    return;
                }
            }
        }));

        self.threads.push(thread::spawn(move || {
            for (at, datagram) in rx {
                if let Some(wait) = at.checked_duration_since(Instant::now()) {
                    thread::sleep(wait);
                }
                // The endpoints close before the proxy does, so late sends may be refused.
                let _ = match &reply {
                    Some(client) => match client.get() {
                        Some(client) => to.send_to(&datagram, client),
                        None => continue,
                    },
                    None => to.send(&datagram),
                };
            }
        }));
        Ok(())
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// A client sending through the proxy to a server that uses the candidate receive window.
struct Pair {
    sender: Session,
    receiver: Session,
    proxy: Proxy,
}

impl Pair {
    async fn new(link: Link, window: u64, send_window: u64) -> anyhow::Result<Self> {
        let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        let mut transport = quinn::TransportConfig::default();
        transport.receive_window(match window {
            0 => VarInt::MAX,
            window => VarInt::from_u64(window)?,
        });
        transport.max_idle_timeout(Some(Duration::from_secs(5).try_into()?));
        let mut server = ServerBuilder::new()
            .with_addr((Ipv4Addr::LOCALHOST, 0).into())
            .with_transport_config(transport)
            .with_certificate(
                vec![cert.cert.der().clone()],
                PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
            )?;
        server.rebind(socket()?)?;
        let proxy = Proxy::new(server.local_addr()?, link)?;

        let mut transport = quinn::TransportConfig::default();
        transport.send_window(send_window);
        let client = ClientBuilder::new()
            .with_transport_config(transport)
            .dangerous()
            .with_no_certificate_verification()?;

        let url: url::Url = format!("https://{}/", proxy.addr).parse()?;
        let (sender, receiver) =
            tokio::try_join!(async { anyhow::Ok(client.connect(url).await?) }, async {
                Ok(server.accept().await.context("no session")?.ok().await?)
            })?;
        Ok(Self {
            sender,
            receiver,
            proxy,
        })
    }

    fn sent(&self) -> quinn::ConnectionStats {
        quinn::Connection::stats(&self.sender)
    }

    fn received(&self) -> quinn::UdpStats {
        quinn::Connection::stats(&self.receiver).udp_rx
    }
}

/// One throughput measurement.
struct Throughput {
    mbps: f64,
    /// Peak bytes the receiver held for the application, including those behind a lost packet.
    buffered: u64,
    /// Datagrams dropped by the shaper while measuring.
    dropped: u64,
    /// Packets the sender declared lost while measuring.
    lost: u64,
    bound: &'static str,
}

async fn throughput(
    link: Link,
    window: u64,
    streams: usize,
    args: &Args,
) -> anyhow::Result<Throughput> {
    let pair = Pair::new(link, window, args.send_window).await?;
    let read = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let mut writers = tokio::task::JoinSet::new();
    let mut readers = tokio::task::JoinSet::new();

    // Start reading first: the earliest writers can use up the window before the rest open.
    let accept = pair.receiver.clone();
    let count = read.clone();
    let accept = tokio::spawn(async move {
        for _ in 0..streams {
            let mut recv = accept.accept_uni().await?;
            let read = count.clone();
            readers.spawn(async move {
                while let Some(chunk) = recv.read_chunk(usize::MAX, true).await? {
                    read.fetch_add(chunk.bytes.len() as u64, Relaxed);
                }
                anyhow::Ok(())
            });
        }
        while let Some(res) = readers.join_next().await {
            res??;
        }
        anyhow::Ok(())
    });
    for _ in 0..streams {
        let mut send = pair.sender.open_uni().await?;
        let stop = stop.clone();
        writers.spawn(async move {
            let chunk = Bytes::from_static(&[0; 64 * 1024]);
            while !stop.load(Relaxed) {
                send.write_chunk(chunk.clone()).await?;
            }
            send.finish()?;
            anyhow::Ok(send)
        });
    }

    tokio::time::sleep(Duration::from_millis(args.warmup)).await;
    let begin = Instant::now();
    let begin_read = read.load(Relaxed);
    let begin_sent = pair.sent().path;
    let begin_dropped = pair.proxy.dropped.load(Relaxed);

    // (UDP bytes received, datagrams received, bytes read by the application)
    let mut samples = Vec::new();
    let mut cwnd = Vec::new();
    while begin.elapsed() < Duration::from_millis(args.measure) {
        // Read the application's count last, so racing reads only lower the estimate.
        let udp = pair.received();
        samples.push((udp.bytes, udp.datagrams, read.load(Relaxed)));
        cwnd.push(pair.sent().path.cwnd);
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let delivered = read.load(Relaxed) - begin_read;
    let mbps = delivered as f64 * 8.0 / 1e6 / begin.elapsed().as_secs_f64();
    let lost = pair.sent().path.lost_packets - begin_sent.lost_packets;
    let dropped = pair.proxy.dropped.load(Relaxed) - begin_dropped;

    // Drain everything. With nothing left buffered, the difference between UDP and application
    // bytes is the overhead per datagram, which turns the samples into bytes buffered.
    stop.store(true, Relaxed);
    let mut sends = Vec::new();
    while let Some(send) = writers.join_next().await {
        sends.push(send??);
    }
    accept.await??;
    let udp = pair.received();
    let overhead = (udp.bytes - read.load(Relaxed)) as f64 / udp.datagrams as f64;
    let buffered = samples
        .iter()
        .map(|&(bytes, datagrams, read)| {
            (bytes as f64 - datagrams as f64 * overhead - read as f64) as u64
        })
        .max()
        .unwrap_or(0);

    // Whichever limit allows the fewest bytes in flight is the one that binds, unless the
    // link itself is full. A flow-controlled sender leaves its congestion window unused.
    cwnd.sort_unstable();
    let bound = if mbps >= link.mbps as f64 * 0.9 {
        "link"
    } else {
        [
            (streams as u64 * STREAM_WINDOW, "stream windows"),
            (
                if window == 0 { u64::MAX } else { window },
                "connection window",
            ),
            (args.send_window, "send window"),
            (cwnd[cwnd.len() / 2], "congestion control"),
        ]
        .into_iter()
        .min_by_key(|(limit, _)| *limit)
        .unwrap()
        .1
    };

    Ok(Throughput {
        mbps,
        buffered,
        dropped,
        lost,
        bound,
    })
}

/// How unread streams exhaust the connection window.
struct Stall {
    /// Unread streams open when the sender blocked, or `None` if it never did.
    streams: Option<usize>,
    /// Bytes the receiver holds for them.
    unread: u64,
    /// Streams that had to be read, or stopped, before a new stream could send.
    freed: Option<usize>,
}

/// Fill unread streams until the connection window blocks the sender, then free them one at
/// a time, in the order they were opened, until a new stream gets a byte through.
async fn stall(link: Link, window: u64, stop: bool) -> anyhow::Result<Stall> {
    // Acknowledged data leaves the send window, so Quinn's default is enough.
    let pair = Pair::new(link, window, 10_000_000).await?;
    // Longer than any acknowledgement or window update takes to arrive.
    let quiet = link.rtt * 10;
    let mut sends = Vec::new();
    let mut unread = 0;

    while pair.sent().frame_tx.data_blocked == 0 && sends.len() < MAX_UNREAD {
        let mut send = pair.sender.open_uni().await?;
        while let Ok(written) = tokio::time::timeout(quiet, send.write(&[0; 16 * 1024])).await {
            unread += written? as u64;
        }
        sends.push(send);
    }
    let streams = sends.len();
    if pair.sent().frame_tx.data_blocked == 0 {
        return Ok(Stall {
            streams: None,
            unread,
            freed: None,
        });
    }

    let mut fresh = Box::pin(async {
        let mut send = pair.sender.open_uni().await?;
        send.write_all(&[0]).await?;
        anyhow::Ok(send)
    });
    let mut freed = 0;
    let mut recvs: Vec<RecvStream> = Vec::new();
    while tokio::time::timeout(quiet, &mut fresh).await.is_err() {
        anyhow::ensure!(
            freed < streams,
            "freeing every stream did not unblock the sender"
        );
        let mut recv = pair.receiver.accept_uni().await?;
        if stop {
            recv.stop(0)?;
        } else {
            while let Ok(chunk) =
                tokio::time::timeout(quiet, recv.read_chunk(usize::MAX, true)).await
            {
                chunk?.context("stream finished early")?;
            }
        }
        recvs.push(recv);
        freed += 1;
    }

    Ok(Stall {
        streams: Some(streams),
        unread,
        freed: Some(freed),
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    println!("Unread streams (MB)\n");
    println!(
        "| Window | Unread streams at stall | Unread bytes | Reads to recover | Stops to recover |"
    );
    println!("| ---: | ---: | ---: | ---: | ---: |");
    let link = Link {
        mbps: 1000,
        rtt: Duration::from_millis(10),
    };
    let stalls = args.windows.iter().map(|&window| async move {
        let runs = tokio::try_join!(stall(link, window, false), stall(link, window, true))?;
        anyhow::Ok((window, runs))
    });
    for (window, (read, stopped)) in futures::future::try_join_all(stalls).await? {
        let count = |count: Option<usize>| count.map_or("-".to_string(), |count| count.to_string());
        println!(
            "| {} | {} | {} | {} | {} |",
            window_name(window),
            read.streams
                .map_or(format!("none in {MAX_UNREAD}"), |streams| streams
                    .to_string()),
            mb(read.unread),
            count(read.freed),
            count(stopped.freed),
        );
    }

    // Links run side by side to save time. Repeats cycle through every case, so a busy spell on
    // a shared host is not blamed on one of them.
    let links = args.links.iter().map(|&link| {
        let args = &args;
        async move {
            let mut cases = Vec::new();
            for &streams in &args.streams {
                for &window in &args.windows {
                    cases.push((link, streams, window, Vec::new()));
                }
            }
            for _ in 0..args.repeats {
                for (_, streams, window, runs) in &mut cases {
                    let run = throughput(link, *window, *streams, args).await;
                    runs.push(
                        run.with_context(|| format!("{link}, {streams} streams, window {window}"))?,
                    );
                }
            }
            anyhow::Ok(cases)
        }
    });
    let cases = futures::future::try_join_all(links).await?;

    println!(
        "\nThroughput (MB; median and range of {} runs)\n",
        args.repeats
    );
    println!("| Link | BDP | Streams | Window | Mbps | Range | Peak buffered | Dropped | Lost | Bound by |");
    println!("| --- | ---: | ---: | ---: | ---: | --- | ---: | ---: | ---: | --- |");
    for (link, streams, window, mut runs) in cases.into_iter().flatten() {
        runs.sort_by(|a, b| a.mbps.total_cmp(&b.mbps));
        let (Some(low), Some(high)) = (runs.first(), runs.last()) else {
            continue;
        };
        let median = &runs[runs.len() / 2];
        println!(
            "| {link} | {} | {streams} | {} | {:.0} | {:.0}-{:.0} | {} | {} | {} | {} |",
            mb(link.bdp()),
            window_name(window),
            median.mbps,
            low.mbps,
            high.mbps,
            mb(runs.iter().map(|run| run.buffered).max().unwrap_or(0)),
            median.dropped,
            median.lost,
            median.bound,
        );
    }
    Ok(())
}
