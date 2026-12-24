//! Unit tests for each backend's `Handshakes`, on simulated time.

use std::{collections::BTreeSet, future::pending, time::Duration};

use futures::FutureExt;
use tokio::{
    sync::oneshot,
    time::{sleep, sleep_until, timeout, Instant},
};

use super::Handshakes;

fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

/// A handshake that never finishes, and a way to see when it is dropped.
fn stalled() -> (
    impl Send + std::future::Future<Output = u32>,
    oneshot::Receiver<()>,
) {
    let (alive, dropped) = oneshot::channel();
    let handshake = async move {
        let _alive = alive;
        pending().await
    };
    (handshake, dropped)
}

#[tokio::test(start_paused = true)]
async fn stalled_handshake_is_dropped_after_30_seconds_by_default() {
    let mut handshakes = Handshakes::default();
    let start = Instant::now();
    let (handshake, dropped) = stalled();

    let mut driving = handshakes.drive();
    driving.push(handshake);
    assert_eq!(driving.next().await, None);

    assert_eq!(start.elapsed(), secs(30));
    assert!(dropped.await.is_err());
}

#[tokio::test(start_paused = true)]
async fn stalled_handshake_does_not_delay_others() {
    let mut handshakes = Handshakes::default();
    handshakes.set_timeout(Some(secs(10)));
    let start = Instant::now();
    let mut driving = handshakes.drive();

    driving.push(stalled().0);
    driving.push(async {
        sleep(secs(4)).await;
        1
    });
    assert_eq!(driving.next().await, Some(1));
    assert_eq!(start.elapsed(), secs(4));

    // Each handshake has its own deadline, starting when it was pushed.
    driving.push(async {
        sleep(secs(9)).await;
        2
    });
    assert_eq!(driving.next().await, Some(2));
    assert_eq!(start.elapsed(), secs(13));

    driving.push(stalled().0);
    assert_eq!(driving.next().await, None);
    assert_eq!(start.elapsed(), secs(23));
}

#[tokio::test(start_paused = true)]
async fn clock_stops_between_drives() {
    let mut handshakes = Handshakes::default();
    handshakes.set_timeout(Some(secs(10)));
    let (handshake, mut dropped) = stalled();

    let mut driving = handshakes.drive();
    driving.push(handshake);
    driving.push(async {
        sleep(secs(1000)).await;
        1
    });
    assert!(timeout(secs(6), driving.next()).await.is_err());
    drop(driving);

    sleep(secs(1000)).await;
    assert!(dropped
        .try_recv()
        .is_err_and(|err| err == oneshot::error::TryRecvError::Empty));

    // The healthy handshake finished meanwhile, and the stalled one has 4 seconds left.
    let start = Instant::now();
    let mut driving = handshakes.drive();
    assert_eq!(driving.next().await, Some(1));
    assert_eq!(start.elapsed(), Duration::ZERO);
    assert_eq!(driving.next().await, None);
    assert_eq!(start.elapsed(), secs(4));
    assert!(dropped.await.is_err());
}

#[tokio::test(start_paused = true)]
async fn finishing_at_the_deadline_wins() {
    let mut handshakes = Handshakes::default();
    handshakes.set_timeout(Some(secs(10)));
    let mut driving = handshakes.drive();
    driving.push(async {
        sleep(secs(10)).await;
        1
    });
    assert_eq!(driving.next().await, Some(1));
}

#[tokio::test(start_paused = true)]
async fn unlimited_handshakes_never_expire() {
    // An unrepresentable deadline behaves like none at all.
    for limit in [None, Some(Duration::MAX)] {
        let mut handshakes = Handshakes::default();
        handshakes.set_timeout(limit);
        let mut driving = handshakes.drive();
        driving.push(async {
            sleep(secs(1_000_000)).await;
            1
        });
        assert_eq!(driving.next().await, Some(1), "{limit:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn timeout_applies_to_pending_handshakes() {
    let mut handshakes = Handshakes::default();
    handshakes.set_timeout(None);
    let mut driving = handshakes.drive();
    driving.push(stalled().0);
    assert!(timeout(secs(60), driving.next()).await.is_err());
    drop(driving);

    // Already overdue, so one poll is enough even if the caller then cancels.
    handshakes.set_timeout(Some(secs(10)));
    assert_eq!(handshakes.drive().next().now_or_never(), Some(None));
}

/// Random arrivals, durations and pauses, checked against the schedule that produced them.
#[tokio::test(start_paused = true)]
async fn random_schedules_match_the_model() {
    const LIMIT: Duration = Duration::from_secs(10);

    for seed in 1..=200u64 {
        // xorshift64
        let mut state = seed;
        let mut random = |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };

        let mut handshakes = Handshakes::default();
        handshakes.set_timeout(Some(LIMIT));
        let mut finished = BTreeSet::new();
        // Each handshake's id, when it finishes, and when it was pushed.
        let mut pushed = Vec::new();
        // When each drive started and ended.
        let mut drives = Vec::new();

        for _ in 0..12 {
            let entered = Instant::now();
            let end = entered + Duration::from_millis(random(8_000));
            let mut driving = handshakes.drive();
            for _ in 0..random(4) {
                let id = pushed.len();
                let at = Instant::now() + Duration::from_millis(random(20_000));
                pushed.push((id, at, Instant::now()));
                driving.push(async move {
                    sleep_until(at).await;
                    id
                });
                let step = Instant::now() + Duration::from_millis(random(500));
                while let Ok(Some(id)) =
                    tokio::time::timeout_at(step.min(end), driving.next()).await
                {
                    finished.insert(id);
                }
            }
            while let Ok(Some(id)) = tokio::time::timeout_at(end, driving.next()).await {
                finished.insert(id);
            }
            sleep_until(end).await;
            drop(driving);
            drives.push((entered, end));
            sleep(Duration::from_millis(random(15_000))).await;
        }

        for (id, at, start) in pushed {
            // Walk the drives until the handshake finishes or uses up its limit.
            let mut left = LIMIT;
            let mut expected = false;
            for &(entered, end) in drives.iter().filter(|(_, end)| *end >= start) {
                let entered = entered.max(start);
                if at <= end.min(entered + left) {
                    expected = true;
                    break;
                }
                left = left.saturating_sub(end - entered);
                if left.is_zero() {
                    break;
                }
            }
            assert_eq!(
                finished.contains(&id),
                expected,
                "seed {seed}, handshake {id}"
            );
        }
    }
}
