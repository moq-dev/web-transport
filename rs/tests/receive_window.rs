//! The default connection receive window of the matching Quinn and Noq builders.

use std::{cell::Cell, time::Duration};

use anyhow::Result;

use crate::{backend::DEFAULT_RECEIVE_WINDOW, quinn_pair::pair};

/// Just under the default stream window, so only the connection window can block a write.
const STREAM: usize = 1_240_000;

const WINDOW: usize = DEFAULT_RECEIVE_WINDOW as usize;

/// Both backends compile this file, so their defaults cannot drift apart. The READMEs state
/// this number and the eight unread streams that fill it.
#[test]
fn documented_default() {
    assert_eq!(DEFAULT_RECEIVE_WINDOW, 10_000_000);
}

/// Unread streams fill the window and stall every other stream. Freeing some recovers.
async fn stall(stop: bool) -> Result<()> {
    let (client, server) = pair().await?;
    let sent = Cell::new(0);

    let mut unread = Vec::new();
    for _ in 0..8 {
        let mut send = client.open_uni().await?;
        send.write_all(&vec![0; STREAM]).await?;
        sent.set(sent.get() + STREAM);
        unread.push((send, server.accept_uni().await?));
    }

    let mut fresh = client.open_uni().await?;
    let write = async {
        let buf = vec![0; 16 * 1024];
        let mut left = STREAM;
        while left > 0 {
            let written = fresh.write(&buf[..left.min(buf.len())]).await?;
            left -= written;
            sent.set(sent.get() + written);
        }
        anyhow::Ok(())
    };
    let mut write = std::pin::pin!(write);
    let filled = async {
        // HTTP/3 setup and stream headers use the last few bytes.
        while sent.get() < WINDOW - 4096 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        // Give a writer that ignores the window time to pass it.
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    tokio::select! {
        biased;
        res = &mut write => panic!("unread streams did not stall a new one: {res:?}"),
        () = filled => {}
    }
    assert!(sent.get() <= WINDOW);

    let free = async {
        // Each stream holds slightly less than the eighth of the window that triggers an
        // update, so it takes two.
        for (_, recv) in unread.iter_mut().take(2) {
            if stop {
                recv.stop(0)?;
            } else {
                recv.read_exact(&mut vec![0; STREAM]).await?;
            }
        }
        anyhow::Ok(())
    };
    tokio::try_join!(write, free)?;
    Ok(())
}

#[tokio::test]
async fn reading_recovers_a_stalled_connection() -> Result<()> {
    tokio::time::timeout(Duration::from_secs(10), stall(false)).await?
}

#[tokio::test]
async fn stopping_recovers_a_stalled_connection() -> Result<()> {
    tokio::time::timeout(Duration::from_secs(10), stall(true)).await?
}
