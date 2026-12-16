//! Each realm owns its buffer object. Only the backing block crosses an
//! agent boundary. No guard may span an invocation of JavaScript, even
//! when an argument conversion or a species getter can call the script.
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Debug)]
pub(super) enum Bytes {
    Private(Vec<u8>),
    Shared(Arc<Mutex<Block>>),
}

#[derive(Debug)]
pub(super) struct Block {
    pub(super) bytes: Vec<u8>,
    waiters: Vec<Weak<Waiter>>,
}

pub(super) enum Access<'a, T> {
    Private(T),
    Shared(MutexGuard<'a, Block>),
}

impl<T: Deref<Target = Vec<u8>>> Deref for Access<'_, T> {
    type Target = Vec<u8>;
    fn deref(&self) -> &Vec<u8> {
        match self {
            Self::Private(bytes) => bytes,
            Self::Shared(block) => &block.bytes,
        }
    }
}
impl<T: DerefMut<Target = Vec<u8>>> DerefMut for Access<'_, T> {
    fn deref_mut(&mut self) -> &mut Vec<u8> {
        match self {
            Self::Private(bytes) => bytes,
            Self::Shared(block) => &mut block.bytes,
        }
    }
}

impl Bytes {
    pub(super) fn new(bytes: Vec<u8>, shared: bool) -> Self {
        if shared {
            Self::Shared(Arc::new(Mutex::new(Block {
                bytes,
                waiters: Vec::new(),
            })))
        } else {
            Self::Private(bytes)
        }
    }

    pub(super) fn shared(&self) -> bool {
        matches!(self, Self::Shared(_))
    }

    pub(super) fn same_block(&self, other: &Self) -> bool {
        matches!((self,other), (Self::Shared(a),Self::Shared(b)) if Arc::ptr_eq(a,b))
    }

    pub(super) fn len(&self) -> usize {
        self.read().len()
    }

    pub(super) fn read(&self) -> Access<'_, &Vec<u8>> {
        match self {
            Self::Private(bytes) => Access::Private(bytes),
            Self::Shared(block) => Access::Shared(block.lock().unwrap_or_else(|e| e.into_inner())),
        }
    }
    pub(super) fn write(&mut self) -> Access<'_, &mut Vec<u8>> {
        match self {
            Self::Private(bytes) => Access::Private(bytes),
            Self::Shared(block) => Access::Shared(block.lock().unwrap_or_else(|e| e.into_inner())),
        }
    }
}

use std::sync::{Condvar, Weak};
use std::time::{Duration, Instant};

// Waiters never contain a heap handle. Dropping an agent releases its
// strong references, even if another agent still owns the shared block.
#[derive(Debug)]
pub(in super::super) struct Waiter {
    offset: usize,
    deadline: Option<Instant>,
    notified: Mutex<Option<Instant>>,
    changed: Condvar,
}
impl Waiter {
    pub(super) fn new(offset: usize, timeout: f64) -> Arc<Self> {
        let deadline = Duration::try_from_secs_f64(timeout / 1000.)
            .ok()
            .and_then(|duration| Instant::now().checked_add(duration));
        Arc::new(Self {
            offset,
            deadline,
            notified: Mutex::new(None),
            changed: Condvar::new(),
        })
    }
    pub(in super::super) fn result(&self) -> Option<(Instant, &'static str)> {
        let notified = self.notified.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(time) = *notified {
            Some((time, "ok"))
        } else {
            self.deadline
                .filter(|time| *time <= Instant::now())
                .map(|time| (time, "timed-out"))
        }
    }
    fn notify(&self) -> bool {
        let mut notified = self.notified.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if notified.is_some() || self.deadline.is_some_and(|d| now >= d) {
            return false;
        }
        *notified = Some(now);
        self.changed.notify_one();
        true
    }
    pub(super) fn sleep(&self, limit: Duration) {
        let guard = self.notified.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            let duration = self.deadline.map_or(limit, |d| {
                limit.min(d.saturating_duration_since(Instant::now()))
            });
            drop(self.changed.wait_timeout(guard, duration));
        }
    }
}

impl Block {
    pub(super) fn enqueue(&mut self, waiter: &Arc<Waiter>) {
        self.waiters.retain(|w| w.strong_count() != 0);
        self.waiters.push(Arc::downgrade(waiter));
    }
    pub(super) fn notify(&mut self, offset: usize, limit: usize) -> usize {
        let mut count = 0;
        self.waiters.retain(|weak| {
            let Some(w) = weak.upgrade() else {
                return false;
            };
            if count == limit || w.offset != offset {
                return true;
            }
            if w.notify() {
                count += 1;
            }
            false
        });
        count
    }
}
