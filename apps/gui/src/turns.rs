//! Lets the window draw and take input while many events arrive.

use std::{future::poll_fn, task::Poll};

/// Ends this turn of a task, so that all others get theirs. A loop over events
/// needs it: if they arrive faster than a slow computer handles them, the loop
/// never waits by itself and the window stands still.
pub async fn others_first() {
    let mut waited = false;
    poll_fn(|cx| {
        if waited {
            return Poll::Ready(());
        }
        waited = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::others_first;
    use gpui_kit::TestAppContext;
    use std::{cell::Cell, rc::Rc};

    #[gpui_kit::test]
    fn events_without_a_pause_do_not_stop_the_window(cx: &mut TestAppContext) {
        let handled = Rc::new(Cell::new(0));
        let count = handled.clone();
        let task = cx.spawn(async move |_| {
            loop {
                count.set(count.get() + 1);
                assert!(count.get() < 1000, "nothing else gets a turn");
                others_first().await;
            }
        });
        for _ in 0..10 {
            cx.executor().tick();
        }
        assert!((1..=10).contains(&handled.get()));
        drop(task);
    }
}
