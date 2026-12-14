use super::*;
use kio::WaiterList;
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    task::{Wake, Waker},
};

#[derive(Default)]
struct Count(AtomicUsize);

impl Wake for Count {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn repeated_pending_polls_wake_once() {
    let count = Arc::new(Count::default());
    let waker = Waker::from(count.clone());
    let cx = Context::from_waker(&waker);
    let mut parked = Parked::default();
    let mut list = WaiterList::new();

    for _ in 0..2 {
        assert!(parked
            .poll(&cx, |waiter| {
                waiter.register(&mut list);
                Poll::<()>::Pending
            })
            .is_pending());
    }
    list.wake();
    assert_eq!(count.0.load(Ordering::Relaxed), 1);
}

#[test]
fn cloning_a_pending_handle_does_not_retain_the_poller() {
    let count = Arc::new(Count::default());
    let waker = Waker::from(count.clone());
    let mut parked = Parked::default();
    let mut list = WaiterList::new();

    assert!(parked
        .poll(&Context::from_waker(&waker), |waiter| {
            waiter.register(&mut list);
            Poll::<()>::Pending
        })
        .is_pending());

    let cloned = parked.clone();
    drop(parked);
    list.wake();
    assert_eq!(count.0.load(Ordering::Relaxed), 0);
    drop(cloned);
}
